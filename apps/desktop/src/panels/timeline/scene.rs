//! What the timeline shows right now, ready to be painted: only what is on
//! screen, however many clips there are.

use std::sync::Arc;

use gpui::{Hsla, RenderImage, SharedString, Window};

use super::view::{
    HANDLE, NAME_HEIGHT, Row, RowKind, Rows, Shown, TEXT_LINE, View, clips_on, fade_handles, is_heard, key_y,
};
use crate::assets::Icon;
use crate::project::{PEAKS_PER_SECOND, Project, TextTrack};
use crate::theme::{ActiveTheme, SemanticColors};
use crate::video_track::{ClipId, Heard, LaneKind, TrackId};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub(super) fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }
}

/// A sound outline.
pub(super) struct Wave {
    pub rect: Rect,
    pub peaks: Arc<Vec<f32>>,
    pub clip: Shown,
    /// Which part of the file is heard, and when.
    pub heard: Heard,
    /// Grows from the bottom, under pictures; else both ways from the
    /// middle.
    pub half: bool,
}

impl Wave {
    /// How loud the clip is from `a` to `b` (pixels from its start), 0..1,
    /// its volume and fades included.
    pub(super) fn level(&self, a: f32, b: f32, scale: f64) -> f32 {
        let (clip, heard) = (&self.clip, &self.heard);
        let a = (f64::from(a) / scale).max(heard.offset);
        let b = (f64::from(b) / scale).min(heard.end());
        let Some(from) = heard.media_time(a) else {
            return 0.0;
        };
        // The very end may be a rounding error past it.
        let to = heard.media_time(b).unwrap_or(from);
        let rate = f64::from(PEAKS_PER_SECOND);
        let (from, to) = (from * rate, to * rate);
        let (from, to) = (from.min(to).max(0.0), from.max(to).max(0.0));
        let peak = |at: usize| self.peaks.get(at).copied().unwrap_or(0.0);
        let loud = if to - from < 1.0 {
            // Closer than the outline goes: from one peak to the next.
            let (at, part) = (from.floor(), from.fract() as f32);
            peak(at as usize) * (1.0 - part) + peak(at as usize + 1) * part
        } else {
            let last = (to.ceil() as usize).min(self.peaks.len());
            self.peaks
                .get(from as usize..last)
                .map_or(0.0, |peaks| peaks.iter().copied().fold(0.0, f32::max))
        };
        let fade = |into: f64, long: f64| {
            if long > 0.0 {
                (into / long).clamp(0.0, 1.0) as f32
            } else {
                1.0
            }
        };
        let ends = fade(a - heard.offset, heard.fade(clip.fade_in)) * fade(heard.end() - a, heard.fade(clip.fade_out));
        (loud * clip.volume * ends).min(1.0)
    }
}

/// A clip, text or caption.
pub(super) struct Block {
    pub rect: Rect,
    pub color: Hsla,
    pub label: SharedString,
    pub badges: Vec<(Icon, SharedString)>,
    /// Side by side: x, width and what to draw.
    pub pictures: Vec<(f32, f32, Arc<RenderImage>)>,
    pub pictures_y: (f32, f32),
    pub wave: Option<Wave>,
    pub selected: bool,
    /// Trim handles at its ends.
    pub handles: bool,
    /// Where the sound starts and ends, in pixels from its start, and how
    /// long it fades there.
    pub fades: [(f32, f32); 2],
    pub fade_handles: Option<[f32; 2]>,
    /// Pixels from its start; whether it is the one picked.
    pub keys: Vec<(f32, bool)>,
    pub key_y: f32,
    pub beats: Vec<f32>,
    /// What is hidden, silent or on its way elsewhere looks faded.
    pub faded: bool,
    pub locked: bool,
    /// Its file wasn't found.
    pub missing: bool,
}

impl Block {
    pub(super) fn plain(rect: Rect, color: Hsla, label: impl Into<SharedString>) -> Self {
        Self {
            rect,
            color,
            label: label.into(),
            badges: Vec::new(),
            pictures: Vec::new(),
            pictures_y: (0.0, 0.0),
            wave: None,
            selected: false,
            handles: false,
            fades: [(0.0, 0.0); 2],
            fade_handles: None,
            keys: Vec::new(),
            key_y: 0.0,
            beats: Vec::new(),
            faded: false,
            locked: false,
            missing: false,
        }
    }
}

