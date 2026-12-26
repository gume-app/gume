//! What a right click offers, for each thing on the timeline.

use gpui::{App, Context, MouseDownEvent, Pixels, Point, Window};

use super::view::{Hit, RowKind, clips_on};
use super::{Timeline, open};
use crate::assets::Icon;
use crate::captions::{CaptionId, Edge};
use crate::components::{ContextMenuItem as Item, ContextMenuItemVariant};
use crate::project::{BrowserTab, InspectorTab, PreviewTool, Project, TextTrack};
use crate::shell::with_command;
use crate::video_track::{ClipId, DEFAULT_TRANSITION, LaneId, LaneKind, TrackId, Transition, TransitionKind};

type Items = Vec<Item>;

impl Timeline {
    /// A menu entry that does something to the project.
    fn entry(
        &self,
        label: impl Into<gpui::SharedString>,
        action: impl Fn(&mut Project, &mut Context<Project>) + 'static,
    ) -> Item {
        let project = self.project.clone();
        Item::entry(label).on_select(move |_: &mut Window, cx: &mut App| {
            project.update(cx, |project, cx| action(project, cx));
        })
    }

    fn own_entry(
        &self,
        label: &'static str,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Item {
        let timeline = cx.entity();
        Item::entry(label).on_select(move |window, cx| timeline.update(cx, |this, cx| action(this, window, cx)))
    }

    fn show_menu(&mut self, items: Items, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu.update(cx, |menu, cx| menu.show(items, position, cx));
    }

