//! How a clip sounds, and how fast it plays.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, Window, div, prelude::*};

use super::Clips;
use super::controls::{Chip, Page, action, buttons, note, range, reset, shared};
use super::picture::each;
use crate::assets::Icon;
use crate::captions::Edge;
use crate::components::{NumberField, Section, SliderDrag, slider, switch_row};
use crate::keyframes::Property;
use crate::project::Project;
use crate::video_track::{ClipId, LaneKind, MAX_SPEED, MAX_VOLUME, MIN_SPEED, TrackId};
use editor::sound::{Equalizer, Sound, VoiceEffect};

/// Hears a change of timing while playing, once a slider rests.
fn heard(project: &mut Project, clip: ClipId, cx: &mut Context<Project>) {
    project.playhead = project.playhead.min(project.duration());
    project.edit_sound(clip, false, cx, |_| {});
}

pub(super) fn sections(page: Page, clips: &Clips, window: &mut Window) -> Vec<AnyElement> {
    let (project, id) = (page.project, clips.id);
    let one = clips.all.len() == 1;
    let sound = |id| project.sound(id);
    let get = |get: fn(Sound) -> f32| shared(&clips.sounds, |id| sound(id).map(get));
    let volume = shared(&clips.sounds, |id| Some(project.volume_now(id)));
    let keys = one.then(|| page.keys(id, Property::Volume, window));
    let spare = || keys_room(page, one);

    let timing = |id| project.video.timing(id);
    let longest = clips.sounds.iter().map(|id| project.video.longest_fade(*id)).fold(0.0, f64::max) as f32;
    let fade = |key, name, value, out: bool| {
        page.slider((key, id), name, value, range(0., longest.clamp(0.1, 3.), 0.), spare(), window, |row| {
            row.decimals(1).unit(" s").limits(0., longest).on_change(page.live(
                move |project, value: f32, begins, cx| {
                    each(project, id, begins, cx, |video, id| {
                        if let Some((_, fade_in, fade_out, _)) = video.timing(id) {
                            let (fade_in, fade_out) =
                                if out { (fade_in, value as f64) } else { (value as f64, fade_out) };
                            video.set_fades(id, fade_in, fade_out);
                        }
                    });
                    heard(project, id, cx);
                },
            ))
        })
    };
    let fades = [
        fade("fade-in", "Fade in", shared(&clips.sounds, |id| Some(timing(id)?.1 as f32)), false),
        fade("fade-out", "Fade out", shared(&clips.sounds, |id| Some(timing(id)?.2 as f32)), true),
    ];

    let silent = volume == Some(0.0);
    let measuring = project.is_measuring(id);
    let normalized = shared(&clips.sounds, |id| Some(sound(id)?.normalize)) == Some(true);
    let gain = sound(id).filter(|sound| one && sound.normalize).map(|sound| 20.0 * sound.normalize_gain.log10());
    let mut sections = vec![
        Section::new("inspector-volume", "Volume")
            .action(
                crate::components::Button::icon(
                    "mute-clip",
                    if silent { Icon::VolumeX } else { Icon::Volume2 },
                    if silent { "Sound on" } else { "Mute" },
                )
                .size(crate::components::ButtonSize::IconXSmall)
                .selected(silent)
                .on_click(page.click(move |project, cx| {
                    project.set_volume_now(id, if silent { 1.0 } else { 0.0 }, true, cx)
                })),
            )
            .child(page.slider(("volume", id), "Volume", volume, range(0., MAX_VOLUME, 1.), keys, window, |row| {
                row.percent().on_change(page.live(move |project, value: f32, begins, cx| {
                    project.set_volume_now(id, value, begins, cx)
                }))
            }))
            .children(fades)
            .child(page.slider(("pan", id), "Left / right", get(|s| s.pan), range(-1., 1., 0.), spare(), window, |row| {
                row.scale(100.).on_change(page.live(move |project, value: f32, begins, cx| {
                    project.edit_sound(id, begins, cx, |sound| sound.pan = value)
                }))
            }))
            .children(super::picture::easing(page, clips, window))
            .into_any_element(),
        Section::new("inspector-voice", "Clean up")
            .child(page.slider(
                ("denoise", id),
                "Less noise",
                get(|sound| sound.denoise),
                range(0., 1., 0.),
                spare(),
                window,
                |row| {
                    row.percent().on_change(page.live(move |project, value: f32, begins, cx| {
                        project.edit_sound(id, begins, cx, |sound| sound.denoise = value)
                    }))
                },
            ))
            .child(switch_row(
                "normalize",
                if measuring { "Measuring the loudness…" } else { "Even out the loudness" },
                normalized || measuring,
                window,
                page.toggle(move |project, on, cx| {
                    if !project.is_measuring(id) {
                        project.set_normalized(id, on, cx)
                    }
                }),
            ))
            .children(gain.map(|gain| note(format!("Plays {gain:+.1} dB so it is as loud as other videos."), window)))
            .into_any_element(),
    ];

    let equalizer = shared(&clips.sounds, |id| Some(sound(id)?.equalizer));
    let voice = shared(&clips.sounds, |id| Some(sound(id)?.voice));
    sections.push(
        Section::new("inspector-equalizer", "Equalizer")
            .child(page.chips(
                "equalizer",
                Equalizer::ALL.map(|equalizer| Chip::new(equalizer.label(), None)).into(),
                equalizer.and_then(|now| Equalizer::ALL.iter().position(|equalizer| *equalizer == now)),
                window,
                move |project, index, cx| {
                    project.edit_sound(id, true, cx, |sound| sound.equalizer = Equalizer::ALL[index])
                },
            ))
            .into_any_element(),
    );
    sections.push(
        Section::new("inspector-voice-effect", "Voice effect")
            .child(page.chips(
                "voice",
                VoiceEffect::ALL.map(|voice| Chip::new(voice.label(), None)).into(),
                voice.and_then(|now| VoiceEffect::ALL.iter().position(|voice| *voice == now)),
                window,
                move |project, index, cx| project.edit_sound(id, true, cx, |sound| sound.voice = VoiceEffect::ALL[index]),
            ))
            .into_any_element(),
    );
    sections.extend(track(page, clips, window));
    sections
}

