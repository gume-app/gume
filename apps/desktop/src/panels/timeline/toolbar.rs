//! The buttons over the timeline: what one does to clips on the left, how
//! one looks at them on the right.

use gpui::{AnyElement, Context, Window, div, prelude::*, px};

use super::Timeline;
use super::view::{along, zoom_at};
use crate::assets::Icon;
use crate::captions::Edge;
use crate::components::{Button, ButtonSize, SliderRange, slider};
use crate::panels::on_project;
use crate::project::{InspectorTab, PreviewTool, Project};
use crate::shell::with_command;
use crate::theme::ActiveTheme;
use crate::video_track::LaneKind;

impl Timeline {
    pub(super) fn toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        let project = self.project.read(cx);
        let video = &project.video;
        let clip = video.selected();
        let locked = clip.is_some_and(|clip| video.is_locked(clip));
        let picture = clip.filter(|clip| {
            video
                .lane_clip(*clip)
                .is_none_or(|(lane, _)| lane.kind == LaneKind::Video)
        });
        let empty = project.duration() <= 0.0;
        let selected = project.selection_len() > 0;
        let deletable = selected || project.selected_transition.is_some() || project.ui.keyframe.is_some();
        let detachable = clip.is_some_and(|clip| video.can_detach_audio(clip));
        let reversible = clip.is_some_and(|clip| !locked && !video.is_held(clip));
        let reversed = clip.is_some_and(|clip| video.is_reversed(clip));
        let on_main = video.clip_at(project.playhead).is_some() && !video.main_track().locked;
        let cropping = project.ui.tool == PreviewTool::Crop;
        let beats = clip.and_then(|clip| project.beats_shown(clip)).is_some();
        let heard = clip.is_none() && !video.lanes().is_empty()
            || clip
                .and_then(|clip| project.clip_media(clip))
                .and_then(|media| video.asset(media))
                .is_some_and(|asset| asset.info.has_audio);
        let cutting = project.pauses_open();
        let recording = project.ui.recorder_open || project.voice_over().is_some();
        let (snapping, zoom) = (project.ui.snapping, project.ui.timeline_zoom);

        let button = |id: &'static str, icon: Icon, name: &'static str, enabled: bool| {
            Button::icon(id, icon, name).disabled(!enabled)
        };
        let act = |action: fn(&mut Project, &mut Context<Project>)| on_project(&self.project, action);
        let line = || div().flex_none().w(px(1.)).h(px(16.)).mx_1().bg(colors.border);
        let zoomed = self.project.clone();