    pub(super) fn right_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        cx.stop_propagation();
        self.drag = None;
        let time = self.view().time(self.local(event.position).0);
        let items = match self.hit(event.position, self.project.read(cx)) {
            Hit::Key(id, at) => {
                self.project
                    .update(cx, |project, cx| project.select_keyframe(id, at, cx));
                self.key_items(id, at, cx)
            }
            Hit::Clip(id) | Hit::ClipEdge(id, _) | Hit::Fade(id, _) => {
                self.project.update(cx, |project, cx| {
                    if !project.video.is_selected(id) {
                        project.select_clip(id, cx);
                    }
                });
                self.clip_items(id, cx)
            }
            Hit::Item(track, id) | Hit::ItemEdge(track, id, _) => {
                self.project.update(cx, |project, cx| {
                    if !project.track(track).is_selected(id) {
                        project.select_only_item(track, id, cx);
                    }
                });
                self.item_items(track, id, cx)
            }
            Hit::Ruler | Hit::Mark(_) => self.ruler_items(time, cx),
            Hit::Row(RowKind::Track(TrackId::Lane(lane))) => self.gap_items(lane, time, cx),
            Hit::Row(_) | Hit::Empty | Hit::Across | Hit::Down => self.space_items(time, cx),
        };
        self.show_menu(items, event.position, cx);
    }

    fn copy_items(&self) -> Items {
        vec![
            self.entry("Cut", |project, cx| project.cut(cx))
                .icon(Icon::Scissors)
                .shortcut(with_command("X")),
            self.entry("Copy", |project, cx| project.copy(cx))
                .icon(Icon::Copy)
                .shortcut(with_command("C")),
            self.entry("Duplicate", |project, cx| project.duplicate(cx))
                .icon(Icon::SquareStack)
                .shortcut(with_command("D")),
        ]
    }

    fn delete_item(&self) -> Item {
        self.entry("Delete", |project, cx| project.delete_selected(cx))
            .icon(Icon::Trash2)
            .shortcut("Del")
            .variant(ContextMenuItemVariant::Destructive)
    }

    fn clip_items(&self, id: ClipId, cx: &mut Context<Self>) -> Items {
        let project = self.project.read(cx);
        let video = &project.video;
        let locked = video.is_locked(id);
        let main = video.clip_index(id).is_some();
        let sound = video
            .lane_clip(id)
            .is_some_and(|(lane, _)| lane.kind == LaneKind::Audio);
        let held = video.is_held(id);
        let media = project.clip_media(id);
        let heard = !held
            && media
                .and_then(|media| video.asset(media))
                .is_some_and(|asset| asset.info.has_audio);
        let inside = video
            .clip_span(id)
            .is_some_and(|(start, end)| start < project.playhead && project.playhead < end);
        let (reversed, detachable) = (video.is_reversed(id), video.can_detach_audio(id));
        let beats = project.beats_shown(id).is_some();
        let picked = project.ui.selected_media.last().copied().filter(|picked| Some(*picked) != media);
        let picked = picked.and_then(|picked| Some((picked, video.asset(picked)?.name.clone())));

        let mut items = vec![
            self.entry("Split at the playhead", |project, cx| project.split_at_playhead(cx))
                .icon(Icon::SquareSplitHorizontal)
                .shortcut("S")
                .disabled(!inside || locked),
            self.entry("Trim start to the playhead", |project, cx| {
                project.trim_to_playhead(Edge::Start, cx)
            })
            .icon(Icon::ArrowLeftToLine)
            .shortcut("Q")
            .disabled(!inside || locked),
            self.entry("Trim end to the playhead", |project, cx| {
                project.trim_to_playhead(Edge::End, cx)
            })
            .icon(Icon::ArrowRightToLine)
            .shortcut("W")
            .disabled(!inside || locked),
            Item::separator(),
        ];
        items.extend(self.copy_items());
        items.push(Item::separator());
        if !sound {
            items.push(
                self.entry("Crop…", |project, cx| {
                    project.open_inspector(InspectorTab::Picture, cx);
                    project.set_tool(PreviewTool::Crop, cx);
                })
                .icon(Icon::Crop)
                .disabled(locked),
            );
        }
        items.push(self.entry("Speed…", open(InspectorTab::Speed)).icon(Icon::Gauge).disabled(held));
        items.push(
            self.entry("Play backwards", move |project, cx| project.toggle_reversed(id, cx))
                .icon(Icon::Rewind)
                .checked(reversed)
                .disabled(held || locked),
        );
        if main {
            items.push(
                self.entry("Freeze the picture at the playhead", |project, cx| {
                    project.freeze_frame(cx)
                })
                .icon(Icon::Snowflake)
                .shortcut("Shift+F")
                .disabled(!inside || locked),
            );
        }
        if !sound {
            items.push(
                self.entry("Add keyframes at the playhead", move |project, cx| {
                    project.add_all_keyframes(id, cx)
                })
                .icon(Icon::DiamondPlus)
                .disabled(!inside || locked),
            );
            items.push(Item::separator());
            if main {
                items.push(
                    self.entry("Move to an overlay track", move |project, cx| {
                        project.lift_to_overlay(id, cx)
                    })
                    .icon(Icon::Layers)
                    .disabled(locked),
                );
            } else {
                items.push(
                    self.entry("Move to the main track", move |project, cx| {
                        let start = project.video.clip_span(id).map_or(0.0, |(start, _)| start);
                        project.move_clip_to(id, crate::project::DropPlace::Main, start, cx);
                    })
                    .icon(Icon::Film)
                    .disabled(locked),
                );
            }
            items.push(
                self.entry("Detach the sound", move |project, cx| {
                    project.select_clip(id, cx);
                    project.detach_audio(cx);
                })
                .icon(Icon::Unlink)
                .shortcut(with_command("Shift+D"))
                .disabled(!detachable),
            );
        }
        if heard {
            items.push(
                self.entry("Mark the beats", move |project, cx| project.toggle_beats(id, cx))
                    .icon(Icon::Drum)
                    .shortcut("M")
                    .checked(beats),
            );
        }
        items.push(Item::separator());
        if let Some((media, name)) = picked {
            let name = if name.chars().count() > 24 {
                format!("{}…", name.chars().take(23).collect::<String>())
            } else {
                name
            };
            items.push(
                self.entry(format!("Replace with {name}"), move |project, cx| {
                    project.replace_media(id, media, cx)
                })
                .icon(Icon::Replace)
                .disabled(locked),
            );
        }
        items.push(
            self.own_entry("Replace with a file…", cx, move |this, _, cx| {
                this.pick_replacement(id, cx)
            })
            .icon(Icon::Replace)
            .disabled(locked),
        );
        items.push(self.entry("Show in the library", move |project, cx| {
            project.select_media(project.clip_media(id), cx);
            project.open_browser(if sound { BrowserTab::Audio } else { BrowserTab::Media }, cx);
        })
        .icon(Icon::FolderOpen));
        items.push(Item::separator());
        items.push(self.delete_item().disabled(locked));
        items
    }

    fn key_items(&self, id: ClipId, at: f64, cx: &Context<Self>) -> Items {
        use editor::keyframes::Easing;
        let now = self.project.read(cx).easing_at(id, at);
        let mut items = vec![Item::label("On to the next keyframe")];
        items.extend(Easing::ALL.into_iter().map(|easing| {
            self.entry(easing.label(), move |project, cx| {
                project.set_easing(id, at, easing, cx)
            })
            .checked(now == Some(easing))
        }));
        items.push(Item::separator());
        items.push(
            self.entry("Delete the keyframe", move |project, cx| {
                project.ui.keyframe = None;
                project.delete_keyframes_at(id, at, cx);
            })
            .icon(Icon::DiamondMinus)
            .shortcut("Del")
            .variant(ContextMenuItemVariant::Destructive),
        );
        items
    }

    fn item_items(&self, track: TextTrack, id: CaptionId, cx: &Context<Self>) -> Items {
        let project = self.project.read(cx);
        let several = project.track(track).selection_len() > 1;
        let inside = project
            .track(track)
            .get(id)
            .is_some_and(|item| item.start < project.playhead && project.playhead < item.end);
        let mut items = vec![
            self.entry("Edit the text…", move |project, cx| project.edit_text(track, id, cx)).icon(Icon::Pencil),
            self.entry("Split at the playhead", move |project, cx| {
                project.split_item(track, id, cx)
            })
            .icon(Icon::SquareSplitHorizontal)
            .shortcut("S")
            .disabled(!inside),
            if several {
                self.entry("Join the selected", |project, cx| project.merge_selected(cx)).icon(Icon::FoldHorizontal)
            } else {
                self.entry("Join with the next", move |project, cx| {
                    project.merge_with_next(track, id, cx)
                })
                .icon(Icon::FoldHorizontal)
            },
            Item::separator(),
        ];
        items.extend(self.copy_items());
        items.push(Item::separator());
        items.push(self.select_all_of(track));
        items.push(self.delete_item());
        items
    }

    fn select_all_of(&self, track: TextTrack) -> Item {
        let label = if track == TextTrack::Captions {
            "Select all captions"
        } else {
            "Select all texts"
        };
        self.entry(label, move |project, cx| {
            project.clear_selection(cx);
            project.track_mut(track).select_all();
        })
        .icon(Icon::SquareDashed)
    }

    fn paste_item(&self, time: f64, cx: &Context<Self>) -> Item {
        let can = self.project.read(cx).can_paste();
        self.entry("Paste here", move |project, cx| {
            project.seek(time, cx);
            project.paste(cx);
        })
        .icon(Icon::ClipboardPaste)
        .shortcut(with_command("V"))
        .disabled(!can)
    }

    fn space_items(&self, time: f64, cx: &mut Context<Self>) -> Items {
        vec![
            self.paste_item(time, cx),
            self.entry("Select everything", |project, cx| project.select_all(cx))
                .icon(Icon::SquareDashed)
                .shortcut(with_command("A")),
            Item::separator(),
            self.own_entry("Import media…", cx, |this, _, cx| this.pick_files(cx)).icon(Icon::ImagePlus),
            self.entry("Split every track at the playhead", |project, cx| {
                project.split_all_tracks(cx)
            })
            .icon(Icon::SquareSplitHorizontal)
            .shortcut(with_command("Shift+B")),
        ]
    }

    /// Right on the empty part of a lane.
    fn gap_items(&self, lane: LaneId, time: f64, cx: &mut Context<Self>) -> Items {
        let project = self.project.read(cx);
        let clips = clips_on(project, TrackId::Lane(lane));
        let locked = project
            .video
            .lanes()
            .iter()
            .any(|other| other.id == lane && other.locked);
        let from = clips
            .iter()
            .rev()
            .find(|clip| clip.end() <= time)
            .map_or(0.0, |clip| clip.end());
        let after: Vec<ClipId> = clips
            .iter()
            .filter(|clip| clip.start >= time)
            .map(|clip| clip.id)
            .collect();
        let to = clips.iter().map(|clip| clip.start).find(|start| *start >= time);
        let gap = to.map(|to| to - from).filter(|gap| *gap > 1e-3 && !locked);
        let mut items = vec![
            self.entry("Close this gap", move |project, cx| {
                let Some(gap) = gap else {
                    return;
                };
                project.checkpoint();
                project.clear_selection(cx);
                for clip in &after {
                    project.video.toggle_selected(*clip);
                }
                project.move_selection(-gap, cx);
                project.clear_selection(cx);
                project.finish_drag(cx);
            })
            .icon(Icon::FoldHorizontal)
            .disabled(gap.is_none()),
            self.entry("Close every gap on this track", move |project, cx| {
                project.close_gaps(lane, cx)
            })
            .icon(Icon::FoldHorizontal)
            .disabled(locked || clips.len() < 2),
            Item::separator(),
        ];
        items.extend(self.space_items(time, cx));
        items
    }

    fn ruler_items(&self, time: f64, cx: &Context<Self>) -> Items {
        let project = self.project.read(cx);
        let marked = project.mark_in.is_some() || project.mark_out.is_some();
        vec![
            self.entry("Export from here", move |project, cx| {
                project.seek(time, cx);
                project.set_mark_in(cx);
            })
            .icon(Icon::Flag)
            .shortcut("I"),
            self.entry("Export up to here", move |project, cx| {
                project.seek(time, cx);
                project.set_mark_out(cx);
            })
            .icon(Icon::Flag)
            .shortcut("O"),
            self.entry("Clear the marks", |project, cx| project.clear_marks(cx))
                .icon(Icon::X)
                .shortcut("X")
                .disabled(!marked),
            Item::separator(),
            self.paste_item(time, cx),
        ]
    }

    pub(super) fn cut_menu(&mut self, clip: ClipId, position: Point<Pixels>, cx: &mut Context<Self>) {
        let now = self.project.read(cx).video.transition_after(clip);
        let duration = now.map_or(DEFAULT_TRANSITION, |now| now.duration);
        let mut items = vec![Item::label("Transition")];
        items.extend(TransitionKind::ALL.into_iter().map(|kind| {
            self.entry(kind.label(), move |project, cx| {
                project.checkpoint();
                project.clear_selection(cx);
                project.video.set_transition(clip, Some(Transition { kind, duration }));
                project.selected_transition = Some(clip);
                project.finish_drag(cx);
            })
            .checked(now.is_some_and(|now| now.kind == kind))
        }));
        items.push(Item::separator());
        items.push(
            self.entry("Use on every cut", move |project, cx| {
                project.transition_to_all(now, cx)
            })
            .icon(Icon::Layers)
            .disabled(now.is_none()),
        );
        items.push(
            self.entry("Remove", move |project, cx| {
                project.checkpoint();
                project.video.set_transition(clip, None);
                project.finish_drag(cx);
            })
            .icon(Icon::Trash2)
            .variant(ContextMenuItemVariant::Destructive)
            .disabled(now.is_none()),
        );
        self.show_menu(items, position, cx);
    }

    pub(super) fn text_track_menu(&mut self, track: TextTrack, position: Point<Pixels>, cx: &mut Context<Self>) {
        let items = vec![self.select_all_of(track), Item::separator(), self.delete_all_of(track)];
        self.show_menu(items, position, cx);
    }

    fn delete_all_of(&self, track: TextTrack) -> Item {
        let label = if track == TextTrack::Captions {
            "Delete all captions"
        } else {
            "Delete all texts"
        };
        self.entry(label, move |project, cx| {
            project.clear_selection(cx);
            project.track_mut(track).select_all();
            project.delete_selected(cx);
        })
        .icon(Icon::Trash2)
        .variant(ContextMenuItemVariant::Destructive)
    }

    /// For the head of a track.
    pub(super) fn track_menu(&mut self, track: TrackId, position: Point<Pixels>, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        let (hidden, muted, locked) = super::scene::track_state(project, track);
        let clips: Vec<ClipId> = clips_on(project, track).iter().map(|clip| clip.id).collect();
        let none = clips.is_empty();
        let mut items = vec![
            self.own_entry("Rename…", cx, move |this, window, cx| this.rename(track, window, cx)).icon(Icon::Pencil),
            self.entry(if locked { "Unlock" } else { "Lock" }, move |project, cx| {
                project.set_track_locked(track, !locked, cx)
            })
            .icon(if locked { Icon::LockOpen } else { Icon::Lock }),
            self.entry(if hidden { "Show" } else { "Hide" }, move |project, cx| {
                project.set_track_hidden(track, !hidden, cx)
            })
            .icon(if hidden { Icon::Eye } else { Icon::EyeOff }),
            self.entry(if muted { "Unmute" } else { "Mute" }, move |project, cx| {
                project.set_track_muted(track, !muted, cx)
            })
            .icon(if muted { Icon::Volume2 } else { Icon::VolumeX }),
            self.own_entry("Volume…", cx, move |this, _, cx| {
                this.volume_of = Some(track);
                cx.notify();
            })
            .icon(Icon::SlidersHorizontal),
            Item::separator(),
        ];
        if let TrackId::Lane(id) = track {
            let lanes = self.project.read(cx).video.lanes();
            let kind = lanes.iter().find(|lane| lane.id == id).map(|lane| lane.kind);
            let same: Vec<LaneId> = lanes
                .iter()
                .filter(|lane| Some(lane.kind) == kind)
                .map(|lane| lane.id)
                .collect();
            let index = same.iter().position(|lane| *lane == id).unwrap_or(0);
            // Overlays are listed bottom first, sounds top first.
            let up = kind == Some(LaneKind::Video);
            let place = |up: bool| {
                if up {
                    Some(index + 1).filter(|at| *at < same.len())
                } else {
                    index.checked_sub(1)
                }
            };
            let moves = [
                (Icon::ArrowUp, "Move the track up", place(up)),
                (Icon::ArrowDown, "Move the track down", place(!up)),
            ];
            for (icon, label, to) in moves {
                items.push(
                    self.entry(label, move |project, cx| {
                        if let Some(to) = to {
                            project.move_lane(id, to, cx);
                        }
                    })
                    .icon(icon)
                    .disabled(to.is_none()),
                );
            }
            items.push(
                self.entry("Close every gap", move |project, cx| project.close_gaps(id, cx))
                    .icon(Icon::FoldHorizontal)
                    .disabled(locked || clips.len() < 2),
            );
            items.push(Item::separator());
        }
        let all = clips.clone();
        items.push(
            self.entry("Select its clips", move |project, cx| {
                project.clear_selection(cx);
                all.iter().for_each(|clip| project.video.toggle_selected(*clip));
            })
            .icon(Icon::SquareDashed)
            .disabled(none),
        );
        let label = if track == TrackId::Main {
            "Delete its clips"
        } else {
            "Delete the track"
        };
        items.push(
            self.entry(label, move |project, cx| {
                project.clear_selection(cx);
                clips.iter().for_each(|clip| project.video.toggle_selected(*clip));
                project.delete_selected(cx);
            })
            .icon(Icon::Trash2)
            .variant(ContextMenuItemVariant::Destructive)
            .disabled(none || locked),
        );
        self.show_menu(items, position, cx);
    }
}