fn keys_room(page: Page, one: bool) -> Option<AnyElement> {
    if one { page.no_keys() } else { None }
}

/// What the whole track of the clip has, and moving its sound elsewhere.
fn track(page: Page, clips: &Clips, window: &mut Window) -> Option<AnyElement> {
    let (project, id) = (page.project, clips.id);
    let track = project.video.track_of(id)?;
    let lane = match track {
        TrackId::Lane(id) => project.video.lanes().iter().find(|lane| lane.id == id && lane.kind == LaneKind::Audio),
        TrackId::Main => None,
    };
    let beats = project.beats_shown(id);
    let detach = clips.all.len() == 1 && project.video.can_detach_audio(id);
    let mut section = Section::new("inspector-track", project.track_name(track)).child(page.slider(
        ("track-volume", id),
        "Volume",
        Some(project.track_volume(track)),
        range(0., MAX_VOLUME, 1.),
        keys_room(page, clips.all.len() == 1),
        window,
        |row| {
            row.percent().on_change(page.live(move |project, value: f32, begins, cx| {
                project.set_track_volume(track, value, begins, cx)
            }))
        },
    ));
    if let Some((lane, duck)) = lane.map(|lane| (lane.id, lane.duck)) {
        section = section
            .child(switch_row(
                "duck",
                "Lower it under voices",
                duck,
                window,
                page.toggle(move |project, on, cx| project.set_lane_duck(lane, on, cx)),
            ))
            .child(note("This track gets quieter while the others have sound, and comes back after.", window));
    }
    let mut row = vec![
        action("beats", Icon::Drum, match beats {
            Some(true) => "Hide beats",
            Some(false) => "Finding beats…",
            None => "Show beats",
        })
        .selected(beats.is_some())
        .on_click(page.click(move |project, cx| project.toggle_beats(id, cx))),
    ];
    if detach {
        row.push(
            action("detach", Icon::Unlink, "Detach audio").on_click(page.click(|project, cx| project.detach_audio(cx))),
        );
    }
    Some(section.child(buttons(row)).into_any_element())
}

/// The media each clip played when the speed slider was grabbed, in
/// seconds: a clip cut short by its neighbour gets it back when faster.
pub(super) type Stretches = Rc<RefCell<Vec<(ClipId, f64)>>>;

fn set_speed(project: &mut Project, clip: ClipId, speed: f64, begins: bool, stretches: &Stretches, cx: &mut Context<Project>) {
    let clips = project.with_selection(clip);
    if begins {
        project.checkpoint();
        let stretch = |id: &ClipId| project.video.timing(*id).map(|(speed, .., length)| (*id, length * speed));
        *stretches.borrow_mut() = clips.iter().filter_map(stretch).collect();
    }
    for (id, stretch) in stretches.borrow().iter() {
        project.video.set_speed(*id, speed);
        let Some((speed, .., length)) = project.video.timing(*id) else { continue };
        let short = stretch / speed - length;
        if short > 1e-6 && !project.video.is_held(*id) && project.video.lane_clip(*id).is_some() {
            project.video.trim_lane_clip(*id, Edge::End, short);
        }
    }
    heard(project, clip, cx);
}

/// Back to normal speed, sound and picture in step.
fn normal_speed(project: &mut Project, clip: ClipId, stretches: &Stretches, cx: &mut Context<Project>) {
    set_speed(project, clip, 1.0, true, stretches, cx);
    for id in project.with_selection(clip) {
        project.video.rejoin_sound(id);
    }
    heard(project, clip, cx);
}

