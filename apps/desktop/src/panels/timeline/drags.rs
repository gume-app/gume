//! Dragging on the timeline: scrubbing, moving, trimming, fades, keyframes
//! and the selection rectangle.

use std::time::Duration;

use gpui::{Context, CursorStyle, MouseDownEvent, Pixels, Point, SharedString, Window, px};

use super::paint::Scene;
use super::scene::{self, Rect, Shift};
use super::view::{self, Hit, RULER_HEIGHT, Row, RowKind, Shown, Target, View, clips_on, is_free, snap};
use super::{Timeline, edge_name};
use crate::captions::{CaptionId, Edge, SelectMode, format_timestamp};
use crate::project::{DropPlace, Marquee, Project, TextTrack};
use crate::theme::SemanticColors;
use crate::video_track::{ClipId, LaneId, LaneKind, LaneTarget, TrackId, VideoTrack};

/// How far the mouse goes before a press becomes a drag.
const THRESHOLD: f32 = 4.;
/// How close, on screen, an edge must come to snap.
const SNAP_PIXELS: f32 = 8.;
/// Held this close to the sides, a drag scrolls.
const SCROLL_EDGE: f32 = 26.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DragKind {
    Playhead,
    /// One end of the stretch marked for export.
    Mark(Edge),
    /// The whole view, with the middle button.
    Pan,
    Across,
    Down,
    Marquee {
        add: bool,
    },
    /// Clips that land where they are dropped.
    Carry(ClipId),
    /// Lane clips, texts and captions of several tracks, moving together at
    /// once. The one held is a clip or an item.
    SlideClip(ClipId),
    SlideItem(TextTrack, CaptionId),
    TrimClip(ClipId, Edge),
    TrimLaneClip(ClipId, Edge),
    TrimItem(TextTrack, CaptionId, Edge),
    Fade(ClipId, Edge),
    /// A keyframe, seconds into its clip where it is now.
    Key(ClipId, f64),
    /// A track, by its head.
    Lane(LaneId),
}

/// Where carried clips would land now.
#[derive(Clone, Debug)]
pub(super) struct Carried {
    pub clips: Vec<Shown>,
    pub target: Target,
    /// How far they went, in seconds.
    pub moved: f64,
    pub sound: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Drag {
    pub kind: DragKind,
    /// The mouse went far enough to mean it.
    pub began: bool,
    /// Pressed without Ctrl or Shift.
    plain: bool,
    origin: Point<Pixels>,
    at: Point<Pixels>,
    /// What the dragged thing measured when the drag began: a start time,
    /// or see `trimmed`.
    start_value: f64,
    /// Seconds the view scrolled on its own meanwhile.
    scrolled: f64,
    /// The view when the drag began: seconds at the left, pixels down.
    from: (f64, f32),
    /// Times to snap to, in order.
    points: Vec<f64>,
    snapped: Option<f64>,
    pub carried: Option<Carried>,
    note: Option<SharedString>,
}

/// What a clip's dragged edge measures, in timeline seconds: it changes by
/// just as much as a trim moves the edge. A main-track clip always starts
/// where the one before ends, so there its start shows only in the length.
fn trimmed(video: &VideoTrack, kind: DragKind) -> Option<f64> {
    match kind {
        DragKind::TrimClip(id, edge) => {
            let duration = video.placed().find(|placed| placed.clip.id == id)?.clip.duration;
            Some(if edge == Edge::Start { -duration } else { duration })
        }
        DragKind::TrimLaneClip(id, edge) => {
            let (_, clip) = video.lane_clip(id)?;
            Some(if edge == Edge::Start { clip.start } else { clip.duration })
        }
        _ => None,
    }
}

impl Drag {
    pub(super) fn cursor(&self) -> CursorStyle {
        match self.kind {
            DragKind::Playhead | DragKind::Marquee { .. } | DragKind::Across | DragKind::Down => CursorStyle::Arrow,
            DragKind::Mark(_)
            | DragKind::TrimClip(..)
            | DragKind::TrimLaneClip(..)
            | DragKind::TrimItem(..)
            | DragKind::Fade(..)
            | DragKind::Key(..) => CursorStyle::ResizeLeftRight,
            _ if self.began => CursorStyle::ClosedHand,
            _ => CursorStyle::PointingHand,
        }
    }

    pub(super) fn at(&self) -> Point<Pixels> {
        self.at
    }

    /// The clips drawn faded in their old place.
    pub(super) fn carried(&self) -> Vec<ClipId> {
        self.carried
            .iter()
            .flat_map(|carried| carried.clips.iter().map(|clip| clip.id))
            .collect()
    }

    pub(super) fn shift(&self, video: &VideoTrack) -> Shift {
        match self.kind {
            DragKind::TrimClip(id, Edge::Start) if self.began => {
                Some((id, trimmed(video, self.kind)? - self.start_value))
            }
            _ => None,
        }
    }

