//! The Audio tab: a voice-over recorder and the imported sounds, which can
//! be listened to before they are used.

use std::time::{Duration, Instant};

use gpui::{AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, Window, div, prelude::*, px};

use super::media::outline;
use super::{Browser, PADDING, field_box, heading, hint, scrolling, short_time};
use crate::assets::Icon;
use crate::audio::AudioPlayer;
use crate::components::{
    Button, ButtonSize, ButtonVariant, Section, Select, SelectOption, empty_state, icon_view, leave_field, level_meter, one_line,
    switch_row,
};
use crate::drag::drag_preview;
use crate::panels::format_duration;
use crate::project::{BrowserTab, ImportTarget, VoiceOver};
use crate::theme::ActiveTheme;
use crate::video_track::{LaneKind, MediaAsset, MediaId};

struct Listening {
    media: MediaId,
    since: Instant,
    duration: f64,
}

#[derive(Default)]
pub(super) struct SoundView {
    /// Opened the first time something is listened to.
    player: Option<AudioPlayer>,
    listening: Option<Listening>,
    /// Counts what was listened to, so an older one's timer stops.
    turn: u64,
    asked_microphones: bool,
}

/// The media with sound that go by that name, newest first: videos, and
/// sounds alone.
pub(super) fn heard<'a>(media: &'a [MediaAsset], query: &str) -> (Vec<&'a MediaAsset>, Vec<&'a MediaAsset>) {
    let query = query.trim().to_lowercase();
    let named = media.iter().rev().filter(|asset| {
        asset.info.has_audio && !asset.info.still && asset.name.to_lowercase().contains(&query)
    });
    named.partition(|asset| asset.info.video.is_some())
}

impl Browser {
    /// The timeline's own sound comes first, and a sound taken out of the
    /// library goes quiet.
    pub(super) fn follow_sound(&mut self, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        let busy = project.is_playing() || project.voice_over().is_some();
        // The button that stops it went away with the tab.
        let hidden = project.ui.browser_tab != BrowserTab::Audio;
        let gone = |listening: &Listening| project.video.asset(listening.media).is_none();
        if self.sounds.listening.as_ref().is_some_and(|it| busy || hidden || gone(it)) {
            self.stop_listening(cx);
        }
    }

    fn stop_listening(&mut self, cx: &mut Context<Self>) {
        self.sounds.turn += 1;
        if self.sounds.listening.take().is_some() {
            if let Some(player) = &self.sounds.player {
                player.stop();
            }
            cx.notify();
        }
    }

    fn listen(&mut self, asset: &MediaAsset, cx: &mut Context<Self>) {
        if self.project.read(cx).voice_over().is_some() {
            return;
        }
        self.stop_listening(cx);
        self.project.update(cx, |project, cx| {
            if project.is_playing() {
                project.pause(cx);
            }
        });
        let turn = self.sounds.turn;
        let (media, duration) = (asset.id, asset.info.duration);
        let plan = super::samples::sound_of(asset.path.clone(), asset.info.clone());
        let player = self.sounds.player.take();
        // Opening the sound card can take a moment.
        let opening = cx.background_spawn(async move { player.unwrap_or_else(AudioPlayer::new) });
        cx.spawn(async move |this, cx| {
            let player = opening.await;
            let started = this.update(cx, |this, cx| {
                let wanted = this.sounds.turn == turn;
                if wanted {
                    player.play(plan);
                    this.sounds.listening = Some(Listening { media, since: Instant::now(), duration });
                    cx.notify();
                }
                this.sounds.player = Some(player);
                wanted
            });
            let mut going = matches!(started, Ok(true));
            while going {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let still = this.update(cx, |this, cx| {
                    if this.sounds.turn != turn {
                        return false;
                    }
                    if this.sounds.listening.as_ref().is_some_and(|it| it.since.elapsed().as_secs_f64() >= it.duration) {
                        this.stop_listening(cx);
                        return false;
                    }
                    cx.notify();
                    true
                });
                going = matches!(still, Ok(true));
            }
        })
        .detach();
    }