        div()
            .id("timeline-toolbar")
            .flex()
            .flex_none()
            .items_center()
            .gap_0p5()
            .h(px(38.))
            .px_2()
            .child(
                div()
                    .id("timeline-tools")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_0p5()
                    .overflow_x_scroll()
                    .child(
                        button("split", Icon::SquareSplitHorizontal, "Split at the playhead", !empty)
                            .keys("S")
                            .on_click(act(|project, cx| project.split_at_playhead(cx))),
                    )
                    .child(
                        button(
                            "trim-start",
                            Icon::ArrowLeftToLine,
                            "Delete what is left of the playhead",
                            !empty,
                        )
                        .keys("Q")
                        .on_click(act(|project, cx| project.trim_to_playhead(Edge::Start, cx))),
                    )
                    .child(
                        button(
                            "trim-end",
                            Icon::ArrowRightToLine,
                            "Delete what is right of the playhead",
                            !empty,
                        )
                        .keys("W")
                        .on_click(act(|project, cx| project.trim_to_playhead(Edge::End, cx))),
                    )
                    .child(
                        button("delete", Icon::Trash2, "Delete", deletable)
                            .keys("Del")
                            .on_click(act(|project, cx| project.delete_selected(cx))),
                    )
                    .child(line())
                    .child(
                        button("duplicate", Icon::Copy, "Duplicate", selected)
                            .keys(with_command("D"))
                            .on_click(act(|project, cx| project.duplicate(cx))),
                    )
                    .child(
                        button(
                            "replace",
                            Icon::Replace,
                            "Replace with another file…",
                            clip.is_some() && !locked,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(clip) = clip {
                                this.pick_replacement(clip, cx);
                            }
                        })),
                    )
                    .child(
                        button("crop", Icon::Crop, "Crop", picture.is_some() && !locked)
                            .selected(cropping)
                            .on_click(act(|project, cx| {
                                if project.ui.tool == PreviewTool::Crop {
                                    return project.set_tool(PreviewTool::Move, cx);
                                }
                                project.open_inspector(InspectorTab::Picture, cx);
                                project.set_tool(PreviewTool::Crop, cx);
                            })),
                    )
                    .child(
                        button("reverse", Icon::Rewind, "Play backwards", reversible)
                            .selected(reversed)
                            .on_click(act(|project, cx| {
                                if let Some(clip) = project.video.selected() {
                                    project.toggle_reversed(clip, cx);
                                }
                            })),
                    )
                    .child(
                        button("freeze", Icon::Snowflake, "Freeze the picture", on_main)
                            .keys("Shift+F")
                            .on_click(act(|project, cx| project.freeze_frame(cx))),
                    )
                    .child(
                        button("detach-audio", Icon::Unlink, "Detach the sound", detachable)
                            .keys(with_command("Shift+D"))
                            .on_click(act(|project, cx| project.detach_audio(cx))),
                    )
                    .child(line())
                    .child(
                        button("pauses", Icon::Scissors, "Cut pauses…", !empty)
                            .selected(cutting)
                            .on_click(act(|project, cx| project.toggle_pauses(cx))),
                    )
                    .child(
                        button("voice-over", Icon::Mic, "Record a voice-over", true)
                            .keys("R")
                            .selected(recording)
                            .on_click(act(|project, cx| project.toggle_recorder(cx))),
                    )
                    .child(
                        button("beats", Icon::Drum, "Mark the beats of the music", heard)
                            .keys("M")
                            .selected(beats)
                            .on_click(act(|project, cx| project.toggle_beats_here(cx))),
                    ),
            )
            .child(
                button("snap", Icon::Magnet, "Snap to edges, playhead and beats", true)
                    .keys("N")
                    .selected(snapping)
                    .on_click(act(|project, cx| project.toggle_snapping(cx))),
            )
            .child(line())
            .child(
                button("zoom-out", Icon::ZoomOut, "Zoom out", zoom > 1.0)
                    .keys("-")
                    .size(ButtonSize::IconSmall)
                    .on_click(act(|project, cx| project.zoom_timeline(false, cx))),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(if window.viewport_size().width < px(1200.) {
                        80.
                    } else {
                        120.
                    }))
                    .child(slider(
                        "timeline-zoom",
                        along(zoom),
                        SliderRange {
                            min: 0.0,
                            max: 1.0,
                            rest: 0.0,
                        },
                        &self.zoom_drag,
                        window,
                        move |value, _, cx| {
                            zoomed.update(cx, |project, cx| project.set_timeline_zoom(zoom_at(value), cx))
                        },
                    )),
            )
            .child(
                button("zoom-in", Icon::ZoomIn, "Zoom in", true)
                    .keys("+")
                    .size(ButtonSize::IconSmall)
                    .on_click(act(|project, cx| project.zoom_timeline(true, cx))),
            )
            .child(
                button("zoom-fit", Icon::ChevronsLeftRight, "Show the whole timeline", !empty)
                    .keys("Shift+Z")
                    .on_click(cx.listener(|this, _, _, cx| {
                        // Measured anew, even if it showed about all of it.
                        this.span = super::view::fitted_span(0.0, this.project.read(cx).duration());
                        this.left = 0.0;
                        this.project
                            .update(cx, |project, cx| project.set_timeline_zoom(1.0, cx));
                    })),
            )
            .into_any_element()
    }
}
