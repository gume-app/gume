//! Where things are: time across, rows down, and what is under the mouse.

use gpui::{Pixels, Point, px};

use crate::captions::{Caption, CaptionId, CaptionTrack, Edge};
use crate::project::{DropPlace, Project, TextTrack};
use crate::video_track::{ClipId, Heard, LaneId, LaneKind, MediaId, TrackId};

pub(super) const RULER_HEIGHT: f32 = 26.;
const MAIN_HEIGHT: f32 = 72.;
const OVERLAY_HEIGHT: f32 = 50.;
const AUDIO_HEIGHT: f32 = 46.;
/// One line of texts or captions; overlapping ones take more lines.
pub(super) const TEXT_LINE: f32 = 24.;
const ROW_GAP: f32 = 4.;
/// Room above the first row and below the last, to drop a new track in.
const MARGIN: f32 = 14.;
/// How close to the edge of a row a new track opens beside it.
const BETWEEN: f32 = 7.;
/// Trim handles, inside a clip's ends.
pub(super) const HANDLE: f32 = 9.;
/// The name on top of a clip with pictures.
pub(super) const NAME_HEIGHT: f32 = 16.;
/// Room before the start, for the playhead to be seen whole.
pub(super) const INSET: f32 = 10.;
pub(super) const SCROLL_BAR: f32 = 9.;

use crate::project::MAX_TIMELINE_ZOOM as MOST_ZOOM;
/// Pixels per second zoomed all the way in: single frames can be told
/// apart.
const CLOSEST: f64 = 480.;

/// The seconds the whole view shows zoomed out: a little more than the
/// timeline. `now` stays while it still suits, so trimming the last clip
/// doesn't rescale everything each time.
pub(super) fn fitted_span(now: f64, duration: f64) -> f64 {
    let wanted = (duration * 1.1).max(10.0);
    if duration > now * 0.98 || wanted < now * 0.6 {
        wanted
    } else {
        now
    }
}

/// Zoom 1 fits `span` seconds in `width`; each step from there to the last
/// brings the same feeling of closeness, however long the timeline is.
pub(super) fn scale_for(zoom: f32, span: f64, width: f32) -> f64 {
    let fit = f64::from((width - INSET).max(1.0)) / span;
    fit * (closest(fit) / fit).powf(f64::from(along(zoom)))
}

pub(super) fn zoom_for(scale: f64, span: f64, width: f32) -> f32 {
    let fit = f64::from((width - INSET).max(1.0)) / span;
    zoom_at(((scale / fit).ln() / (closest(fit) / fit).ln()) as f32)
}

fn closest(fit: f64) -> f64 {
    CLOSEST.max(fit * 4.0)
}

/// The zoom setting as a slider's 0 to 1, and back.
pub(super) fn along(zoom: f32) -> f32 {
    (zoom.ln() / MOST_ZOOM.ln()).clamp(0.0, 1.0)
}

pub(super) fn zoom_at(along: f32) -> f32 {
    MOST_ZOOM.powf(along.clamp(0.0, 1.0))
}

/// The stretch of the timeline on screen. Its points are in pixels from the
/// left of the tracks and from under the ruler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    /// Seconds at the left edge, or `INSET` from it.
    pub left: f64,
    /// Pixels per second.
    pub scale: f64,
    /// Where the first row is, down from under the ruler.
    pub top: f32,
    pub width: f32,
    /// Without the ruler.
    pub height: f32,
}

impl View {
    pub(super) fn x(&self, time: f64) -> f32 {
        ((time - self.left) * self.scale) as f32 + INSET
    }

    pub(super) fn time(&self, x: f32) -> f64 {
        (self.left + self.seconds(x - INSET)).max(0.0)
    }

    pub(super) fn seconds(&self, pixels: f32) -> f64 {
        f64::from(pixels) / self.scale
    }

    pub(super) fn right(&self) -> f64 {
        self.left + self.seconds(self.width - INSET)
    }