    /// Whether it follows the mouse sideways, so the view may scroll along.
    fn scrolls(&self) -> bool {
        self.began
            && !matches!(
                self.kind,
                DragKind::Pan | DragKind::Across | DragKind::Down | DragKind::Lane(_)
            )
    }
}

/// How long a clip's sound fades in and out.
fn fades(project: &Project, clip: ClipId) -> Option<(f64, f64)> {
    project.video.timing(clip).map(|(_, fade_in, fade_out, _)| (fade_in, fade_out))
}

/// Which way to drag what was pressed: one clip, or clips that share a lane,
/// can change tracks; a mixed selection slides along them.
fn moving(project: &Project, clip: ClipId) -> DragKind {
    let selected = project.selected();
    if project.video.clip_index(clip).is_some() {
        return DragKind::Carry(clip);
    }
    let track = project.video.track_of(clip);
    let together = selected.clips.iter().all(|id| project.video.track_of(*id) == track);
    if together && selected.texts.is_empty() && selected.captions.is_empty() {
        DragKind::Carry(clip)
    } else {
        DragKind::SlideClip(clip)
    }
}

/// Where a drag may snap: the start, the playhead, the marks, the beats, and
/// the edges of everything that stays where it is.
fn snap_points(project: &Project, kind: DragKind) -> Vec<f64> {
    let selected = project.selected();
    let held: &[ClipId] = match kind {
        DragKind::TrimClip(id, _) | DragKind::TrimLaneClip(id, _) | DragKind::Fade(id, _) | DragKind::Key(id, _) => {
            &[id]
        }
        DragKind::Carry(_) | DragKind::SlideClip(_) | DragKind::SlideItem(..) => &selected.clips,
        _ => &[],
    };
    let mut points = vec![0.0];
    points.extend(project.mark_in.iter().chain(&project.mark_out));
    if kind != DragKind::Playhead {
        points.push(project.playhead);
    }
    points.extend(project.beat_times());
    // The main track closes up behind clips carried away.
    let carried = matches!(kind, DragKind::Carry(_));
    let mut start = 0.0;
    for clip in clips_on(project, TrackId::Main) {
        if held.contains(&clip.id) && carried {
            continue;
        }
        points.push(start);
        // Those after a trimmed clip move along with its end.
        if matches!(kind, DragKind::TrimClip(id, _) if id == clip.id) {
            break;
        }
        start += clip.duration;
        points.push(start);
    }
    for lane in project.video.lanes() {
        for clip in lane.clips.iter().filter(|clip| !held.contains(&clip.id)) {
            points.extend([clip.start, clip.end()]);
        }
    }
    for which in [TextTrack::Captions, TextTrack::Texts] {
        let track = project.track(which);
        for item in track.captions() {
            let dragged = match kind {
                DragKind::SlideItem(..) | DragKind::SlideClip(_) => track.is_selected(item.id),
                DragKind::TrimItem(on, id, _) => on == which && id == item.id,
                _ => false,
            };
            if !dragged {
                points.extend([item.start, item.end]);
            }
        }
    }
    points.sort_by(f64::total_cmp);
    points
}

/// When the first and the last of the things sliding together are.
fn sliding_span(project: &Project) -> Option<(f64, f64)> {
    let selected = project.selected();
    let clips = selected
        .clips
        .iter()
        .filter(|id| project.video.clip_index(**id).is_none());
    let clips = clips.filter_map(|id| project.video.clip_span(*id));
    let items = project
        .texts
        .selected_captions()
        .chain(project.captions.selected_captions());
    clips
        .chain(items.map(|item| (item.start, item.end)))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

fn slid_to(project: &Project, kind: DragKind) -> Option<f64> {
    match kind {
        DragKind::SlideClip(id) => project.video.clip_span(id).map(|(start, _)| start),
        DragKind::SlideItem(track, id) => project.track(track).get(id).map(|item| item.start),
        _ => None,
    }
}

impl Timeline {
    pub(super) fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        self.volume_of = None;
        let mode = SelectMode::from_modifiers(event.modifiers.shift, event.modifiers.secondary());
        if let Some(pause) = self.pause_at(event.position, self.project.read(cx)) {
            return self.project.update(cx, |project, cx| project.toggle_pause(pause, cx));
        }
        let hit = self.hit(event.position, self.project.read(cx));
        let double = event.click_count == 2;
        let kind = match hit {
            Hit::Ruler => DragKind::Playhead,
            Hit::Mark(edge) => DragKind::Mark(edge),
            Hit::Across => DragKind::Across,
            Hit::Down => DragKind::Down,
            Hit::Row(_) | Hit::Empty => DragKind::Marquee {
                add: mode != SelectMode::Replace,
            },
            Hit::Item(track, id) | Hit::ItemEdge(track, id, _) if double => {
                return self.project.update(cx, |project, cx| project.edit_text(track, id, cx));
            }
            Hit::ClipEdge(id, edge) if mode == SelectMode::Replace => self.project.update(cx, |project, cx| {
                if !project.video.is_selected(id) {
                    project.select_clip(id, cx);
                }
                if project.video.clip_index(id).is_some() {
                    DragKind::TrimClip(id, edge)
                } else {
                    DragKind::TrimLaneClip(id, edge)
                }
            }),
            Hit::ItemEdge(track, id, edge) if mode == SelectMode::Replace => {
                self.project
                    .update(cx, |project, cx| project.select_only_item(track, id, cx));
                DragKind::TrimItem(track, id, edge)
            }
            Hit::Fade(id, edge) => DragKind::Fade(id, edge),
            Hit::Key(id, at) => {
                self.project
                    .update(cx, |project, cx| project.select_keyframe(id, at, cx));
                DragKind::Key(id, at)
            }
            Hit::Clip(id) | Hit::ClipEdge(id, _) => {
                let kind = self.project.update(cx, |project, cx| {
                    project.press_clip(id, mode, cx);
                    project.video.is_selected(id).then(|| moving(project, id))
                });
                // Taken out of the selection: nothing to drag.
                let Some(kind) = kind else {
                    return;
                };
                kind
            }
            Hit::Item(track, id) | Hit::ItemEdge(track, id, _) => {
                let selected = self.project.update(cx, |project, cx| {
                    project.select_item(track, id, mode, cx);
                    project.track(track).is_selected(id)
                });
                if !selected {
                    return;
                }
                DragKind::SlideItem(track, id)
            }
        };
        self.hold(kind, event.position, cx);
        if let Some(drag) = &mut self.drag {
            drag.plain = mode == SelectMode::Replace;
        }
        // These act at once.
        if matches!(kind, DragKind::Playhead | DragKind::Across | DragKind::Down) {
            self.drag_to(event.position, cx);
        }
    }

    /// The mouse went down on something.
    pub(super) fn hold(&mut self, kind: DragKind, position: Point<Pixels>, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        let start_value = match kind {
            DragKind::TrimClip(..) | DragKind::TrimLaneClip(..) => trimmed(&project.video, kind).unwrap_or(0.0),
            DragKind::Carry(id) => project.video.clip_span(id).map_or(0.0, |(start, _)| start),
            DragKind::SlideClip(_) | DragKind::SlideItem(..) => slid_to(project, kind).unwrap_or(0.0),
            DragKind::TrimItem(track, id, edge) => project
                .track(track)
                .get(id)
                .map_or(0.0, |item| if edge == Edge::Start { item.start } else { item.end }),
            DragKind::Fade(id, edge) => {
                let (fade_in, fade_out) = fades(project, id).unwrap_or_default();
                if edge == Edge::Start { fade_in } else { fade_out }
            }
            DragKind::Key(_, at) => at,
            DragKind::Mark(edge) => project
                .marked_range()
                .map_or(0.0, |(from, to)| if edge == Edge::Start { from } else { to }),
            _ => 0.0,
        };
        self.drag = Some(Drag {
            kind,
            began: false,
            plain: true,
            origin: position,
            at: position,
            start_value,
            scrolled: 0.0,
            from: (self.left, self.scrolled),
            points: Vec::new(),
            snapped: None,
            carried: None,
            note: None,
        });
        cx.notify();
    }

    /// The press became a drag. False if this can't be dragged.
    fn begin(&mut self, kind: DragKind, cx: &mut Context<Self>) -> bool {
        let points = self.project.update(cx, |project, cx| {
            let clip = match kind {
                DragKind::Carry(id)
                | DragKind::TrimClip(id, _)
                | DragKind::TrimLaneClip(id, _)
                | DragKind::Fade(id, _)
                | DragKind::Key(id, _) => Some(id),
                _ => None,
            };
            if clip.is_some_and(|clip| project.video.is_locked(clip)) {
                project.status = Some("That track is locked: unlock it to change its clips".into());
                cx.notify();
                return None;
            }
            // One undo step, whatever the drag ends up changing. Clips that
            // are carried record theirs where they land.
            if matches!(
                kind,
                DragKind::TrimClip(..)
                    | DragKind::TrimLaneClip(..)
                    | DragKind::TrimItem(..)
                    | DragKind::SlideClip(_)
                    | DragKind::SlideItem(..)
                    | DragKind::Fade(..)
                    | DragKind::Key(..)
            ) {
                project.checkpoint();
            }
            if let DragKind::Marquee { add } = kind {
                project.begin_marquee(add, cx);
            }
            Some(snap_points(project, kind))
        });
        let (Some(points), Some(drag)) = (points, &mut self.drag) else {
            self.drag = None;
            return false;
        };
        (drag.points, drag.began) = (points, true);
        true
    }

    pub(super) fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.at = position;
        let kind = drag.kind;
        if !drag.began {
            let (x, y) = ((position.x - drag.origin.x).abs(), (position.y - drag.origin.y).abs());
            let at_once = matches!(
                kind,
                DragKind::Playhead | DragKind::Across | DragKind::Down | DragKind::Pan
            );
            if (!at_once && x.max(y) < px(THRESHOLD)) || !self.begin(kind, cx) {
                return;
            }
        }
        self.apply(cx);
        self.scroll_along(cx);
        cx.notify();
    }