    pub(super) fn sounds_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !std::mem::replace(&mut self.sounds.asked_microphones, true) {
            let project = self.project.clone();
            // Not while the panel is being drawn.
            cx.defer(move |cx| project.update(cx, |project, cx| project.find_microphones(cx)));
        }
        let query = self.search.read(cx).content().to_string();
        let media: Vec<MediaAsset> = self.project.read(cx).video.media().to_vec();
        let any = media.iter().any(|asset| asset.info.has_audio);
        let (videos, sounds) = heard(&media, &query);
        let row = |this: &Self, asset: &MediaAsset, cx: &mut Context<Self>| this.sound_row(asset, window, cx);
        let nothing = sounds.is_empty() && videos.is_empty();
        let sounds: Vec<_> = sounds.iter().map(|asset| row(self, asset, cx)).collect();
        let videos: Vec<_> = videos.iter().map(|asset| row(self, asset, cx)).collect();
        let few = sounds.is_empty();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .px(px(PADDING))
                    .pt(px(10.))
                    .child(
                        Button::new("import-sound", if self.width < 330. { "" } else { "Import" })
                            .with_icon(Icon::Plus)
                            .tooltip("Import music or sound")
                            .on_click(cx.listener(|this, _, _, cx| this.import(ImportTarget::Library, cx))),
                    )
                    .child(field_box("clear-search", Icon::Search, &self.search, window, cx)),
            )
            .child(
                scrolling("sounds")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.project.update(cx, |project, cx| project.select_media(None, cx))
                    }))
                    .child(self.voice_card(window, cx))
                    .when(!any, |this| {
                        this.child(empty_state(
                            Icon::Music,
                            "No sounds yet",
                            "Import music and sound effects, or record your voice",
                            window,
                        ))
                    })
                    .when(any && nothing, |this| {
                        this.child(hint("Nothing here goes by that name.", window).text_center().p_4())
                    })
                    .when(!few, |this| {
                        this.child(
                            div().flex().flex_col().gap_1p5().child(heading("Music and sounds")).children(sounds),
                        )
                    })
                    .when(!videos.is_empty(), |this| {
                        this.child(
                            div()
                                .mx(px(-PADDING))
                                .child(Section::new("browser-video-sound", "Sound of the videos").children(videos)),
                        )
                    }),
            )
            .into_any_element()
    }

    fn sound_row(&self, asset: &MediaAsset, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        let id = asset.id;
        let project = self.project.read(cx);
        let missing = project.missing.contains(&id);
        let selected = project.ui.selected_media.contains(&id);
        let peaks = project.waveforms.get(&id).cloned();
        let item = project.drag_media(id);
        let listening = self.sounds.listening.as_ref().filter(|listening| listening.media == id);
        let heard = listening.map(|it| (it.since.elapsed().as_secs_f64() / it.duration.max(0.1)) as f32);
        let time = match listening {
            Some(it) => format!("{} / {}", short_time(it.since.elapsed().as_secs_f64()), short_time(it.duration)),
            None => short_time(asset.info.duration),
        };
        let playing = listening.is_some();
        let (add, asset_played) = (self.project.clone(), asset.clone());
        div()
            .id(("sound", id))
            .group("sound")
            .flex()
            .items_center()
            .gap_2()
            .p_1p5()
            .rounded(px(8.))
            .bg(colors.secondary.opacity(if selected { 1. } else { 0.5 }))
            .border_1()
            .border_color(if selected { colors.primary } else { gpui::transparent_black() })
            .hover(|style| style.bg(colors.secondary))
            .cursor_pointer()
            .child(
                Button::icon(
                    ("listen", id),
                    if playing { Icon::Pause } else { Icon::Play },
                    if playing { "Stop" } else { "Listen" },
                )
                .variant(ButtonVariant::Secondary)
                .disabled(missing)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if playing { this.stop_listening(cx) } else { this.listen(&asset_played, cx) }
                })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(one_line(asset.name.clone()).flex_1())
                            .child(
                                div().flex_none().text_size(px(11.)).text_color(colors.muted_foreground).child(time),
                            ),
                    )
                    .child(div().h(px(22.)).w_full().when_some(peaks, |this, peaks| {
                        this.child(outline(peaks, asset.info.duration, heard.unwrap_or(1.), colors.track_audio))
                    })),
            )
            .child(if missing {
                icon_view(Icon::TriangleAlert, 15., colors.destructive).into_any_element()
            } else {
                div()
                    .flex_none()
                    .invisible()
                    .group_hover("sound", |style| style.visible())
                    .child(
                        Button::icon(("add-sound", id), Icon::Plus, "Add the sound at the playhead")
                            .size(ButtonSize::IconXSmall)
                            .variant(ButtonVariant::Default)
                            .on_click(move |_, window, cx| {
                                add.update(cx, |project, cx| project.add_to_lane(LaneKind::Audio, id, cx));
                                leave_field(window, cx);
                            }),
                    )
                    .into_any_element()
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.press(id, event, cx);
                if event.click_count() == 2 && !event.modifiers().modified() && !missing {
                    this.project.update(cx, |project, cx| project.add_to_lane(LaneKind::Audio, id, cx));
                    leave_field(window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| this.open_media_menu(id, event, window, cx)),
            )
            .when(!missing, |this| this.on_drag(item, drag_preview))
            .into_any_element()
    }

    /// Records a voice-over from the playhead on.
    fn voice_card(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        let project = self.project.read(cx);
        let state = project.voice_over();
        let muted = project.record_muted;
        let mut options: Vec<SelectOption> = vec!["System default microphone".into()];
        options.extend(project.microphones.iter().map(|name| SelectOption::from(name.clone())));
        let chosen = project.microphone.as_ref().and_then(|name| project.microphones.iter().position(|it| it == name));
        let chosen = chosen.map_or(0, |at| at + 1);
        let status = match state {
            None => format!("From {}", format_duration(project.playhead)),
            Some(VoiceOver::Countdown(_)) => "Get ready…".into(),
            Some(VoiceOver::Opening) => "Opening the microphone…".into(),
            Some(VoiceOver::Recording { seconds, .. }) => format_duration(seconds),
            Some(VoiceOver::Saving) => "Saving…".into(),
        };
        let recording = matches!(state, Some(VoiceOver::Recording { .. }));
        let (pick, mute, act) = (self.project.clone(), self.project.clone(), self.project.clone());
        let button = match state {
            None => Button::new("record", "Record")
                .with_icon(Icon::Mic)
                .full_width()
                .on_click(move |_, _, cx| act.update(cx, |project, cx| project.start_recording(cx))),
            Some(VoiceOver::Recording { .. }) => Button::new("record", "Stop")
                .with_icon(Icon::Square)
                .tooltip("Stop and keep it")
                .keys("Space")
                .full_width()
                .on_click(move |_, _, cx| act.update(cx, |project, cx| project.stop_recording(cx))),
            Some(_) => Button::new("record", "Cancel")
                .variant(ButtonVariant::Secondary)
                .full_width()
                .disabled(state == Some(VoiceOver::Saving))
                .on_click(move |_, _, cx| act.update(cx, |project, cx| project.cancel_recording(cx))),
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .p_2p5()
            .rounded(px(8.))
            .border_1()
            .border_color(if recording { colors.destructive.opacity(0.6) } else { colors.border })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon_view(
                        Icon::Mic,
                        15.,
                        if recording { colors.destructive } else { colors.muted_foreground },
                    ))
                    .child(heading("Voice-over"))
                    .child(div().flex_1())
                    .child(one_line(status).text_xs().text_color(colors.muted_foreground)),
            )
            .when(state.is_none(), |this| {
                this.child(Select::new("microphone", options, Some(chosen)).icon(Icon::Mic).on_pick(
                    move |index, _, cx| {
                        pick.update(cx, |project, cx| {
                            let name = index.checked_sub(1).and_then(|at| project.microphones.get(at));
                            project.microphone = name.cloned();
                            cx.notify();
                        })
                    },
                ))
                .child(switch_row(
                    "record-muted",
                    "Silence the timeline",
                    muted,
                    window,
                    move |on, _, cx| {
                        mute.update(cx, |project, cx| {
                            project.record_muted = on;
                            cx.notify();
                        })
                    },
                ))
            })
            .map(|this| match state {
                Some(VoiceOver::Countdown(left)) => this.child(
                    div()
                        .flex()
                        .justify_center()
                        .text_size(px(38.))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(left.to_string()),
                ),
                Some(VoiceOver::Recording { level, .. }) => {
                    this.child(div().h(px(8.)).child(level_meter((level, level), false, window)))
                }
                _ => this,
            })
            .child(button)
            .into_any_element()
    }
}