    pub(super) fn shows(&self, from: f64, to: f64) -> bool {
        // A clip shorter than a pixel is still drawn.
        to >= self.left - self.seconds(INSET + 2.0) && from <= self.right()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowKind {
    Captions,
    Texts,
    Track(TrackId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Row {
    pub kind: RowKind,
    /// From the top of the first row.
    pub y: f32,
    pub height: f32,
}

impl Row {
    pub(super) fn bottom(&self) -> f32 {
        self.y + self.height
    }
}

/// Every row, top to bottom: what covers comes over what it covers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Rows {
    pub list: Vec<Row>,
    pub height: f32,
    caption_lines: Vec<usize>,
    text_lines: Vec<usize>,
}

impl Rows {
    pub(super) fn new(project: &Project, moving: bool) -> Self {
        let mut rows = Self {
            caption_lines: lines(&project.captions, moving),
            text_lines: lines(&project.texts, moving),
            ..Self::default()
        };
        for (kind, taken) in [
            (RowKind::Captions, &rows.caption_lines),
            (RowKind::Texts, &rows.text_lines),
        ] {
            if let Some(last) = taken.iter().max() {
                let height = TEXT_LINE * (last + 1) as f32 + 2.0 * *last as f32;
                rows.list.push(Row { kind, y: 0.0, height });
            }
        }
        for track in project.video.tracks() {
            let height = match track {
                TrackId::Main => MAIN_HEIGHT,
                TrackId::Lane(id) => match lane_kind(project, id) {
                    LaneKind::Video => OVERLAY_HEIGHT,
                    LaneKind::Audio => AUDIO_HEIGHT,
                },
            };
            rows.list.push(Row {
                kind: RowKind::Track(track),
                y: 0.0,
                height,
            });
        }
        let mut y = 0.0;
        for row in &mut rows.list {
            row.y = y;
            y += row.height + ROW_GAP;
        }
        rows.height = (y - ROW_GAP).max(0.0);
        rows
    }

    /// The top of the first row, for a scroll position: in the middle when
    /// there is room for all.
    pub(super) fn top(&self, scrolled: f32, height: f32) -> f32 {
        ((height - self.height) / 2.0).max(MARGIN) - scrolled
    }

    pub(super) fn most_scroll(&self, height: f32) -> f32 {
        (self.height + 2.0 * MARGIN - height).max(0.0)
    }

    /// Which line of its row each item is on, in the track's order.
    pub(super) fn lines(&self, track: TextTrack) -> &[usize] {
        match track {
            TextTrack::Captions => &self.caption_lines,
            TextTrack::Texts => &self.text_lines,
        }
    }

    pub(super) fn find(&self, kind: RowKind) -> Option<Row> {
        self.list.iter().copied().find(|row| row.kind == kind)
    }

    pub(super) fn at(&self, y: f32) -> Option<Row> {
        self.list.iter().copied().find(|row| y >= row.y && y < row.bottom())
    }
}

fn lane_kind(project: &Project, id: LaneId) -> LaneKind {
    project
        .video
        .lanes()
        .iter()
        .find(|lane| lane.id == id)
        .map_or(LaneKind::Video, |lane| lane.kind)
}

/// Texts may overlap in time: each goes on the first line with room. Those
/// being dragged come last, so the others stay where they are.
fn lines(track: &CaptionTrack, moving: bool) -> Vec<usize> {
    let items = track.captions();
    let mut taken: Vec<Vec<(f64, f64)>> = Vec::new();
    // Where the last of each line ends: enough to know for those in order.
    let mut ends: Vec<f64> = Vec::new();
    let mut placed = vec![0; items.len()];
    let mut place = |index: usize, item: &Caption, dragged: bool| {
        let clear = |line: &usize| {
            let apart = |(start, end): &(f64, f64)| *end <= item.start + 1e-6 || *start >= item.end - 1e-6;
            if dragged {
                taken[*line].iter().all(apart)
            } else {
                ends[*line] <= item.start + 1e-6
            }
        };
        let line = (0..ends.len()).find(clear).unwrap_or_else(|| {
            taken.push(Vec::new());
            ends.push(0.0);
            ends.len() - 1
        });
        taken[line].push((item.start, item.end));
        ends[line] = ends[line].max(item.end);
        placed[index] = line;
    };
    let dragged = |item: &Caption| moving && track.is_selected(item.id);
    for wanted in [false, true] {
        for (index, item) in items.iter().enumerate().filter(|(_, item)| dragged(item) == wanted) {
            place(index, item, wanted);
        }
    }
    placed
}

/// A clip of any track, as the timeline shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shown {
    pub id: ClipId,
    pub media: MediaId,
    pub start: f64,
    pub duration: f64,
    pub source_start: f64,
    pub speed: f64,
    pub reversed: bool,
    /// Its speed is only the picture's: `VideoTrack::heard` has the sound's.
    pub picture_only: bool,
    pub frozen: bool,
    pub volume: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    pub effects: bool,
    pub animated: bool,
}

impl Shown {
    pub(super) fn end(&self) -> f64 {
        self.start + self.duration
    }

    /// The media time shown `into` seconds after it starts.
    pub(super) fn source_time(&self, into: f64) -> f64 {
        match (self.frozen, self.reversed) {
            (true, _) => self.source_start,
            (_, true) => self.source_start + (self.duration - into) * self.speed,
            _ => self.source_start + into * self.speed,
        }
    }
}

/// The clips of a track, in order.
pub(super) fn clips_on(project: &Project, track: TrackId) -> Vec<Shown> {
    macro_rules! shown {
        ($clip:expr, $start:expr) => {
            Shown {
                id: $clip.id,
                media: $clip.media,
                start: $start,
                duration: $clip.duration,
                source_start: $clip.source_start,
                speed: $clip.speed,
                reversed: $clip.reversed,
                picture_only: $clip.own_sound.is_some(),
                frozen: $clip.frozen,
                volume: $clip.volume,
                fade_in: $clip.fade_in,
                fade_out: $clip.fade_out,
                effects: !$clip.effects.is_empty() || $clip.look.filter.is_some(),
                animated: $clip.animations != Default::default(),
            }
        };
    }
    match track {
        TrackId::Main => project
            .video
            .placed()
            .map(|placed| shown!(placed.clip, placed.start))
            .collect(),
        TrackId::Lane(id) => {
            let lane = project.video.lanes().iter().find(|lane| lane.id == id);
            lane.map_or(Vec::new(), |lane| {
                lane.clips.iter().map(|clip| shown!(clip, clip.start)).collect()
            })
        }
    }
}

/// Whether a clip has sound, even if none of it is left where it was cut.
pub(super) fn is_heard(project: &Project, clip: &Shown) -> bool {
    !clip.frozen
        && project
            .video
            .asset(clip.media)
            .is_some_and(|asset| asset.info.has_audio)
}

/// What is under the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Ruler,
    /// One end of the stretch marked for export.
    Mark(Edge),
    Clip(ClipId),
    ClipEdge(ClipId, Edge),
    Fade(ClipId, Edge),
    /// A keyframe, in seconds into its clip.
    Key(ClipId, f64),
    Item(TextTrack, CaptionId),
    ItemEdge(TextTrack, CaptionId, Edge),
    Row(RowKind),
    Empty,
    Across,
    Down,
}

impl Hit {
    pub(super) fn clip(self) -> Option<ClipId> {
        match self {
            Self::Clip(id) | Self::ClipEdge(id, _) | Self::Fade(id, _) | Self::Key(id, _) => Some(id),
            _ => None,
        }
    }
}

/// The end of `from..to` (pixels) that `x` holds: a narrow one keeps its
/// middle free to be moved by.
fn edge_at(x: f32, from: f32, to: f32) -> Option<Edge> {
    let reach = HANDLE.min((to - from) / 4.0);
    if x < from + reach {
        Some(Edge::Start)
    } else if x > to - reach {
        Some(Edge::End)
    } else {
        None
    }
}

/// Where the fades end, as handles: x from the clip's start. `None` where
/// too little is heard to hold them.
pub(super) fn fade_handles(clip: &Shown, heard: &Heard, view: &View) -> Option<[f32; 2]> {
    let at = |time: f64| (time * view.scale) as f32;
    let (from, to) = (at(heard.offset), at(heard.end()));
    // Not under the trim handles.
    let (first, last) = (HANDLE + 6.0, at(clip.duration) - HANDLE - 6.0);
    (to - from > 60.0).then(|| {
        [
            at(heard.offset + heard.fade(clip.fade_in)).min(to).max(first),
            at(heard.end() - heard.fade(clip.fade_out)).max(from).min(last),
        ]
    })
}

pub(super) const FADE_Y: f32 = NAME_HEIGHT + 6.;

/// `x` and `y` from under the ruler; above it is the ruler.
pub(super) fn hit(project: &Project, view: &View, rows: &Rows, x: f32, y: f32) -> Hit {
    if y < 0.0 {
        if let Some((from, to)) = project.marked_range() {
            for (edge, time, mark) in [(Edge::Start, from, project.mark_in), (Edge::End, to, project.mark_out)] {
                if mark.is_some() && y > -13.0 && (view.x(time) - x).abs() < 5.0 {
                    return Hit::Mark(edge);
                }
            }
        }
        return Hit::Ruler;
    }
    if y > view.height - SCROLL_BAR && across_bar(project, view).is_some() {
        return Hit::Across;
    }
    if x > view.width - SCROLL_BAR && down_bar(view, rows).is_some() {
        return Hit::Down;
    }
    let y = y - view.top;
    let Some(row) = rows.at(y) else {
        return Hit::Empty;
    };
    let time = view.time(x);
    match row.kind {
        RowKind::Track(track) => {
            // The one that starts last wins on the pixel two clips share.
            let slack = view.seconds(1.0);
            let clips = clips_on(project, track);
            let under = clips
                .iter()
                .rev()
                .find(|clip| clip.start <= time + slack * 0.5 && time < clip.end() + slack);
            let Some(clip) = under else {
                return Hit::Row(row.kind);
            };
            let from = view.x(clip.start);
            if project.video.is_selected(clip.id) {
                let keys = project.video.keyframe_times(clip.id, None);
                let near = |at: &f64| (view.x(clip.start + at) - x).abs() < 6.0;
                if (y - key_y(&row)).abs() < 7.0
                    && let Some(at) = keys.into_iter().find(near)
                {
                    return Hit::Key(clip.id, at);
                }
                if (y - row.y - FADE_Y).abs() < 7.0
                    && let Some(handles) = project
                        .video
                        .heard(clip.id)
                        .and_then(|heard| fade_handles(clip, &heard, view))
                {
                    for (edge, at) in [Edge::Start, Edge::End].into_iter().zip(handles) {
                        if (from + at - x).abs() < 7.0 {
                            return Hit::Fade(clip.id, edge);
                        }
                    }
                }
            }
            match edge_at(x, from, view.x(clip.end())) {
                Some(edge) => Hit::ClipEdge(clip.id, edge),
                None => Hit::Clip(clip.id),
            }
        }
        RowKind::Captions | RowKind::Texts => {
            let track = if row.kind == RowKind::Captions {
                TextTrack::Captions
            } else {
                TextTrack::Texts
            };
            let line = ((y - row.y) / (TEXT_LINE + 2.0)) as usize;
            let items = project.track(track).captions().iter().zip(rows.lines(track));
            let under = items
                .filter(|(item, on)| **on == line && item.start <= time && time < item.end)
                .last();
            let Some((item, _)) = under else {
                return Hit::Row(row.kind);
            };
            match edge_at(x, view.x(item.start), view.x(item.end)) {
                Some(edge) => Hit::ItemEdge(track, item.id, edge),
                None => Hit::Item(track, item.id),
            }
        }
    }
}

/// The height of a row's keyframes.
pub(super) fn key_y(row: &Row) -> f32 {
    row.y + row.height - 11.0
}

/// How far one can scroll: a little past the end, once zoomed in.
pub(super) fn most_left(project: &Project, view: &View) -> f64 {
    let shown = view.right() - view.left;
    let end = project.duration();
    if end * 1.1 <= shown {
        0.0
    } else {
        end + shown * 0.3 - shown
    }
}

/// The scroll bar along the bottom, left to right, when there is more than
/// fits.
pub(super) fn across_bar(project: &Project, view: &View) -> Option<(f32, f32)> {
    let most = most_left(project, view);
    let shown = view.right() - view.left;
    (most > 1e-3).then(|| bar(view.left / (most + shown), shown / (most + shown), view.width))
}

pub(super) fn down_bar(view: &View, rows: &Rows) -> Option<(f32, f32)> {
    let most = rows.most_scroll(view.height);
    let all = f64::from(most + view.height);
    (most > 1.0).then(|| {
        bar(
            f64::from(MARGIN - view.top) / all,
            f64::from(view.height) / all,
            view.height,
        )
    })
}

fn bar(from: f64, part: f64, length: f32) -> (f32, f32) {
    let size = (part as f32 * length).max(28.0);
    let from = (from as f32 * length).clamp(0.0, (length - size).max(0.0));
    (from, from + size)
}

/// Where something dragged to `y` (from the first row's top) goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Target {
    pub place: DropPlace,
    /// The row it lands on, or for a new track the line it opens at.
    pub row: Option<Row>,
    pub line: f32,
}