/// The pauses in sight, from x to x, and whether each stays. Those that
/// touch at this size are one: there may be thousands.
pub(super) fn pause_bands(project: &Project, view: &View) -> Vec<(f32, f32, bool)> {
    let mut bands: Vec<(f32, f32, bool)> = Vec::new();
    for pause in project.pauses_shown().iter().filter(|pause| view.shows(pause.from, pause.to)) {
        let from = view.x(pause.from).max(-12.0);
        let to = view.x(pause.to).min(view.width + 12.0).max(from + 1.5);
        match bands.last_mut() {
            Some((_, end, kept)) if *kept == pause.kept && from - *end < 1.0 => *end = to.max(*end),
            _ => bands.push((from, to, pause.kept)),
        }
    }
    bands
}

/// "1.5" for the badge of a clip not at normal speed.
fn speed_label(speed: f64) -> Option<String> {
    ((speed - 1.0).abs() > 1e-6).then(|| {
        let text = format!("{speed:.2}");
        format!("{}x", text.trim_end_matches('0').trim_end_matches('.'))
    })
}

pub(super) fn track_color(project: &Project, track: TrackId, colors: &SemanticColors) -> Hsla {
    match track {
        TrackId::Main => colors.track_video,
        TrackId::Lane(id) => match project
            .video
            .lanes()
            .iter()
            .find(|lane| lane.id == id)
            .map(|lane| lane.kind)
        {
            Some(LaneKind::Audio) => colors.track_audio,
            _ => colors.track_overlay,
        },
    }
}

/// (hidden, muted, locked)
pub(super) fn track_state(project: &Project, track: TrackId) -> (bool, bool, bool) {
    match track {
        TrackId::Main => {
            let main = project.video.main_track();
            (main.hidden, main.muted, main.locked)
        }
        TrackId::Lane(id) => project
            .video
            .lanes()
            .iter()
            .find(|lane| lane.id == id)
            .map_or((false, false, false), |lane| (lane.hidden, lane.muted, lane.locked)),
    }
}

/// While the start of a main-track clip is trimmed: the clip, and how far
/// it and those after it are drawn from their place, so the edge follows
/// the mouse instead of the rest of the track.
pub(super) type Shift = Option<(ClipId, f64)>;

pub(super) fn track_blocks(
    project: &Project,
    view: &View,
    row: &Row,
    track: TrackId,
    shift: Shift,
    leaving: &[ClipId],
    window: &Window,
) -> Vec<Block> {
    let color = track_color(project, track, &window.theme().colors);
    let (hidden, muted, locked) = track_state(project, track);
    let sound_only = matches!(track, TrackId::Lane(id)
        if project.video.lanes().iter().any(|lane| lane.id == id && lane.kind == LaneKind::Audio));
    let mut moved = 0.0;
    let mut blocks = Vec::new();
    for mut clip in clips_on(project, track) {
        if let Some((id, by)) = shift
            && id == clip.id
        {
            moved = by;
        }
        clip.start += moved;
        if !view.shows(clip.start, clip.end()) {
            continue;
        }
        let mut block = clip_block(project, view, row, &clip, color, sound_only);
        block.faded = hidden || (sound_only && muted) || leaving.contains(&clip.id);
        if muted {
            block.wave = block.wave.filter(|_| sound_only);
        }
        block.locked = locked;
        if leaving.contains(&clip.id) {
            (block.selected, block.fade_handles) = (false, None);
        }
        block.handles &= block.selected && !locked;
        block.fade_handles = block.fade_handles.filter(|_| !locked);
        blocks.push(block);
    }
    blocks
}