    /// Brings what is dragged to where the mouse is. Each step sets the
    /// whole result from where the drag began, so limits never make it
    /// drift from the mouse.
    fn apply(&mut self, cx: &mut Context<Self>) {
        let view = self.view();
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let (x, y) = self.local(drag.at);
        let moved = view.seconds((drag.at.x - drag.origin.x) / px(1.0)) + drag.scrolled;
        let target = drag.start_value + moved;
        let snapping = self.project.read(cx).ui.snapping;
        let reach = if snapping { view.seconds(SNAP_PIXELS) } else { -1.0 };
        let points = std::mem::take(&mut drag.points);
        let closest = |edges: &[f64]| snap(&points, edges, reach);
        // Snaps one edge, that is at `edge` when the value is `target`.
        let settle = |target: f64, edges: &[f64]| match closest(edges) {
            Some((point, shift)) => (target + shift, Some(point)),
            None => (target, None),
        };
        (drag.snapped, drag.note) = (None, None);
        let project = self.project.clone();
        match drag.kind {
            DragKind::Playhead => {
                let time = view.time(x);
                let (time, snapped) = settle(time, &[time]);
                drag.snapped = snapped;
                project.update(cx, |project, cx| {
                    // Cuts may lie between frames; anywhere else is a frame.
                    let time = if snapped.is_some() { time } else { project.nearest_frame(time) };
                    project.seek(time, cx)
                });
            }
            DragKind::Mark(edge) => {
                let (time, snapped) = settle(target, &[target]);
                drag.snapped = snapped;
                drag.note = Some(format_timestamp(time).into());
                project.update(cx, |project, cx| {
                    let (from, to) = project.marked_range().unwrap_or((0.0, project.duration()));
                    let least = 1.0 / project.frame_rate();
                    match edge {
                        Edge::Start => project.mark_in = Some(time.clamp(0.0, (to - least).max(0.0))),
                        Edge::End => project.mark_out = Some(time.max(from + least).min(project.duration())),
                    }
                    cx.notify();
                });
            }
            DragKind::Pan => {
                let (left, down) = drag.from;
                (self.left, self.scrolled) = (left - moved, down - (drag.at.y - drag.origin.y) / px(1.0));
                self.scroll_by(0.0, 0.0, cx);
            }
            DragKind::Across => {
                let state = project.read(cx);
                let shown = view.right() - view.left;
                let all = view::most_left(state, &view) + shown;
                self.left = (f64::from(x / view.width) * all - shown / 2.0).clamp(0.0, (all - shown).max(0.0));
            }
            DragKind::Down => {
                let most = self.rows.most_scroll(view.height);
                self.scrolled = (y / view.height * (most + view.height) - view.height / 2.0).clamp(0.0, most);
            }
            DragKind::Marquee { .. } => {
                let marquee = self.marquee(&drag, &view);
                project.update(cx, |project, cx| project.drag_marquee(&marquee, cx));
            }
            DragKind::Carry(id) => self.carry(&mut drag, id, target, &view, reach, &points, cx),
            DragKind::SlideClip(_) | DragKind::SlideItem(..) => project.update(cx, |project, cx| {
                let (Some(now), Some((first, last))) = (slid_to(project, drag.kind), sliding_span(project)) else {
                    return;
                };
                let by = target - now;
                let (by, snapped) = settle(by, &[first + by, last + by]);
                let went = project.move_selection(by, cx);
                drag.snapped = snapped.filter(|_| (went - by).abs() < 1e-6);
                drag.note = Some(format_timestamp(now + went).into());
            }),
            DragKind::TrimClip(id, edge) | DragKind::TrimLaneClip(id, edge) => project.update(cx, |project, cx| {
                let Some((start, _)) = project.video.clip_span(id) else {
                    return;
                };
                // Where the edge is seen, for this value.
                let seen = match (drag.kind, edge) {
                    (DragKind::TrimClip(..), Edge::Start) => start + moved,
                    (_, Edge::Start) => target,
                    _ => start + target,
                };
                let (target, snapped) = settle(target, &[seen]);
                if let Some(current) = trimmed(&project.video, drag.kind) {
                    if matches!(drag.kind, DragKind::TrimClip(..)) {
                        project.trim_clip(id, edge, target - current, cx);
                    } else {
                        project.trim_lane_clip(id, edge, target - current, cx);
                    }
                }
                let reached = trimmed(&project.video, drag.kind).is_some_and(|now| (now - target).abs() < 1e-6);
                drag.snapped = snapped.filter(|_| reached);
                let long = project.video.clip_span(id).map_or(0.0, |(start, end)| end - start);
                drag.note = Some(format!("{long:.1} s").into());
            }),
            DragKind::TrimItem(track, id, edge) => project.update(cx, |project, cx| {
                let (target, snapped) = settle(target, &[target]);
                let now = project
                    .track(track)
                    .get(id)
                    .map(|item| if edge == Edge::Start { item.start } else { item.end });
                if let Some(now) = now {
                    project.trim_item(track, id, edge, target - now, cx);
                }
                if let Some(item) = project.track(track).get(id) {
                    drag.note = Some(format!("{:.1} s", item.end - item.start).into());
                }
                drag.snapped = snapped;
            }),
            DragKind::Fade(id, edge) => project.update(cx, |project, cx| {
                let Some(before) = fades(project, id) else {
                    return;
                };
                let long = if edge == Edge::Start {
                    target
                } else {
                    drag.start_value - moved
                };
                // Short ones are most likely meant to go.
                let long = if long < view.seconds(6.0) { 0.0 } else { long };
                let (fade_in, fade_out) = if edge == Edge::Start {
                    (long, before.1)
                } else {
                    (before.0, long)
                };
                project.video.set_fades(id, fade_in, fade_out);
                let (fade_in, fade_out) = fades(project, id).unwrap_or_default();
                let now = if edge == Edge::Start { fade_in } else { fade_out };
                drag.note = Some(format!("{} {now:.1} s", edge_name(edge)).into());
                cx.notify();
            }),
            DragKind::Key(id, now) => project.update(cx, |project, cx| {
                let Some((start, end)) = project.video.clip_span(id) else {
                    return;
                };
                let (time, snapped) = settle(start + target, &[start + target]);
                let to = (time - start).clamp(0.0, end - start);
                // Those of another moment are not swept along.
                let others = project.video.keyframe_times(id, None);
                let taken = others
                    .iter()
                    .any(|at| (at - now).abs() > 0.011 && (at - to).abs() < 0.011);
                if !taken {
                    project.move_keyframes(id, now, to, cx);
                    project.ui.keyframe = Some((id, to));
                    drag.kind = DragKind::Key(id, to);
                }
                drag.snapped = snapped;
                drag.note = Some(format!("{to:.1} s").into());
            }),
            DragKind::Lane(_) => {}
        }
        drag.points = points;
        self.drag = Some(drag);
    }