/// `sound` for what has no picture.
pub(super) fn target_at(project: &Project, rows: &Rows, y: f32, sound: bool) -> Target {
    let lanes = project.video.lanes();
    let kind = if sound { LaneKind::Audio } else { LaneKind::Video };
    let index = |id: LaneId| lanes.iter().position(|lane| lane.id == id).unwrap_or(0);
    let mut own: Vec<(Row, LaneId)> = Vec::new();
    let mut main = None;
    for row in &rows.list {
        match row.kind {
            RowKind::Track(TrackId::Lane(id)) if lane_kind(project, id) == kind => own.push((*row, id)),
            RowKind::Track(TrackId::Main) => main = Some(*row),
            _ => {}
        }
    }
    let Some(main) = main else {
        return Target {
            place: DropPlace::Main,
            row: None,
            line: 0.0,
        };
    };
    // A new track above (on screen) lane `at`, or below it.
    let beside = |at: usize, above: bool, line: f32| {
        // Overlays are drawn last to first, sounds first to last.
        let place = if above == sound { at } else { at + 1 };
        Target {
            place: DropPlace::NewLane(place),
            row: None,
            line,
        }
    };
    if !sound && y >= main.y + if own.is_empty() { 0.0 } else { BETWEEN } {
        return Target {
            place: DropPlace::Main,
            row: Some(main),
            line: main.y,
        };
    }
    let gap = ROW_GAP / 2.0;
    for (row, id) in &own {
        if y < row.y + BETWEEN {
            return beside(index(*id), true, row.y - gap);
        }
        if y < row.bottom() - BETWEEN {
            return Target {
                place: DropPlace::Lane(*id),
                row: Some(*row),
                line: row.y,
            };
        }
        if y < row.bottom() + gap {
            return beside(index(*id), false, row.bottom() + gap);
        }
    }
    match own.last() {
        Some((row, id)) => beside(index(*id), false, row.bottom() + gap),
        None if sound => Target {
            place: DropPlace::NewLane(lanes.len()),
            row: None,
            line: main.bottom() + gap,
        },
        None => Target {
            place: DropPlace::NewLane(lanes.len()),
            row: None,
            line: main.y - gap,
        },
    }
}