pub(super) fn clip_block(
    project: &Project,
    view: &View,
    row: &Row,
    clip: &Shown,
    color: Hsla,
    sound_only: bool,
) -> Block {
    let asset = project.video.asset(clip.media);
    let (x, y) = (view.x(clip.start), view.top + row.y);
    // A hair apart, so cuts can be seen.
    let rect = Rect::new(x, y, ((clip.duration * view.scale) as f32 - 1.0).max(1.5), row.height);
    let selected = project.video.is_selected(clip.id);
    let mut block = Block {
        selected,
        handles: selected && rect.width > 3.0 * HANDLE,
        missing: project.missing.contains(&clip.media),
        ..Block::plain(rect, color, asset.map_or("", |asset| &asset.name).to_string())
    };
    if rect.width < 4.0 {
        return block;
    }
    let has_sound = is_heard(project, clip);
    let heard = project.video.heard(clip.id).filter(|_| has_sound);
    let peaks = project.waveforms.get(&clip.media).filter(|_| clip.volume > 0.0);
    let body = row.height - NAME_HEIGHT;
    let sound_height = match (sound_only, has_sound) {
        (true, _) => body - 2.0,
        (_, true) => (body * 0.32).max(11.0),
        _ => 0.0,
    };
    if !sound_only {
        let height = body - sound_height.max(2.0);
        block.pictures_y = (y + NAME_HEIGHT, height);
        block.pictures = pictures(project, view, clip, &rect, height);
    }
    block.wave = peaks.zip(heard).map(|(peaks, heard)| Wave {
        rect: Rect::new(x, y + row.height - sound_height - 1.0, rect.width, sound_height),
        peaks: peaks.clone(),
        clip: *clip,
        heard,
        half: !sound_only,
    });
    if let Some(heard) = heard {
        let at = |time: f64| (time * view.scale) as f32;
        // The last pixel of a clip is the gap to the next.
        let end = at(heard.end()).min(rect.width);
        block.fades = [(at(heard.offset), at(heard.fade(clip.fade_in))), (end, at(heard.fade(clip.fade_out)))];
        block.fade_handles = fade_handles(clip, &heard, view).filter(|_| selected);
    }
    let picked = project.ui.keyframe.filter(|(id, _)| *id == clip.id).map(|(_, at)| at);
    block.keys = project
        .video
        .keyframe_times(clip.id, None)
        .into_iter()
        .map(|at| {
            (
                (at * view.scale) as f32,
                picked.is_some_and(|picked| (picked - at).abs() < 0.01),
            )
        })
        .collect();
    block.key_y = view.top + key_y(row);
    block.beats = project
        .clip_beats(clip.id)
        .into_iter()
        .map(|at| (at * view.scale) as f32)
        .collect();
    if clip.frozen {
        block.badges.push((Icon::Snowflake, "".into()));
    }
    if clip.reversed {
        block.badges.push((Icon::Rewind, "".into()));
    }
    if let Some(speed) = speed_label(clip.speed) {
        block.badges.push((Icon::Gauge, speed.into()));
    }
    if clip.picture_only && !project.video.is_sound_in_step(clip.id) {
        // The sound doesn't go along.
        block.badges.push((Icon::AudioLines, "1x".into()));
    }
    if clip.effects {
        block.badges.push((Icon::Sparkles, "".into()));
    }
    if clip.animated {
        block.badges.push((Icon::Zap, "".into()));
    }
    if has_sound && clip.volume <= 0.0 {
        block.badges.push((Icon::VolumeX, "".into()));
    } else if has_sound && (clip.volume - 1.0).abs() > 0.01 {
        block
            .badges
            .push((Icon::Volume2, format!("{:.0}%", clip.volume * 100.0).into()));
    }
    block
}

/// The pictures along a clip, only where it is on screen.
fn pictures(
    project: &Project,
    view: &View,
    clip: &Shown,
    rect: &Rect,
    height: f32,
) -> Vec<(f32, f32, Arc<RenderImage>)> {
    let Some(video) = project
        .video
        .asset(clip.media)
        .and_then(|asset| asset.info.video.as_ref())
    else {
        return Vec::new();
    };
    let width = (height * video.width.max(1) as f32 / video.height.max(1) as f32).max(12.0);
    let first = (-rect.x / width).floor().max(0.0) as usize;
    let last = ((rect.width.min(view.width - rect.x)) / width).ceil().max(0.0) as usize;
    (first..last)
        .filter_map(|index| {
            let from = index as f32 * width;
            let into = view.seconds(from + width / 2.0).min(clip.duration);
            let picture = project.picture_at(clip.media, clip.source_time(into))?;
            Some((rect.x + from, width, picture.clone()))
        })
        .collect()
}