    #[allow(clippy::too_many_arguments)]
    fn carry(&self, drag: &mut Drag, id: ClipId, target: f64, view: &View, reach: f64, points: &[f64], cx: &gpui::App) {
        let project = self.project.read(cx);
        let on_main = project.video.clip_index(id).is_some();
        let ids = project.selected().clips;
        let clips: Vec<Shown> = match drag.carried.take() {
            Some(carried) => carried.clips,
            None => {
                let Some(track) = project.video.track_of(id) else {
                    return;
                };
                clips_on(project, track)
                    .into_iter()
                    .filter(|clip| ids.contains(&clip.id))
                    .collect()
            }
        };
        let sound = project
            .video
            .lane_clip(id)
            .is_some_and(|(lane, _)| lane.kind == LaneKind::Audio);
        let several = ids.len() > 1;
        let (_, y) = self.local(drag.at);
        let mut to = view::target_at(project, &self.rows, y - view.top, sound);
        let own = project
            .video
            .track_of(id)
            .and_then(|track| self.rows.find(RowKind::Track(track)));
        // Only one at a time changes between the main track and the lanes.
        if several && on_main != (to.place == DropPlace::Main) {
            let place = match project.video.track_of(id) {
                Some(TrackId::Lane(lane)) => DropPlace::Lane(lane),
                _ => DropPlace::Main,
            };
            to = Target {
                place,
                row: own,
                line: own.map_or(0.0, |row| row.y),
            };
        }
        let first = clips.first().map_or(target, |clip| clip.start);
        let mut moved = (target - drag.start_value).max(-first);
        if to.place != DropPlace::Main {
            let last = clips.last().map_or(target, Shown::end);
            if let Some((point, shift)) = snap(points, &[first + moved, last + moved], reach)
                && first + moved + shift >= -1e-9
            {
                moved += shift;
                drag.snapped = Some(point);
            }
            drag.note = Some(format_timestamp(drag.start_value + moved).into());
        }
        // Where another clip is in the way, a new track opens beside it.
        if let (DropPlace::Lane(lane), Some(row)) = (to.place, to.row) {
            let free = |clip: &Shown| is_free(project, lane, clip.start + moved, clip.end() + moved, &ids);
            if !clips.iter().all(free) {
                to = view::beside_lane(project, row, lane);
            }
        }
        drag.carried = Some(Carried {
            clips,
            target: to,
            moved,
            sound,
        });
    }