/// A new track right beside lane `id`, where the engine opens one when a
/// clip is in the way.
pub(super) fn beside_lane(project: &Project, row: Row, id: LaneId) -> Target {
    let index = project.video.lanes().iter().position(|lane| lane.id == id).unwrap_or(0);
    let below = lane_kind(project, id) == LaneKind::Audio;
    let line = if below {
        row.bottom() + ROW_GAP / 2.0
    } else {
        row.y - ROW_GAP / 2.0
    };
    Target {
        place: DropPlace::NewLane(index + 1),
        row: None,
        line,
    }
}

/// Whether `from..to` on a lane is free, leaving out `but`.
pub(super) fn is_free(project: &Project, lane: LaneId, from: f64, to: f64, but: &[ClipId]) -> bool {
    clips_on(project, TrackId::Lane(lane))
        .iter()
        .all(|clip| but.contains(&clip.id) || clip.end() <= from + 1e-9 || clip.start >= to - 1e-9)
}

/// The nearest of `points` (sorted) to any of `edges`, within `reach`: the
/// point, and how far it is from that edge.
pub(super) fn snap(points: &[f64], edges: &[f64], reach: f64) -> Option<(f64, f64)> {
    let mut nearest: Option<(f64, f64)> = None;
    for edge in edges {
        let after = points.partition_point(|point| point < edge);
        for point in points[after.saturating_sub(1)..].iter().take(2) {
            let shift = point - edge;
            if shift.abs() <= reach && nearest.is_none_or(|(_, best)| shift.abs() < best.abs()) {
                nearest = Some((*point, shift));
            }
        }
    }
    nearest
}