pub(super) fn text_blocks(project: &Project, view: &View, rows: &Rows, row: &Row, window: &Window) -> Vec<Block> {
    let colors = window.theme().colors;
    let (track, color) = match row.kind {
        RowKind::Captions => (TextTrack::Captions, colors.track_caption),
        _ => (TextTrack::Texts, colors.track_text),
    };
    let items = project.track(track).captions().iter().zip(rows.lines(track));
    items
        .filter(|(item, _)| view.shows(item.start, item.end))
        .map(|(item, line)| {
            let width = (((item.end - item.start) * view.scale) as f32 - 1.0).max(1.5);
            let y = view.top + row.y + *line as f32 * (TEXT_LINE + 2.0);
            let selected = project.track(track).is_selected(item.id);
            let label = if width > 18.0 {
                item.title().replace('\n', " ")
            } else {
                String::new()
            };
            let mut block = Block::plain(Rect::new(view.x(item.start), y, width, TEXT_LINE), color, label);
            block.selected = selected;
            block.handles = selected && width > 3.0 * HANDLE;
            if item.shape.is_some() && width > 40.0 {
                block.badges.push((Icon::Shapes, "".into()));
            }
            block
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(clip: Shown) -> Wave {
        // One second quiet, one loud.
        let peaks = [0.2f32, 0.8]
            .iter()
            .flat_map(|level| vec![*level; PEAKS_PER_SECOND as usize])
            .collect();
        Wave {
            rect: Rect::new(0.0, 0.0, 200.0, 20.0),
            peaks: Arc::new(peaks),
            heard: Heard {
                offset: 0.0,
                duration: clip.duration,
                source_start: clip.source_start,
                speed: clip.speed,
                reversed: clip.reversed,
            },
            clip,
            half: false,
        }
    }

    const CLIP: Shown = Shown {
        id: 1,
        media: 1,
        start: 0.0,
        duration: 2.0,
        source_start: 0.0,
        speed: 1.0,
        reversed: false,
        picture_only: false,
        frozen: false,
        volume: 1.0,
        fade_in: 0.0,
        fade_out: 0.0,
        effects: false,
        animated: false,
    };

    #[test]
    fn a_sound_outline_shows_what_is_heard() {
        let at = |clip: Shown, x: f32| wave(clip).level(x, x + 2.0, 100.0);
        assert_eq!((at(CLIP, 50.0), at(CLIP, 150.0)), (0.2, 0.8));
        assert_eq!(at(Shown { reversed: true, ..CLIP }, 50.0), 0.8);
        assert_eq!(at(Shown { volume: 0.5, ..CLIP }, 150.0), 0.4);
        assert!((at(Shown { fade_in: 1.0, ..CLIP }, 50.0) - 0.1).abs() < 1e-5);
        assert!((at(Shown { fade_out: 1.0, ..CLIP }, 198.0) - 0.016).abs() < 1e-5);
        assert_eq!(
            at(
                Shown {
                    speed: 2.0,
                    duration: 1.0,
                    ..CLIP
                },
                75.0
            ),
            0.8
        );
        // Past the end of the file there is nothing.
        assert_eq!(
            at(
                Shown {
                    source_start: 5.0,
                    ..CLIP
                },
                50.0
            ),
            0.0
        );
    }

    #[test]
    fn a_sound_outline_keeps_the_pace_of_the_sound() {
        // Four seconds of clip; the sound comes in at 1 and is over at 3.
        let clip = Shown {
            speed: 0.5,
            duration: 4.0,
            picture_only: true,
            fade_in: 1.0,
            fade_out: 0.5,
            ..CLIP
        };
        let heard = Heard {
            offset: 1.0,
            duration: 2.0,
            source_start: 0.0,
            speed: 1.0,
            reversed: false,
        };
        let wave = Wave { heard, ..wave(clip) };
        let at = |x: f32| wave.level(x, x + 2.0, 100.0);
        assert_eq!((at(50.0), at(350.0)), (0.0, 0.0));
        assert!((at(150.0) - 0.1).abs() < 1e-5);
        assert_eq!(at(230.0), 0.8);
        assert!((at(275.0) - 0.4).abs() < 1e-5);
        // Half in the silence before it.
        assert_eq!(at(99.0), 0.0);
    }

    #[test]
    fn speeds_are_short() {
        assert_eq!(speed_label(1.0), None);
        assert_eq!(speed_label(2.0).unwrap(), "2x");
        assert_eq!(speed_label(0.75).unwrap(), "0.75x");
    }
}
