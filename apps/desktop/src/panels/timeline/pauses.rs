//! Cutting the pauses: a strip over the tracks with what would go and the
//! settings, and the pauses themselves marked on the tracks, where a click
//! leaves one in.

use gpui::{AnyElement, Context, FontWeight, Pixels, Point, SharedString, Window, div, prelude::*, px};

use super::Timeline;
use super::view::Hit;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant, SliderRange, SliderRow, icon_view, one_line};
use crate::panels::on_project;
use crate::project::{KEEP_OF_PAUSE, Project, SHORTEST_PAUSE};
use crate::theme::ActiveTheme;

/// The least there is to click on, however short the pause.
const WIDE_ENOUGH: f32 = 10.;

/// One of the pauses in `spans` (pixels) under `x`: the nearest, if narrow
/// ones are close together.
fn pause_under(spans: impl Iterator<Item = (f32, f32)>, x: f32) -> Option<usize> {
    let near = spans.enumerate().filter_map(|(index, (from, to))| {
        let (middle, half) = ((from + to) / 2.0, (to - from).max(WIDE_ENOUGH) / 2.0);
        let away = (x - middle).abs();
        (away <= half).then_some((index, away / half))
    });
    near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(index, _)| index)
}

impl Timeline {
    /// The pause shown under the mouse. The ruler and the scroll bars go on
    /// working as ever.
    pub(super) fn pause_at(&self, position: Point<Pixels>, project: &Project) -> Option<usize> {
        let pauses = project.pauses_shown();
        if pauses.is_empty() {
            return None;
        }
        let (x, y) = self.local(position);
        if y < 0.0 || matches!(self.hit(position, project), Hit::Across | Hit::Down) {
            return None;
        }
        let view = self.view();
        pause_under(pauses.iter().map(|pause| (view.x(pause.from), view.x(pause.to))), x)
    }

    pub(super) fn pause_strip(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let project = self.project.read(cx);
        if !project.pauses_open() {
            return None;
        }
        let colors = window.theme().colors;
        let report = project.pause_report();
        let options = project.pause_options();
        let marked = !project.pauses_shown().is_empty();
        let tracks = project.music_choices();
        let music: Vec<AnyElement> = tracks
            .into_iter()
            .map(|(lane, name, music, ducked)| {
                let tip = match (ducked, music) {
                    (true, _) => "Music: it is set to be quieter under other sound, and plays on",
                    (_, true) => "Music: it isn't listened to, and plays on under the cuts",
                    _ => "Is this music? Then it isn't listened to, and plays on under the cuts",
                };
                Button::new(("pause-music", lane), short(&name))
                    .with_icon(Icon::Music)
                    .size(ButtonSize::Small)
                    .variant(if music { ButtonVariant::Default } else { ButtonVariant::Secondary })
                    .disabled(ducked)
                    .tooltip(tip)
                    .on_click(on_project(&self.project, move |project, cx| project.toggle_music(lane, cx)))
                    .into_any_element()
            })
            .collect();
        let slider = |id: &'static str, label: &'static str, value: f64, range, limits: (f64, f64)| {
            SliderRow::new(id, label, value as f32, range)
                .limits(limits.0 as f32, limits.1 as f32)
                .decimals(2)
                .unit(" s")
        };
        let hundredths = |value: f32| (f64::from(value) * 100.0).round() / 100.0;
        let (shortest, keep) = (self.project.clone(), self.project.clone());
        let label = match report.cuts {
            0 => "Cut".to_string(),
            1 => "Cut 1 pause".into(),
            cuts => format!("Cut {cuts} pauses"),
        };
        let strip = div()
            .id("pause-strip")
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(colors.border)
            .text_xs()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon_view(Icon::Scissors, 14., colors.muted_foreground))
                    .child(one_line(report.words).font_weight(FontWeight::MEDIUM))
                    .when(marked, |this| {
                        let hint = "Click one on the timeline to leave it in";
                        this.child(one_line(hint).text_color(colors.muted_foreground))
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("pauses-cancel", "Cancel")
                            .size(ButtonSize::Small)
                            .variant(ButtonVariant::Ghost)
                            .on_click(on_project(&self.project, |project, cx| project.toggle_pauses(cx))),
                    )
                    .child(
                        Button::new("pauses-cut", label)
                            .size(ButtonSize::Small)
                            .disabled(!report.ready)
                            .on_click(on_project(&self.project, |project, cx| project.cut_pauses(cx))),
                    ),
            )
            .child(
                div()
                    .id("pause-settings")
                    .flex()
                    .items_center()
                    .gap_4()
                    .overflow_x_scroll()
                    .child(
                        div().flex_none().w(px(300.)).child(
                            slider(
                                "pause-shortest",
                                "Shortest pause",
                                options.shortest,
                                SliderRange { min: 0.3, max: 3.0, rest: 0.7 },
                                SHORTEST_PAUSE,
                            )
                            .label_width(92.)
                            .on_change(move |value, _, cx| {
                                shortest.update(cx, |project, cx| {
                                    let options = project.pause_options();
                                    let shortest = hundredths(value);
                                    project.set_pause_options(editor::pauses::PauseOptions { shortest, ..options }, cx)
                                })
                            }),
                        ),
                    )
                    .child(
                        div().flex_none().w(px(300.)).child(
                            slider(
                                "pause-keep",
                                "Keep each side",
                                options.keep,
                                SliderRange { min: 0.0, max: 0.5, rest: 0.15 },
                                KEEP_OF_PAUSE,
                            )
                            .label_width(92.)
                            .on_change(move |value, _, cx| {
                                keep.update(cx, |project, cx| {
                                    let options = project.pause_options();
                                    let keep = hundredths(value);
                                    project.set_pause_options(editor::pauses::PauseOptions { keep, ..options }, cx)
                                })
                            }),
                        ),
                    )
                    .when(!music.is_empty(), |this| {
                        this.child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap_1()
                                .child(div().pr_1().text_color(colors.muted_foreground).child("Music"))
                                .children(music),
                        )
                    }),
            );
        Some(strip.into_any_element())
    }
}

/// A track's name that fits on a button.
fn short(name: &str) -> SharedString {
    if name.chars().count() <= 24 {
        return name.to_string().into();
    }
    format!("{}…", name.chars().take(23).collect::<String>()).into()
}

#[cfg(test)]
mod tests {
    use super::pause_under;

    #[test]
    fn a_click_takes_the_nearest_pause() {
        let spans = [(10.0, 60.0), (100.0, 101.0), (106.0, 107.0)];
        let under = |x| pause_under(spans.into_iter(), x);
        assert_eq!((under(10.0), under(59.0), under(80.0)), (Some(0), Some(0), None));
        // Slivers can be hit too, each where it is closest.
        assert_eq!((under(97.0), under(102.0), under(105.0), under(111.0)), (Some(1), Some(1), Some(2), Some(2)));
        assert_eq!(under(112.0), None);
    }
}