/// What becomes of the sound of a clip `length` long whose speed is only the
/// picture's.
fn own_pace(project: &Project, clip: ClipId, length: f64) -> String {
    let normal = project.video.timing(clip).is_some_and(|(speed, ..)| speed == 1.0);
    if normal && !project.video.is_reversed(clip) && !project.video.is_sound_in_step(clip) {
        return "The sound is out of step with the picture: turn this off to line them up.".into();
    }
    match project.video.heard(clip).map(|heard| heard.end()) {
        None => "No sound is left in this part.".into(),
        Some(end) if end < length - 0.05 => format!("The sound keeps its normal pace and ends at {end:.1} s."),
        Some(_) => "The sound keeps its normal pace.".into(),
    }
}

const SPEEDS: [f64; 6] = [0.25, 0.5, 1.0, 1.5, 2.0, 4.0];

pub(super) fn speed(
    page: Page,
    clips: &Clips,
    drag: &SliderDrag,
    stretches: &Stretches,
    window: &mut Window,
) -> Vec<AnyElement> {
    let (project, id) = (page.project, clips.id);
    let moving: Vec<ClipId> = clips.all.iter().copied().filter(|id| !project.video.is_held(*id)).collect();
    let now = shared(&moving, |id| Some(project.video.timing(id)?.0));
    let reversed = shared(&moving, |id| Some(project.video.is_reversed(id)));
    let change = |stretches: &Stretches| {
        let stretches = stretches.clone();
        move |project: &mut Project, speed: f64, begins: bool, cx: &mut Context<Project>| {
            set_speed(project, id, speed, begins, &stretches, cx)
        }
    };
    let (slide, typed, preset) = (change(stretches), change(stretches), change(stretches));
    let (normal, normal_chip) = (stretches.clone(), stretches.clone());
    // Twice as fast is as far from normal as half as fast.
    let ends = range(MIN_SPEED.log2() as f32, MAX_SPEED.log2() as f32, 0.);
    let row = page
        .named("Speed", window)
        .child(div().flex_1().child(slider(
            "speed-slider",
            now.map_or(0.0, |speed| speed.log2() as f32),
            ends,
            drag,
            window,
            page.live(move |project, value: f32, begins, cx| {
                let speed = (2f64.powf(value as f64) * 20.0).round() / 20.0;
                slide(project, speed, begins, cx)
            }),
        )))
        .child(
            NumberField::new(("speed", id), now.map(|speed| speed as f32), MIN_SPEED as f32, MAX_SPEED as f32)
                .decimals(2)
                .unit("x")
                .on_change(page.live(move |project, value: f32, begins, cx| {
                    typed(project, (value as f64 * 100.0).round() / 100.0, begins, cx)
                })),
        );
    let both: Vec<ClipId> = moving.iter().copied().filter(|id| project.video.can_speed_picture_only(*id)).collect();
    let picture_only = shared(&both, |id| Some(project.video.is_picture_speed_only(id))) == Some(true);
    let apart = both.iter().any(|id| project.video.is_picture_speed_only(*id) && !project.video.is_reversed(*id));
    let length = project.video.timing(id).map(|(.., length)| length).filter(|_| clips.all.len() == 1);
    let lasts = length.map(|length| {
        let sound = if picture_only { own_pace(project, id, length) } else { "Voices keep their pitch.".into() };
        note(format!("Lasts {length:.1} s now. {sound}"), window)
    });
    let mut sections = vec![
        Section::new("inspector-speed", "Speed")
            .action(reset("reset-speed", "Normal speed", now != Some(1.0) || apart).on_click(
                page.click(move |project, cx| normal_speed(project, id, &normal, cx)),
            ))
            .child(page.chips(
                "speeds",
                SPEEDS.map(|speed| Chip::new(format!("{speed}x"), None)).into(),
                now.and_then(|now| SPEEDS.iter().position(|speed| (speed - now).abs() < 1e-6)),
                window,
                move |project, index, cx| match SPEEDS[index] {
                    1.0 => normal_speed(project, id, &normal_chip, cx),
                    speed => preset(project, speed, true, cx),
                },
            ))
            .child(row)
            .children((!both.is_empty()).then(|| {
                switch_row(
                    "picture-speed",
                    "Only the picture",
                    picture_only,
                    window,
                    page.toggle(move |project, on, cx| project.set_picture_speed_only(id, on, cx)),
                )
            }))
            .children(lasts)
            .into_any_element(),
        Section::new("inspector-direction", "Direction")
            .child(switch_row(
                "reverse",
                "Play backwards",
                reversed == Some(true),
                window,
                page.toggle(move |project, _, cx| project.toggle_reversed(id, cx)),
            ))
            .into_any_element(),
    ];
    if project.video.clip_index(id).is_some() {
        sections.push(
            Section::new("inspector-freeze", "Freeze frame")
                .child(buttons([action("freeze", Icon::Snowflake, "Freeze this picture")
                    .tooltip("Holds the picture at the playhead for 2 seconds")
                    .keys("Shift+F")
                    .on_click(page.click(|project, cx| project.freeze_frame(cx)))]))
                .child(note("Holds the picture at the playhead; drag its edge to hold it longer.", window))
                .into_any_element(),
        );
    }
    sections
}