    fn marquee(&self, drag: &Drag, view: &View) -> Marquee {
        let (x, y, width, height) = self.marquee_rect(drag, view);
        let touched = |row: &&Row| row.y < y + height && row.bottom() > y;
        let kinds: Vec<RowKind> = self.rows.list.iter().filter(touched).map(|row| row.kind).collect();
        let tracks = kinds.iter().filter_map(|kind| match kind {
            RowKind::Track(track) => Some(*track),
            _ => None,
        });
        Marquee {
            tracks: tracks.collect(),
            texts: kinds.contains(&RowKind::Texts),
            captions: kinds.contains(&RowKind::Captions),
            from: view.time(x),
            to: view.time(x + width),
        }
    }

    /// In pixels, y from the top of the first row. It stays on the clips
    /// where it began when the view scrolls.
    fn marquee_rect(&self, drag: &Drag, view: &View) -> (f32, f32, f32, f32) {
        let (from_x, from_y) = self.local(drag.origin);
        let (x, y) = self.local(drag.at);
        let from_x = from_x - (drag.scrolled * view.scale) as f32;
        let from_y = from_y - (self.scrolled - drag.from.1);
        (
            from_x.min(x),
            from_y.min(y) - view.top,
            (from_x - x).abs(),
            (from_y - y).abs(),
        )
    }