/// Seconds between the ruler's numbers, and between its small lines, in
/// frames below a second: (big, small).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ticks {
    Frames(u32, u32),
    Seconds(u32, u32),
}

pub(super) fn ticks(scale: f64, frame_rate: f64) -> Ticks {
    // Numbers at least this far apart.
    const APART: f64 = 72.0;
    let second = frame_rate.round().max(1.0) as u32;
    for (big, small) in [(5, 1), (10, 2)] {
        // They must add up to a whole second.
        if second % big == 0 && big < second && f64::from(big) / frame_rate * scale >= APART {
            return Ticks::Frames(big, small);
        }
    }
    let steps = [
        (1, 1),
        (2, 1),
        (5, 1),
        (10, 2),
        (15, 5),
        (30, 5),
        (60, 10),
        (120, 30),
        (300, 60),
        (600, 120),
        (1800, 300),
    ];
    let found = steps.into_iter().find(|(big, _)| f64::from(*big) * scale >= APART);
    let (big, small) = found.unwrap_or((3600, 600));
    Ticks::Seconds(big, small)
}

/// "1:05", "12:00", "1:00:00".
pub(super) fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

pub(super) fn position(point: Point<Pixels>, origin: Point<Pixels>) -> (f32, f32) {
    (
        (point.x - origin.x) / px(1.0),
        (point.y - origin.y) / px(1.0) - RULER_HEIGHT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::{CaptionStyle, SelectMode};

    fn info(picture: bool) -> media::MediaInfo {
        media::MediaInfo {
            duration: 10.0,
            video: picture.then_some(media::VideoInfo {
                width: 160,
                height: 90,
                frame_rate: 30.0,
            }),
            has_audio: true,
            still: false,
        }
    }

    /// Two main clips (0..10, 10..20), an overlay at 5, a sound at 2.
    fn project() -> (Project, [ClipId; 4]) {
        let mut project = Project::new();
        let video = project.video.add_media("a.mp4".into(), info(true));
        let song = project.video.add_media("b.mp3".into(), info(false));
        let first = project.video.append(video).unwrap();
        let second = project.video.append(video).unwrap();
        let over = project.video.add_to_lane(LaneKind::Video, video, 5.0).unwrap();
        let sound = project.video.add_to_lane(LaneKind::Audio, song, 2.0).unwrap();
        project.video.select(None);
        (project, [first, second, over, sound])
    }

    fn view(rows: &Rows) -> View {
        View {
            left: 0.0,
            scale: 40.0,
            top: rows.top(0.0, 300.0),
            width: 1000.0,
            height: 300.0,
        }
    }

    #[test]
    fn zoom_goes_from_all_of_it_to_single_frames() {
        for span in [10.0, 66.0, 7200.0] {
            assert!((scale_for(1.0, span, 1000.0 + INSET) - 1000.0 / span).abs() < 1e-9);
            assert!(scale_for(40.0, span, 1000.0) >= CLOSEST - 1e-6);
            let scale = scale_for(7.0, span, 1000.0);
            assert!((zoom_for(scale, span, 1000.0) - 7.0).abs() < 1e-3);
        }
        assert!((along(zoom_at(0.3)) - 0.3).abs() < 1e-5);
    }

    #[test]
    fn the_fitted_span_waits_for_a_real_change() {
        assert_eq!(fitted_span(10.0, 0.0), 10.0);
        assert_eq!(fitted_span(22.0, 19.0), 22.0);
        assert_eq!(fitted_span(22.0, 40.0), 44.0);
        assert_eq!(fitted_span(110.0, 20.0), 22.0);
    }

    #[test]
    fn the_mouse_finds_clips_and_their_ends() {
        let (mut project, [first, second, over, sound]) = project();
        let rows = Rows::new(&project, false);
        let view = view(&rows);
        let at = |project: &Project, kind: RowKind, x: f32| {
            let row = rows.find(kind).unwrap();
            hit(project, &view, &rows, x + INSET, view.top + row.y + 3.0)
        };
        let main = RowKind::Track(TrackId::Main);
        assert_eq!(at(&project, main, 200.0), Hit::Clip(first));
        assert_eq!(at(&project, main, 396.0), Hit::ClipEdge(first, Edge::End));
        assert_eq!(at(&project, main, 404.0), Hit::ClipEdge(second, Edge::Start));
        assert_eq!(at(&project, main, 900.0), Hit::Row(main));
        let track = |id| RowKind::Track(project.video.track_of(id).unwrap());
        let (over_row, sound_row) = (track(over), track(sound));
        assert_eq!(at(&project, over_row, 300.0), Hit::Clip(over));
        assert_eq!(at(&project, sound_row, 300.0), Hit::Clip(sound));
        assert_eq!(at(&project, sound_row, 40.0), Hit::Row(sound_row));
        assert_eq!(hit(&project, &view, &rows, 40.0, -5.0), Hit::Ruler);
        // Fades only once selected.
        project.video.select(Some(sound));
        let row = rows.find(sound_row).unwrap();
        let handle = view.x(2.0) + HANDLE + 6.0;
        assert_eq!(
            hit(&project, &view, &rows, handle, view.top + row.y + FADE_Y),
            Hit::Fade(sound, Edge::Start)
        );
    }

    #[test]
    fn fades_are_held_where_the_sound_is() {
        let (mut project, [first, ..]) = project();
        let handles = |project: &Project| {
            let rows = Rows::new(project, false);
            let track = project.video.track_of(first).unwrap();
            let clip = clips_on(project, track).into_iter().find(|clip| clip.id == first).unwrap();
            fade_handles(&clip, &project.video.heard(first)?, &view(&rows))
        };
        project.video.set_fades(first, 0.5, 0.5);
        let plain = handles(&project).unwrap();
        // Half as fast: the clip is twice as long, its sound isn't.
        project.video.set_picture_speed_only(first, true);
        project.video.set_speed(first, 0.5);
        assert_eq!(handles(&project), Some(plain));
        // The end of it is silent.
        let span = project.video.clip_span(first).unwrap();
        project.video.trim(first, Edge::Start, (span.1 - span.0) * 0.75);
        assert_eq!(handles(&project), None);
    }

    #[test]
    fn overlapping_texts_get_lines_of_their_own() {
        let mut project = Project::new();
        let mut add = |start, long| {
            project
                .texts
                .add_text(start, long, "Hi".into(), CaptionStyle::default(), (0.5, 0.5))
        };
        let (first, _, _) = (add(0.0, 4.0), add(2.0, 4.0), add(5.0, 2.0));
        assert_eq!(Rows::new(&project, false).lines(TextTrack::Texts), [0, 1, 0]);
        // Dragging the first over the others moves only that one.
        project.texts.select(first, SelectMode::Replace);
        project.texts.move_selected(2.5);
        let rows = Rows::new(&project, true);
        let line = |id| {
            project
                .texts
                .captions()
                .iter()
                .position(|item| item.id == id)
                .map(|at| rows.text_lines[at])
        };
        assert_eq!(line(first), Some(2));
        assert_eq!(rows.find(RowKind::Texts).unwrap().height, 3.0 * TEXT_LINE + 4.0);
    }

    #[test]
    fn dragging_finds_tracks_and_opens_new_ones() {
        let (project, [_, _, over, sound]) = project();
        let rows = Rows::new(&project, false);
        let lane = |id| match project.video.track_of(id) {
            Some(TrackId::Lane(id)) => id,
            _ => panic!(),
        };
        let row = |id| rows.find(RowKind::Track(TrackId::Lane(lane(id)))).unwrap();
        let main = rows.find(RowKind::Track(TrackId::Main)).unwrap();
        let place = |y, sound| target_at(&project, &rows, y, sound).place;
        assert_eq!(place(row(over).y + 25.0, false), DropPlace::Lane(lane(over)));
        assert_eq!(place(row(over).y - 20.0, false), DropPlace::NewLane(1));
        assert_eq!(place(main.y + 1.0, false), DropPlace::NewLane(0));
        assert_eq!(place(main.y + 30.0, false), DropPlace::Main);
        // Pictures don't go among the sounds.
        assert_eq!(place(row(sound).y + 20.0, false), DropPlace::Main);
        assert_eq!(place(row(sound).y + 20.0, true), DropPlace::Lane(lane(sound)));
        assert_eq!(place(row(sound).y - 30.0, true), DropPlace::NewLane(1));
        assert_eq!(place(row(sound).bottom() + 30.0, true), DropPlace::NewLane(2));
        assert_eq!(
            beside_lane(&project, row(over), lane(over)).place,
            DropPlace::NewLane(1)
        );
        assert!(!is_free(&project, lane(sound), 11.0, 13.0, &[]));
        assert!(
            is_free(&project, lane(sound), 11.0, 13.0, &[sound]) && is_free(&project, lane(sound), 12.0, 13.0, &[])
        );
    }

    #[test]
    fn edges_snap_to_the_nearest_point() {
        let points = [0.0, 5.0, 5.3, 9.0];
        assert_eq!(snap(&points, &[5.1], 0.2).unwrap().0, 5.0);
        assert_eq!(snap(&points, &[5.2, 8.95], 0.2).unwrap().0, 9.0);
        assert_eq!(snap(&points, &[7.0, 20.0], 0.2), None);
        assert_eq!(snap(&[], &[7.0], 0.2), None);
    }

    #[test]
    fn the_ruler_shows_what_can_be_read() {
        assert_eq!(ticks(480.0, 30.0), Ticks::Frames(5, 1));
        assert_eq!(ticks(300.0, 30.0), Ticks::Frames(10, 2));
        assert_eq!(ticks(100.0, 29.97), Ticks::Seconds(1, 1));
        // 24 frames don't divide by ten.
        assert_eq!(ticks(300.0, 24.0), Ticks::Seconds(1, 1));
        assert_eq!(ticks(1.0, 30.0), Ticks::Seconds(120, 30));
        assert_eq!((clock(65), clock(3725)), ("01:05".into(), "1:02:05".into()));
    }
}