    /// Goes on scrolling while the mouse is held at the edge of the view.
    fn scroll_along(&mut self, cx: &mut Context<Self>) {
        if self.scrolling.is_some() || self.scroll_speed() == (0.0, 0.0) {
            return;
        }
        self.scrolling = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let goes_on = this.update(cx, |this, cx| {
                    let (across, down) = this.scroll_speed();
                    if (across, down) == (0.0, 0.0) {
                        this.scrolling = None;
                        return false;
                    }
                    let left = this.left;
                    let across = this.view().seconds(across);
                    this.scroll_by(across, down, cx);
                    if let Some(drag) = &mut this.drag {
                        drag.scrolled += this.left - left;
                    }
                    this.apply(cx);
                    true
                });
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Pixels per step: faster further out.
    fn scroll_speed(&self) -> (f32, f32) {
        let Some(drag) = self.drag.as_ref().filter(|drag| drag.scrolls()) else {
            return (0.0, 0.0);
        };
        let view = self.view();
        let (x, y) = self.local(drag.at);
        let beyond = |at: f32, length: f32, edge: f32| {
            let out = if at < edge {
                at - edge
            } else {
                (at - (length - edge)).max(0.0)
            };
            (out * 0.5).clamp(-24.0, 24.0)
        };
        let down = match drag.kind {
            DragKind::Carry(_) | DragKind::Marquee { .. } => beyond(y, view.height, 12.0) * 0.4,
            _ => 0.0,
        };
        (beyond(x, view.width, SCROLL_EDGE), down)
    }

    /// The mouse went up.
    pub(super) fn let_go(&mut self, cx: &mut Context<Self>) {
        self.scrolling = None;
        let Some(drag) = self.drag.take() else {
            return;
        };
        cx.notify();
        let project = self.project.clone();
        if !drag.began {
            let time = self.view().time(self.local(drag.at).0);
            let on_tracks = self.local(drag.at).1 > -RULER_HEIGHT;
            // A click. On one of several selected, it alone stays.
            return project.update(cx, |project, cx| match drag.kind {
                DragKind::Carry(id) | DragKind::SlideClip(id) if drag.plain => project.select_clip(id, cx),
                DragKind::SlideItem(track, id) if drag.plain => project.select_only_item(track, id, cx),
                DragKind::Marquee { add: false } if on_tracks => {
                    project.clear_selection(cx);
                    project.seek(time, cx);
                }
                _ => {}
            });
        }
        match drag.kind {
            DragKind::Carry(id) => {
                if let Some(carried) = drag.carried {
                    project.update(cx, |project, cx| land(project, id, drag.start_value, carried, cx));
                }
            }
            DragKind::TrimClip(..)
            | DragKind::TrimLaneClip(..)
            | DragKind::TrimItem(..)
            | DragKind::SlideClip(_)
            | DragKind::SlideItem(..)
            | DragKind::Fade(..)
            | DragKind::Key(..) => project.update(cx, |project, cx| project.finish_drag(cx)),
            DragKind::Lane(lane) => {
                if let Some((index, _)) = self.lane_place(lane, drag.at, cx) {
                    project.update(cx, |project, cx| project.move_lane(lane, index, cx));
                }
            }
            _ => {
                // The span waited for the drag to end.
                project.update(cx, |_, cx| cx.notify());
            }
        }
    }

    /// Where a track dragged by its head goes: its index among its kind,
    /// and the line there, from the top of the first row. `None` where it is.
    pub(super) fn lane_place(&self, lane: LaneId, at: Point<Pixels>, cx: &gpui::App) -> Option<(usize, f32)> {
        let project = self.project.read(cx);
        let kind = project.video.lanes().iter().find(|other| other.id == lane)?.kind;
        let same: Vec<LaneId> = project
            .video
            .lanes()
            .iter()
            .filter(|other| other.kind == kind)
            .map(|other| other.id)
            .collect();
        let from = same.iter().position(|id| *id == lane)?;
        let y = self.local(at).1 - self.view().top;
        let row = |id: &LaneId| self.rows.find(RowKind::Track(TrackId::Lane(*id)));
        let own = self.rows.find(RowKind::Track(TrackId::Lane(lane)))?.y;
        // Overlays are listed bottom first, sounds top first. It passes a
        // track as soon as the mouse is on it.
        let before = |row: &Row| {
            let above_it = if row.y > own { y > row.y } else { y > row.bottom() };
            above_it != (kind == LaneKind::Video)
        };
        let index = same
            .iter()
            .filter(|id| **id != lane)
            .filter_map(row)
            .filter(before)
            .count();
        if index == from {
            return None;
        }
        let there = row(&same[index])?;
        let above = (kind == LaneKind::Video) == (index > from);
        Some((index, if above { there.y - 2.0 } else { there.bottom() + 2.0 }))
    }

    /// Adds what the drag shows to the picture.
    pub(super) fn show_drag(&self, scene: &mut Scene, project: &Project) {
        let Some(drag) = self.drag.as_ref().filter(|drag| drag.began) else {
            return;
        };
        let view = scene.view;
        scene.snap = drag.snapped.map(|time| view.x(time));
        let (x, y) = self.local(drag.at);
        scene.note = drag.note.clone().map(|note| (x, y, note));
        if matches!(drag.kind, DragKind::Marquee { .. }) {
            let (x, y, width, height) = self.marquee_rect(drag, &view);
            scene.marquee = Some(Rect::new(x, y + view.top, width, height));
        }
        if let (Some(carried), DragKind::Carry(id)) = (&drag.carried, drag.kind) {
            self.show_carried(scene, project, drag, carried, id);
        }
    }

    fn show_carried(&self, scene: &mut Scene, project: &Project, drag: &Drag, carried: &Carried, held: ClipId) {
        let view = scene.view;
        let to_main = carried.target.place == DropPlace::Main;
        let color = clip_color(project, carried, held, &scene.colors);
        let height = if to_main {
            46.0
        } else {
            carried.target.row.map_or(26.0, |row| row.height)
        };
        let y = match (to_main, carried.target.row) {
            // Between clips, they hang from the mouse.
            (true, _) => self.local(drag.at).1 - view.top - height / 2.0,
            (_, Some(row)) => row.y,
            (_, None) => carried.target.line - height / 2.0,
        };
        let row = Row {
            kind: RowKind::Track(TrackId::Main),
            y,
            height,
        };
        for clip in &carried.clips {
            let moved = Shown {
                start: clip.start + carried.moved,
                ..*clip
            };
            let mut ghost = if height > 30.0 {
                scene::clip_block(project, &view, &row, &moved, color, carried.sound)
            } else {
                let rect = Rect::new(
                    view.x(moved.start),
                    view.top + y,
                    (moved.duration * view.scale) as f32,
                    height,
                );
                let name = project
                    .video
                    .asset(clip.media)
                    .map_or("", |asset| &asset.name)
                    .to_string();
                scene::Block::plain(rect, color, name)
            };
            (ghost.selected, ghost.handles, ghost.fade_handles) = (false, false, None);
            scene.ghosts.push(ghost);
        }
        if carried.target.row.is_none() {
            scene.new_track = Some(view.top + carried.target.line);
        }
        if to_main && let Some(row) = self.rows.find(RowKind::Track(TrackId::Main)) {
            let start = drag.start_value + carried.moved;
            let index = main_index(project, held, start);
            let ids: Vec<ClipId> = carried.clips.iter().map(|clip| clip.id).collect();
            scene.insert = Some((insert_x(project, &view, index, &ids), view.top + row.y, row.height));
        }
    }
}

fn clip_color(project: &Project, carried: &Carried, held: ClipId, colors: &SemanticColors) -> gpui::Hsla {
    match carried.target.place {
        DropPlace::Main => colors.track_video,
        _ if carried.sound => colors.track_audio,
        _ if project.video.clip_index(held).is_some() || !carried.sound => colors.track_overlay,
        _ => colors.track_video,
    }
}

/// Where the clip held lands among the main clips that stay, when its start
/// is at `start`.
fn main_index(project: &Project, held: ClipId, start: f64) -> usize {
    match project.video.lane_clip(held) {
        // As the engine places one that comes from a lane.
        Some((_, clip)) => project.video.drop_index(0, start + clip.duration / 2.0),
        None => project.video.selection_drop_index(held, start),
    }
}

/// The x of the cut before the clip at `index`, not counting `leaving`.
pub(super) fn insert_x(project: &Project, view: &View, index: usize, leaving: &[ClipId]) -> f32 {
    let mut staying = clips_on(project, TrackId::Main);
    staying.retain(|clip| !leaving.contains(&clip.id));
    // Right after the one before it, even if what leaves comes next.
    let time = index
        .min(staying.len())
        .checked_sub(1)
        .map_or(0.0, |before| staying[before].end());
    view.x(time)
}

/// Puts carried clips down.
fn land(project: &mut Project, held: ClipId, from: f64, carried: Carried, cx: &mut Context<Project>) {
    let start = from + carried.moved;
    let place = carried.target.place;
    let main_at = project.video.clip_index(held);
    if place == DropPlace::Main {
        let unchanged = main_at.is_some() && {
            let index = main_index(project, held, start);
            let staying = |id: &ClipId| !project.video.is_selected(*id);
            let main: Vec<ClipId> = project.video.placed().map(|placed| placed.clip.id).collect();
            // Its block is already between those two.
            let mut order: Vec<ClipId> = main.iter().copied().filter(|id| staying(id)).collect();
            let moving: Vec<ClipId> = main.iter().copied().filter(|id| !staying(id)).collect();
            order.splice(index..index, moving);
            order == main
        };
        if unchanged {
            return;
        }
        if carried.clips.len() > 1 || project.selection_len() > 1 {
            return project.drop_selection(held, start, cx);
        }
        project.move_clip_to(held, place, start, cx);
        return;
    }
    if carried.moved.abs() < 1e-6
        && matches!(place, DropPlace::Lane(lane) if project.video.track_of(held) == Some(TrackId::Lane(lane)))
    {
        return;
    }
    if carried.clips.len() == 1 {
        project.move_clip_to(held, place, start, cx);
        return;
    }
    // Several of one lane: the first to go opens the track, if it is new.
    project.checkpoint();
    let mut clips = carried.clips;
    if carried.moved > 0.0 {
        // The last one first, so none is in the way of the next.
        clips.reverse();
    }
    let mut target = match place {
        DropPlace::NewLane(index) => LaneTarget::New(index),
        DropPlace::Lane(lane) => LaneTarget::Lane(lane),
        DropPlace::Main => return,
    };
    for clip in clips {
        if project.video.move_to_lane(clip.id, target, clip.start + carried.moved)
            && let Some(TrackId::Lane(lane)) = project.video.track_of(clip.id)
        {
            target = LaneTarget::Lane(lane);
        }
    }
    project.finish_drag(cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drags an edge through `moves` (seconds from where it was grabbed)
    /// and returns the clip's start, media start and length after each.
    fn drag(video: &mut VideoTrack, kind: DragKind, moves: &[f64]) -> Vec<(f64, f64, f64)> {
        let start_value = trimmed(video, kind).unwrap();
        moves
            .iter()
            .map(|moved| {
                let delta = start_value + moved - trimmed(video, kind).unwrap();
                match kind {
                    DragKind::TrimClip(id, edge) => {
                        video.trim(id, edge, delta);
                        let placed = video.placed().find(|placed| placed.clip.id == id).unwrap();
                        (placed.start, placed.clip.source_start, placed.clip.duration)
                    }
                    DragKind::TrimLaneClip(id, edge) => {
                        video.trim_lane_clip(id, edge, delta);
                        let clip = video.lane_clip(id).unwrap().1;
                        (clip.start, clip.source_start, clip.duration)
                    }
                    _ => unreachable!(),
                }
            })
            .collect()
    }

    /// Wherever the mouse went before, an edge ends up where one trim from
    /// the start of the drag would put it, also back from a limit.
    #[test]
    fn a_dragged_edge_follows_the_mouse() {
        let moves = [0.1, 0.4, 1.0, 1.0, 100.0, 0.5, -0.3, -100.0, -100.0, -0.5, 0.0, 0.7];
        let info = |still| media::MediaInfo {
            duration: if still { 5.0 } else { 20.0 },
            video: Some(media::VideoInfo {
                width: 160,
                height: 90,
                frame_rate: 30.0,
            }),
            has_audio: !still,
            still,
        };
        for (still, frozen, speed) in [
            (true, false, 1.0),
            (false, true, 1.0),
            (false, false, 1.0),
            (false, false, 0.5),
            (false, false, 2.0),
            (false, false, 4.0),
        ] {
            let mut video = VideoTrack::default();
            let media = video.add_media("a".into(), info(still));
            video.append(media);
            let main = if frozen {
                video.freeze_at(1.0, 2.0).unwrap()
            } else {
                video.append(media).unwrap()
            };
            let lane = video.add_to_lane(LaneKind::Video, media, 30.0).unwrap();
            // Neighbours on the lane, for the drag to run into.
            let lane_media = video.add_media("b".into(), info(true));
            video.add_to_lane(LaneKind::Video, lane_media, 24.0).unwrap();
            for clip in [main, lane] {
                video.set_speed(clip, speed);
            }
            if !still && !frozen {
                video.trim(main, Edge::Start, 1.0);
            }
            if !still {
                video.trim_lane_clip(lane, Edge::Start, 1.0);
            }
            for edge in [Edge::Start, Edge::End] {
                for kind in [DragKind::TrimClip(main, edge), DragKind::TrimLaneClip(lane, edge)] {
                    let dragged = drag(&mut video.clone(), kind, &moves);
                    for (moved, dragged) in moves.iter().zip(dragged) {
                        let once = drag(&mut video.clone(), kind, &[*moved])[0];
                        let off = (once.0 - dragged.0).abs() + (once.1 - dragged.1).abs() + (once.2 - dragged.2).abs();
                        assert!(
                            off < 1e-6,
                            "{kind:?} still {still} frozen {frozen} {speed}x by {moved}: {dragged:?}, not {once:?}"
                        );
                    }
                    // Within its limits it moves by just what the mouse did.
                    let mut moved = video.clone();
                    let before = trimmed(&moved, kind).unwrap();
                    drag(&mut moved, kind, &[0.05, -0.1, 0.1]);
                    let change = trimmed(&moved, kind).unwrap() - before;
                    let at_media_end =
                        edge == Edge::End && !still && !(frozen && matches!(kind, DragKind::TrimClip(..)));
                    let expected = if at_media_end { 0.0 } else { 0.1 };
                    assert!((change - expected).abs() < 1e-6, "{kind:?} {speed}x moved {change}");
                }
            }
        }
    }
}
