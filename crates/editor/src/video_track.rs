//! The video track: imported media and the clips cut from it.
//!
//! The track is magnetic: clips sit end to end with no gaps, so deleting
//! one pulls the rest back and splitting one keeps everything in place.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::animation::Animations;
use crate::captions::Edge;
use crate::cutout::{Cutout, Quality};
use crate::effects::Effect;
use crate::keyframes::{Curve, Keyframes};
use crate::look::Look;
use crate::sound::Sound;

mod motion;
mod own_sound;
mod ranges;
mod selection;
mod tracks;

pub use own_sound::{Heard, OwnSound};
pub(crate) use ranges::Cuts;
pub use selection::CopiedClips;
pub use tracks::{LaneTarget, MainTrack, TrackId};

pub type MediaId = u64;
pub type ClipId = u64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaAsset {
    pub id: MediaId,
    pub path: PathBuf,
    pub name: String,
    pub info: media::MediaInfo,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub media: MediaId,
    /// Where the clip starts in its media, in seconds.
    pub source_start: f64,
    pub duration: f64,
    /// Sound level, 1.0 as recorded.
    #[serde(default = "full_volume")]
    pub volume: f32,
    /// How the picture sits in the frame when their shapes differ.
    #[serde(default)]
    pub fit: FitMode,
    /// Playback speed: 2.0 plays twice as fast (and lasts half as long).
    #[serde(default = "normal_speed")]
    pub speed: f64,
    /// Sound fade-in and fade-out lengths, in timeline seconds.
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    /// Turning, zoom, opacity, color and background removal.
    #[serde(default)]
    pub look: Look,
    /// A freeze frame: the picture at `source_start`, held, without sound.
    #[serde(default)]
    pub frozen: bool,
    /// Plays the same stretch of media backwards.
    #[serde(default)]
    pub reversed: bool,
    /// The sound's own place in the media, when the speed is only the
    /// picture's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_sound: Option<OwnSound>,
    /// Laid on the picture in order.
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub animations: Animations,
    #[serde(default)]
    pub keyframes: Keyframes,
    /// What shows where the picture leaves the frame empty.
    #[serde(default)]
    pub background: Background,
    /// Pan, noise reduction, loudness, tone and voice effects.
    #[serde(default)]
    pub sound: Sound,
    /// Seconds its effects and loops had been running where it starts: a
    /// split's right half goes on from the left one.
    #[serde(default)]
    pub phase: f64,
}

fn full_volume() -> f32 {
    1.0
}

fn normal_speed() -> f64 {
    1.0
}

/// What is behind a main-track clip that doesn't fill the frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Background {
    #[default]
    Black,
    /// 0xRRGGBB.
    Color(u32),
    /// The clip itself, filling the frame, blurred this much (0 to 1).
    Blur(f32),
}

impl Background {
    /// One of each, to choose from.
    pub const ALL: [Self; 3] = [Self::Black, Self::Color(0xFFFFFF), Self::Blur(0.5)];

    pub fn label(self) -> &'static str {
        match self {
            Self::Black => "Black",
            Self::Color(_) => "Color",
            Self::Blur(_) => "Blur",
        }
    }
}

pub const MIN_SPEED: f64 = 0.25;
pub const MAX_SPEED: f64 = 4.0;
/// Longest fade, in seconds.
pub const MAX_FADE: f64 = 10.0;

/// How a clip's picture fills a frame of another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FitMode {
    /// All of the picture, with bars where shapes differ.
    #[default]
    Fit,
    /// The whole frame, cropping what overflows.
    Fill,
}

/// The video's shape, like CapCut's ratio menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aspect {
    /// The first clip's own shape.
    #[default]
    Original,
    Landscape16x9,
    Portrait9x16,
    Square,
    Portrait4x5,
    Landscape4x3,
}

impl Aspect {
    pub const ALL: [Self; 6] = [
        Self::Original,
        Self::Landscape16x9,
        Self::Portrait9x16,
        Self::Square,
        Self::Portrait4x5,
        Self::Landscape4x3,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Landscape16x9 => "16:9",
            Self::Portrait9x16 => "9:16",
            Self::Square => "1:1",
            Self::Portrait4x5 => "4:5",
            Self::Landscape4x3 => "4:3",
        }
    }

    /// Where it's used, as a hint in the menu.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Original => "Same as the first clip",
            Self::Landscape16x9 => "YouTube",
            Self::Portrait9x16 => "TikTok, Reels, Shorts",
            Self::Square => "Instagram post",
            Self::Portrait4x5 => "Instagram portrait",
            Self::Landscape4x3 => "Classic",
        }
    }

    /// The 1080p frame for this shape.
    fn size(self) -> Option<(u32, u32)> {
        match self {
            Self::Original => None,
            Self::Landscape16x9 => Some((1920, 1080)),
            Self::Portrait9x16 => Some((1080, 1920)),
            Self::Square => Some((1080, 1080)),
            Self::Portrait4x5 => Some((1080, 1350)),
            Self::Landscape4x3 => Some((1440, 1080)),
        }
    }
}

pub type LaneId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaneKind {
    /// Pictures laid over the main track (picture in picture, overlays).
    Video,
    /// Sound only: music, narration, effects.
    Audio,
}

/// A clip on an extra lane, placed freely in time (gaps allowed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaneClip {
    pub id: ClipId,
    pub media: MediaId,
    /// Timeline seconds where it starts.
    pub start: f64,
    pub source_start: f64,
    pub duration: f64,
    pub volume: f32,
    /// Overlays only: size relative to the frame, and center (0..1).
    pub scale: f32,
    pub position: (f32, f32),
    /// Playback speed: 2.0 plays twice as fast (and lasts half as long).
    #[serde(default = "normal_speed")]
    pub speed: f64,
    /// Sound fade-in and fade-out lengths, in timeline seconds.
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    /// Turning, opacity, color and background removal.
    #[serde(default)]
    pub look: Look,
    /// Pan, noise reduction, loudness, tone and voice effects.
    #[serde(default)]
    pub sound: Sound,
    /// A freeze frame moved here from the main track.
    #[serde(default)]
    pub frozen: bool,
    /// Plays the same stretch of media backwards.
    #[serde(default)]
    pub reversed: bool,
    /// The sound's own place in the media, when the speed is only the
    /// picture's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_sound: Option<OwnSound>,
    /// Laid on the picture in order.
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub animations: Animations,
    #[serde(default)]
    pub keyframes: Keyframes,
    /// Seconds its effects and loops had been running where it starts.
    #[serde(default)]
    pub phase: f64,
}

impl LaneClip {
    /// A whole media file, as it is.
    fn new(id: ClipId, media: MediaId, start: f64, duration: f64) -> Self {
        Self {
            id,
            media,
            start,
            source_start: 0.0,
            duration,
            volume: 1.0,
            scale: 1.0,
            position: (0.5, 0.5),
            speed: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            look: Look::default(),
            sound: Sound::default(),
            frozen: false,
            reversed: false,
            own_sound: None,
            effects: Vec::new(),
            animations: Animations::default(),
            keyframes: Keyframes::default(),
            phase: 0.0,
        }
    }

    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    /// The media time shown at timeline `time`.
    pub fn source_time(&self, time: f64) -> f64 {
        let into = (time - self.start).clamp(0.0, self.duration);
        media_time(self.source_start, self.duration, self.speed, self.frozen, self.reversed, into)
    }
}

/// The media time shown `into` seconds after a clip starts.
fn media_time(source_start: f64, duration: f64, speed: f64, frozen: bool, reversed: bool, into: f64) -> f64 {
    if frozen {
        source_start
    } else if reversed {
        // Just inside: the frame right at the end belongs to what was cut
        // away.
        (source_start + (duration - into) * speed - HOLD_BEFORE_CUT).max(source_start)
    } else {
        source_start + into * speed
    }
}

/// A clip's stretch of media and its place in time.
#[derive(Clone, Copy)]
struct Span {
    source_start: f64,
    duration: f64,
    speed: f64,
    reversed: bool,
}

impl Span {
    /// Makes the clip up to `grow` seconds longer (or shorter) at `edge`,
    /// as far as its media goes: `length` seconds, or `None` for held
    /// pictures. Returns how much longer it got.
    fn extend(&mut self, edge: Edge, grow: f64, length: Option<f64>) -> f64 {
        // Backwards, the clip starts where its media ends.
        let at_media_start = (edge == Edge::Start) != self.reversed;
        let room = match length {
            None => f64::INFINITY,
            Some(_) if at_media_start => self.source_start / self.speed,
            Some(length) => (length - self.source_start) / self.speed - self.duration,
        };
        // A split may have left it shorter than a trim would: no reason to
        // grow over what is beside it.
        let grow = grow.min(room.max(0.0)).max((MIN_TRIM - self.duration).min(0.0));
        self.duration += grow;
        if length.is_some() && at_media_start {
            self.source_start = (self.source_start - grow * self.speed).max(0.0);
        }
        grow
    }
}

/// An extra track. Its clips never overlap and stay sorted by start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub id: LaneId,
    pub kind: LaneKind,
    pub muted: bool,
    /// Lowers this track while the other tracks have sound (music under
    /// a voice).
    #[serde(default)]
    pub duck: bool,
    /// Neither drawn nor heard.
    #[serde(default)]
    pub hidden: bool,
    /// Its clips can't be changed.
    #[serde(default)]
    pub locked: bool,
    /// Empty until the user names it.
    #[serde(default)]
    pub name: String,
    /// Laid over the volume of each of its clips.
    #[serde(default = "full_volume")]
    pub volume: f32,
    pub clips: Vec<LaneClip>,
}

/// How a lane plays: muted, ducked, and its volume.
type LaneSound = (bool, bool, f32);

impl Lane {
    fn sounds(&self) -> LaneSound {
        (self.muted, self.duck, self.volume)
    }
}

/// A clip on the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub enum CopiedClip {
    Main(Clip),
    Lane(LaneKind, LaneClip),
}

/// A picture to lay over the main track.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    pub source: FrameSource,
    pub scale: f32,
    pub position: (f32, f32),
}

pub const MAX_VOLUME: f32 = 2.0;

/// What automatic captions listen to, like Kdenlive's speech-to-text
/// scope: everything as you hear it, one track, or one clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionSource {
    All,
    Main,
    Lane(LaneId),
    Clip(ClipId),
}

/// Sound to transcribe: sources timed from `start`, covering `start..end`
/// of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptionPlan {
    pub sources: Vec<AudioSource>,
    pub start: f64,
    pub end: f64,
}

/// A clip placed on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedClip<'a> {
    pub clip: &'a Clip,
    /// Timeline seconds where the clip starts.
    pub start: f64,
}

impl PlacedClip<'_> {
    pub fn end(&self) -> f64 {
        self.start + self.clip.duration
    }

    /// The media time shown at timeline `time`.
    pub fn source_time(&self, time: f64) -> f64 {
        let clip = self.clip;
        let into = (time - self.start).clamp(0.0, clip.duration);
        media_time(clip.source_start, clip.duration, clip.speed, clip.frozen, clip.reversed, into)
    }
}

/// When a clip shows, transitions included.
struct Showing<'a> {
    from: f64,
    to: f64,
    look: &'a Look,
    media: MediaId,
    /// 0 for a frozen picture.
    speed: f64,
}

/// Shortest clip a split may leave behind, in seconds.
const MIN_CLIP: f64 = 0.05;
/// Shortest clip a trim may leave, in seconds.
const MIN_TRIM: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionKind {
    Dissolve,
    FadeBlack,
    WipeLeft,
    SlideLeft,
    FadeWhite,
    WipeRight,
    SlideRight,
    SlideUp,
    SlideDown,
    Zoom,
    Circle,
}

impl TransitionKind {
    pub const ALL: [Self; 11] = [
        Self::Dissolve,
        Self::FadeBlack,
        Self::FadeWhite,
        Self::WipeLeft,
        Self::WipeRight,
        Self::SlideLeft,
        Self::SlideRight,
        Self::SlideUp,
        Self::SlideDown,
        Self::Zoom,
        Self::Circle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dissolve => "Dissolve",
            Self::FadeBlack => "Fade to black",
            Self::FadeWhite => "Flash white",
            Self::WipeLeft => "Wipe right",
            Self::WipeRight => "Wipe left",
            Self::SlideLeft => "Slide left",
            Self::SlideRight => "Slide right",
            Self::SlideUp => "Slide up",
            Self::SlideDown => "Slide down",
            Self::Zoom => "Zoom",
            Self::Circle => "Circle",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    /// Seconds, centered on the cut.
    pub duration: f64,
}

pub const DEFAULT_TRANSITION: f64 = 0.6;
/// How far before a cut the outgoing side of a transition holds, in seconds:
/// under one frame even at 120 fps, but past the decoder's 1 ms tolerance.
const HOLD_BEFORE_CUT: f64 = 0.005;
pub const MAX_TRANSITION: f64 = 3.0;

/// Where a frame comes from: a time in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameSource {
    pub path: PathBuf,
    pub time: f64,
    /// Cover the frame (cropping) instead of fitting inside it.
    pub fill: bool,
    /// As it is at this moment, moved by keyframes and animations.
    pub look: Look,
    /// Asked for ever earlier times: decode with that in mind.
    pub reversed: bool,
    pub effects: Vec<Effect>,
    /// Seconds into the clip, for effects that move (0 when none do).
    pub clip_time: f64,
    /// How much of the picture shows, from its left edge: under 1 during a
    /// wipe animation.
    pub shown: f32,
    /// Behind the picture (main track only).
    pub background: Background,
}

/// What to show at one moment of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub enum FramePlan {
    Black,
    Single(FrameSource),
    /// Inside a transition: `from` gives way to `to` as `progress` goes 0 → 1.
    /// A side is `None` when its clip has no picture.
    Blend {
        from: Option<FrameSource>,
        to: Option<FrameSource>,
        kind: TransitionKind,
        progress: f32,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoTrack {
    media: Vec<MediaAsset>,
    clips: Vec<Clip>,
    /// The selected clips, on any track; the last one is the one single-clip
    /// controls act on.
    #[serde(skip)]
    selection: Vec<ClipId>,
    /// Transitions at cuts, keyed by the clip before the cut.
    transitions: BTreeMap<ClipId, Transition>,
    /// Extra video and audio tracks, bottom to top.
    #[serde(default)]
    lanes: Vec<Lane>,
    /// The video's shape.
    #[serde(default)]
    aspect: Aspect,
    /// Whether the main track is hidden, muted or locked, and its name.
    #[serde(default)]
    main: MainTrack,
    /// Laid over the volume of everything.
    #[serde(default = "full_volume")]
    master_volume: f32,
    next_id: u64,
}

impl Default for VideoTrack {
    fn default() -> Self {
        Self {
            media: Vec::new(),
            clips: Vec::new(),
            selection: Vec::new(),
            transitions: BTreeMap::new(),
            lanes: Vec::new(),
            aspect: Aspect::default(),
            main: MainTrack::default(),
            master_volume: 1.0,
            next_id: 0,
        }
    }
}

impl VideoTrack {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Same media, clips and transitions, ignoring the selection.
    pub fn content_eq(&self, other: &Self) -> bool {
        self.media == other.media
            && self.clips == other.clips
            && self.transitions == other.transitions
            && self.lanes == other.lanes
            && self.aspect == other.aspect
            && self.main == other.main
            && self.master_volume == other.master_volume
    }

    pub fn media(&self) -> &[MediaAsset] {
        &self.media
    }

    pub fn asset(&self, id: MediaId) -> Option<&MediaAsset> {
        self.media.iter().find(|asset| asset.id == id)
    }

    /// Points a media item at another file (it moved, or was relinked).
    pub fn set_media_path(&mut self, id: MediaId, path: PathBuf) {
        if let Some(asset) = self.media.iter_mut().find(|asset| asset.id == id) {
            asset.path = path;
        }
    }

    /// Relinks a media item to a new file, with that file's details.
    pub fn relink(&mut self, id: MediaId, path: PathBuf, info: media::MediaInfo) {
        if let Some(asset) = self.media.iter_mut().find(|asset| asset.id == id) {
            asset.name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            asset.path = path;
            asset.info = info;
        }
    }

    pub fn add_media(&mut self, path: PathBuf, info: media::MediaInfo) -> MediaId {
        let id = self.next_id();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        self.media.push(MediaAsset {
            id,
            path,
            name,
            info,
        });
        id
    }

    /// Puts the whole of a media file at the end of the track.
    pub fn append(&mut self, media: MediaId) -> Option<ClipId> {
        self.insert_whole(media, self.clips.len())
    }

    /// Puts the whole of a media file on the track where it is dropped at
    /// `time`: between clips, before the first one whose middle is later.
    /// Selects it.
    pub fn insert_at(&mut self, media: MediaId, time: f64) -> Option<ClipId> {
        // Not on the track yet: its place depends on the pointer alone.
        let id = self.insert_whole(media, self.drop_index(0, time))?;
        self.select(Some(id));
        Some(id)
    }

    fn insert_whole(&mut self, media: MediaId, index: usize) -> Option<ClipId> {
        if self.main.locked {
            return None;
        }
        let duration = self.asset(media)?.info.duration;
        if duration <= 0.0 {
            return None;
        }
        let id = self.next_id();
        self.clips.insert(index, Clip {
            id,
            media,
            source_start: 0.0,
            duration,
            volume: 1.0,
            fit: FitMode::Fit,
            speed: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            look: Look::default(),
            frozen: false,
            reversed: false,
            own_sound: None,
            effects: Vec::new(),
            animations: Animations::default(),
            keyframes: Keyframes::default(),
            background: Background::Black,
            sound: Sound::default(),
            phase: 0.0,
        });
        Some(id)
    }

    pub fn placed(&self) -> impl Iterator<Item = PlacedClip<'_>> {
        self.clips.iter().scan(0.0, |start, clip| {
            let placed = PlacedClip {
                clip,
                start: *start,
            };
            *start += clip.duration;
            Some(placed)
        })
    }

    /// The main track's length.
    pub fn main_duration(&self) -> f64 {
        self.clips.iter().map(|clip| clip.duration).sum()
    }

    /// Where the last thing on any track ends.
    pub fn duration(&self) -> f64 {
        self.lanes
            .iter()
            .flat_map(|lane| lane.clips.iter().map(LaneClip::end))
            .fold(self.main_duration(), f64::max)
    }

    /// The clip under timeline `time`.
    pub fn clip_at(&self, time: f64) -> Option<PlacedClip<'_>> {
        self.placed()
            .find(|placed| placed.start <= time && time < placed.end())
    }

    /// The clip single-clip controls act on: the last one selected.
    pub fn selected(&self) -> Option<ClipId> {
        self.selection.last().copied()
    }

    /// Selects one clip alone, or nothing.
    pub fn select(&mut self, clip: Option<ClipId>) {
        self.selection = clip.into_iter().collect();
    }

    /// Splits the clip under `time` in two. Returns the new right-hand clip.
    pub fn split_at(&mut self, time: f64) -> Option<ClipId> {
        if self.main.locked {
            return None;
        }
        let (index, offset) = self.placed().enumerate().find_map(|(index, placed)| {
            let offset = time - placed.start;
            (offset > MIN_CLIP && offset < placed.clip.duration - MIN_CLIP)
                .then_some((index, offset))
        })?;
        let id = self.next_id();
        let left = &mut self.clips[index];
        let rest = left.duration - offset;
        let sound = own_sound::cut(left.own_sound, left.duration, left.speed, offset);
        let mut right = Clip {
            id,
            source_start: match (left.frozen, left.reversed) {
                (false, false) => left.source_start + offset * left.speed,
                _ => left.source_start,
            },
            duration: rest,
            animations: Animations { enter: None, ..left.animations },
            own_sound: sound.right,
            // The fade-in stays at the start, the fade-out at the end.
            fade_in: if sound.ahead { left.fade_in.min(rest / 2.0) } else { 0.0 },
            fade_out: left.fade_out.min((left.duration - offset) / 2.0),
            phase: left.phase + offset,
            ..left.clone()
        };
        right.keyframes.retime(|time| time - offset);
        settle_cut(&mut right.keyframes, rest, &mut right.look, &mut right.volume, right.own_sound.is_some());
        settle_cut(&mut left.keyframes, offset, &mut left.look, &mut left.volume, left.own_sound.is_some());
        left.animations.exit = None;
        if left.reversed && !left.frozen {
            left.source_start += rest * left.speed;
        }
        left.own_sound = sound.left;
        left.duration = offset;
        left.fade_out = if sound.over { left.fade_out.min(offset / 2.0) } else { 0.0 };
        left.fade_in = left.fade_in.min(offset / 2.0);
        let left_id = left.id;
        self.clips.insert(index + 1, right);
        // A transition at the end of the old clip now ends the right half.
        if let Some(transition) = self.transitions.remove(&left_id) {
            self.transitions.insert(id, transition);
        }
        self.select(Some(id));
        Some(id)
    }

    /// Removes the selected clips; later clips on the main track move back
    /// to fill the gaps.
    pub fn delete_selected(&mut self) -> bool {
        // Those on locked tracks stay, and stay selected.
        let selection = std::mem::take(&mut self.selection);
        let (kept, gone): (Vec<_>, Vec<_>) = selection.into_iter().partition(|id| self.is_locked(*id));
        self.selection = kept;
        let count = |track: &Self| track.clips.len() + track.lanes.iter().map(|lane| lane.clips.len()).sum::<usize>();
        let before = count(self);
        self.clips.retain(|clip| !gone.contains(&clip.id));
        for lane in &mut self.lanes {
            lane.clips.retain(|clip| !gone.contains(&clip.id));
        }
        self.drop_empty_lanes();
        for id in gone {
            self.transitions.remove(&id);
        }
        count(self) != before
    }

    pub fn clip_index(&self, id: ClipId) -> Option<usize> {
        self.clips.iter().position(|clip| clip.id == id)
    }

    /// Moves a clip to `index` among the clips (the track stays packed).
    pub fn move_clip(&mut self, id: ClipId, index: usize) {
        let Some(from) = self.clip_index(id).filter(|_| !self.main.locked) else {
            return;
        };
        let clip = self.clips.remove(from);
        let index = index.min(self.clips.len());
        self.clips.insert(index, clip);
    }

    /// Where a clip dropped with its start at `time` lands, as an index
    /// among the other clips: after every clip whose middle is before the
    /// dropped clip's middle.
    pub fn drop_index(&self, id: ClipId, time: f64) -> usize {
        let duration = self
            .clips
            .iter()
            .find(|clip| clip.id == id)
            .map_or(0.0, |clip| clip.duration);
        let center = time + duration / 2.0;
        // Lay the other clips out as if the dragged one were gone.
        let mut start = 0.0;
        let mut index = 0;
        for clip in self.clips.iter().filter(|clip| clip.id != id) {
            if start + clip.duration / 2.0 < center {
                index += 1;
            }
            start += clip.duration;
        }
        index
    }

    fn is_still(&self, media: MediaId) -> bool {
        self.asset(media).is_some_and(|asset| asset.info.still)
    }

    /// How long clips of a media item can get: photos have no end.
    fn source_length(&self, media: MediaId) -> f64 {
        self.asset(media)
            .filter(|asset| !asset.info.still)
            .map_or(f64::INFINITY, |asset| asset.info.duration)
    }

    /// Whether a clip holds one picture (a photo or a freeze frame), so
    /// speed means nothing to it.
    pub fn is_held(&self, id: ClipId) -> bool {
        if let Some((_, clip)) = self.lane_clip(id) {
            return clip.frozen || self.is_still(clip.media);
        }
        self.clips
            .iter()
            .find(|clip| clip.id == id)
            .is_some_and(|clip| clip.frozen || self.is_still(clip.media))
    }

    /// The clip's own look, whatever its keyframes say (see `look_at`).
    pub fn look(&self, id: ClipId) -> Option<Look> {
        self.lane_clip(id)
            .map(|(_, clip)| clip.look)
            .or_else(|| self.clips.iter().find(|clip| clip.id == id).map(|clip| clip.look))
    }

    /// Sets the clip's own look. Properties with keyframes go on following
    /// those: `set_look_at` edits them too.
    pub fn set_look(&mut self, id: ClipId, look: Look) {
        if self.is_locked(id) {
            return;
        }
        let look = look.clamped();
        if let Some((lane, index)) = self.lane_position(id) {
            self.lanes[lane].clips[index].look = look;
        } else if let Some(clip) = self.clips.iter_mut().find(|clip| clip.id == id) {
            clip.look = look;
        }
    }

    /// Gives every clip with a picture the colors and filter of `id`,
    /// except on locked tracks.
    pub fn colors_to_all(&mut self, id: ClipId) {
        let Some(from) = self.look(id) else {
            return;
        };
        let main = self.clips.iter_mut().filter(|_| !self.main.locked).map(|clip| &mut clip.look);
        let lanes = self.lanes.iter_mut().filter(|lane| !lane.locked);
        for look in main.chain(lanes.flat_map(|lane| lane.clips.iter_mut().map(|clip| &mut clip.look))) {
            look.color = from.color;
            look.filter = from.filter;
        }
    }

    /// Holds the main track's picture at `time` for `duration` seconds,
    /// splitting the clip there. Returns the new clip.
    pub fn freeze_at(&mut self, time: f64, duration: f64) -> Option<ClipId> {
        if self.main.locked {
            return None;
        }
        let placed = self.clip_at(time)?;
        self.asset(placed.clip.media)?.info.video?;
        let source = placed.source_time(time);
        let look = placed.clip.keyframes.look_at(placed.clip.look, time - placed.start);
        let phase = placed.clip.phase + time - placed.start;
        let (clip, start) = (placed.clip.clone(), placed.start);
        let before = self.clip_index(clip.id)?;
        // Near an edge there is nothing to split: it goes beside the clip.
        let index = if self.split_at(time).is_some() || time - start > clip.duration / 2.0 {
            before + 1
        } else {
            before
        };
        // Beside the clip's end, a transition there moves to the new clip.
        let id = self.next_id();
        if index == before + 1 {
            if let Some(transition) = self.transitions.remove(&clip.id) {
                self.transitions.insert(id, transition);
            }
        }
        self.clips.insert(
            index,
            Clip {
                id,
                source_start: source,
                duration: duration.max(MIN_TRIM),
                speed: 1.0,
                fade_in: 0.0,
                fade_out: 0.0,
                frozen: true,
                reversed: false,
                own_sound: None,
                look,
                phase,
                animations: Animations::default(),
                keyframes: Keyframes::default(),
                ..clip
            },
        );
        self.select(Some(id));
        Some(id)
    }

    /// Whether `detach_audio` has sound to take from this clip.
    pub fn can_detach_audio(&self, id: ClipId) -> bool {
        // Keyframes stand in for the volume.
        fn loudest(volume: f32, keys: &Keyframes) -> f32 {
            let keyed = keys.volume.keys().iter().map(|key| key.value).reduce(f32::max);
            keyed.unwrap_or(volume)
        }
        let (media, volume, frozen) = if let Some((lane, clip)) = self.lane_clip(id) {
            if lane.kind == LaneKind::Audio {
                return false;
            }
            (clip.media, loudest(clip.volume, &clip.keyframes), clip.frozen)
        } else if let Some(clip) = self.clips.iter().find(|clip| clip.id == id) {
            (clip.media, loudest(clip.volume, &clip.keyframes), clip.frozen)
        } else {
            return false;
        };
        volume > 0.0
            && !frozen
            && !self.is_locked(id)
            && self.asset(media).is_some_and(|asset| asset.info.video.is_some())
            && self.heard(id).is_some()
    }

    /// Moves a video clip's sound to an audio lane, at the same moment and
    /// with the same trim, speed, volume and fades; the clip goes silent.
    /// Where only the picture's speed changed, what was heard at its normal
    /// pace is what moves.
    /// The lane is as muted, ducked and loud as the clip's own.
    /// Selects and returns the new sound clip.
    pub fn detach_audio(&mut self, id: ClipId) -> Option<ClipId> {
        if !self.can_detach_audio(id) {
            return None;
        }
        let (piece, heard) = (self.piece(id)?, self.heard(id)?);
        let start = piece.start + heard.offset;
        let mut keyframes = Keyframes { volume: piece.volume_keys, ..Keyframes::default() };
        keyframes.retime(|time| time - heard.offset);
        let sounds = match self.lane_clip(id) {
            Some((lane, _)) => (lane.muted || lane.hidden, lane.duck, lane.volume),
            None => (self.main.muted || self.main.hidden, false, self.main.volume),
        };
        let lane = self.free_lane(LaneKind::Audio, start, heard.duration, Some(sounds));
        let sound = self.next_id();
        let clips = &mut self.lanes[lane].clips;
        clips.push(LaneClip {
            source_start: heard.source_start,
            volume: piece.volume,
            speed: heard.speed,
            fade_in: heard.fade(piece.fade_in),
            fade_out: heard.fade(piece.fade_out),
            sound: piece.sound,
            reversed: heard.reversed,
            keyframes,
            ..LaneClip::new(sound, piece.media, start, heard.duration)
        });
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.set_volume(id, 0.0);
        self.set_fades(id, 0.0, 0.0);
        self.set_sound(id, Sound::default());
        self.select(Some(sound));
        Some(sound)
    }

    /// The selected clip (the last, of several), to paste later.
    pub fn copy_selected(&self) -> Option<CopiedClip> {
        self.copy_clip(self.selected()?)
    }

    fn copy_clip(&self, id: ClipId) -> Option<CopiedClip> {
        if let Some((lane, clip)) = self.lane_clip(id) {
            return Some(CopiedClip::Lane(lane.kind, clip.clone()));
        }
        self.clips.iter().find(|clip| clip.id == id).cloned().map(CopiedClip::Main)
    }

    /// Pastes a copy: a main-track clip after the clip under `time` (or at
    /// the end), any other at `time` on a lane with room. Selects it.
    pub fn paste(&mut self, copied: &CopiedClip, time: f64) -> Option<ClipId> {
        match copied {
            CopiedClip::Main(clip) => {
                self.asset(clip.media).filter(|_| !self.main.locked)?;
                let under = self.clip_at(time).map(|placed| placed.clip.id);
                let index = under.and_then(|id| self.clip_index(id)).map_or(self.clips.len(), |i| i + 1);
                let id = self.next_id();
                self.clips.insert(index, Clip { id, ..clip.clone() });
                // A transition into the next clip now starts from the copy.
                if let Some(transition) = under.and_then(|under| self.transitions.remove(&under)) {
                    self.transitions.insert(id, transition);
                }
                self.select(Some(id));
                Some(id)
            }
            CopiedClip::Lane(kind, clip) => {
                self.asset(clip.media)?;
                let start = time.max(0.0);
                let lane = self.free_lane(*kind, start, clip.duration, None);
                let id = self.next_id();
                let clips = &mut self.lanes[lane].clips;
                clips.push(LaneClip { id, start, ..clip.clone() });
                clips.sort_by(|a, b| a.start.total_cmp(&b.start));
                self.select(Some(id));
                Some(id)
            }
        }
    }

    /// Moves one edge of a clip by `delta` seconds, within its media.
    pub fn trim(&mut self, id: ClipId, edge: Edge, delta: f64) {
        let Some(index) = self.clip_index(id).filter(|_| !self.main.locked) else {
            return;
        };
        let held = self.is_held(id);
        let length = (!held).then(|| self.source_length(self.clips[index].media));
        let clip = &mut self.clips[index];
        let mut span = Span {
            source_start: clip.source_start,
            duration: clip.duration,
            speed: clip.speed,
            reversed: clip.reversed,
        };
        let grown = span.extend(edge, if edge == Edge::Start { -delta } else { delta }, length);
        (clip.source_start, clip.duration) = (span.source_start, span.duration);
        if edge == Edge::Start {
            // Keyframes stay on the pictures they were put on.
            clip.keyframes.retime(|time| time + grown);
            if let Some(sound) = &mut clip.own_sound {
                sound.grow_start(grown, clip.speed);
            }
        }
        clip.fade_in = clip.fade_in.min(clip.duration / 2.0);
        clip.fade_out = clip.fade_out.min(clip.duration / 2.0);
    }

    /// The transition after `clip`, if it has one and a clip follows it.
    pub fn transition_after(&self, clip: ClipId) -> Option<Transition> {
        let index = self.clip_index(clip)?;
        if index + 1 < self.clips.len() {
            self.transitions.get(&clip).copied()
        } else {
            None
        }
    }

    pub fn set_transition(&mut self, clip: ClipId, transition: Option<Transition>) {
        if self.main.locked {
            return;
        }
        match transition {
            Some(transition) => {
                let duration = transition.duration.clamp(0.1, MAX_TRANSITION);
                self.transitions.insert(clip, Transition { duration, ..transition });
            }
            None => {
                self.transitions.remove(&clip);
            }
        }
    }

    pub fn aspect(&self) -> Aspect {
        self.aspect
    }

    pub fn set_aspect(&mut self, aspect: Aspect) {
        self.aspect = aspect;
    }

    pub fn set_fit(&mut self, clip: ClipId, fit: FitMode) {
        if let Some(clip) = self.clips.iter_mut().find(|c| c.id == clip && !self.main.locked) {
            clip.fit = fit;
        }
    }

    /// The first picture's frame rate, or 30.
    pub fn frame_rate(&self) -> f64 {
        let main = self.clips.iter().map(|clip| clip.media);
        let lanes = self.lanes.iter().flat_map(|lane| lane.clips.iter().map(|clip| clip.media));
        main.chain(lanes)
            .find_map(|media| {
                self.asset(media).filter(|asset| !asset.info.still).and_then(|asset| asset.info.video)
            })
            .map_or(30.0, |video| video.frame_rate)
    }

    /// The frame size at 1080p-class resolution: the chosen shape, or the
    /// first clip with a picture, or 1080p.
    pub fn output_size(&self) -> (u32, u32) {
        if let Some(size) = self.aspect.size() {
            return size;
        }
        let main = self.clips.iter().map(|clip| clip.media);
        let lanes = self.lanes.iter().flat_map(|lane| lane.clips.iter().map(|clip| clip.media));
        main.chain(lanes)
            .find_map(|media| self.asset(media).and_then(|asset| asset.info.video))
            .map_or((1920, 1080), |video| (video.width, video.height))
    }

    fn frame_source(&self, placed: &PlacedClip, time: f64) -> Option<FrameSource> {
        let clip = placed.clip;
        let asset = self.asset(clip.media)?;
        asset.info.video?;
        let into = (time - placed.start).clamp(0.0, clip.duration);
        let look = clip.keyframes.look_at(clip.look, into);
        let mut size = self.fitted(clip.media, &look).unwrap_or((1.0, 1.0));
        if clip.fit == FitMode::Fill {
            let least = size.0.min(size.1);
            size = (size.0 / least, size.1 / least);
        }
        let (look, shown) = clip.animations.apply(look, into, clip.phase, clip.duration, size);
        Some(FrameSource {
            path: asset.path.clone(),
            time: placed.source_time(time),
            fill: clip.fit == FitMode::Fill,
            look,
            reversed: clip.reversed && !clip.frozen,
            clip_time: effect_time(&clip.effects, into + clip.phase),
            effects: clip.effects.clone(),
            shown,
            background: clip.background,
        })
    }

    /// The transition from a main clip to the next, and how long it really
    /// is: never longer than either.
    fn transition_between(&self, from: &Clip, to: &Clip) -> Option<(&Transition, f64)> {
        let transition = self.transitions.get(&from.id)?;
        Some((transition, transition.duration.min(from.duration).min(to.duration)))
    }

    /// What to show at timeline `time`. A transition holds the outgoing
    /// clip's last frame and the incoming clip's first frame past the cut,
    /// so it never needs media beyond the clips' edges.
    pub fn frame_plan(&self, time: f64) -> FramePlan {
        if self.main.hidden {
            return FramePlan::Black;
        }
        let placed: Vec<PlacedClip> = self.placed().collect();
        for pair in placed.windows(2) {
            let (from, to) = (&pair[0], &pair[1]);
            let Some((transition, duration)) = self.transition_between(from.clip, to.clip) else {
                continue;
            };
            let cut = to.start;
            let begin = cut - duration / 2.0;
            if duration > 0.0 && time >= begin && time < cut + duration / 2.0 {
                return FramePlan::Blend {
                    // Just inside the outgoing clip: its last frame, never the
                    // frame at the cut itself, which belongs to what was cut away.
                    from: self.frame_source(from, time.min(cut - HOLD_BEFORE_CUT)),
                    to: self.frame_source(to, time.max(cut)),
                    kind: transition.kind,
                    progress: ((time - begin) / duration) as f32,
                };
            }
        }
        match self.clip_at(time) {
            Some(placed) => self
                .frame_source(&placed, time)
                .map_or(FramePlan::Black, FramePlan::Single),
            None => FramePlan::Black,
        }
    }

    pub fn lanes(&self) -> &[Lane] {
        &self.lanes
    }

    /// Lane and index of a lane clip.
    fn lane_position(&self, id: ClipId) -> Option<(usize, usize)> {
        self.lanes.iter().enumerate().find_map(|(lane, l)| {
            l.clips.iter().position(|clip| clip.id == id).map(|index| (lane, index))
        })
    }

    pub fn lane_clip(&self, id: ClipId) -> Option<(&Lane, &LaneClip)> {
        let (lane, index) = self.lane_position(id)?;
        Some((&self.lanes[lane], &self.lanes[lane].clips[index]))
    }

    /// The first lane of `kind` with room for `duration` at `start`, or a
    /// new one on top. `sounds` asks for a lane that sounds this way.
    fn free_lane(&mut self, kind: LaneKind, start: f64, duration: f64, sounds: Option<LaneSound>) -> usize {
        let end = start + duration;
        let free = |lane: &Lane| {
            lane.kind == kind
                && !lane.locked
                && !lane.hidden
                && sounds.is_none_or(|sounds| sounds == lane.sounds())
                && lane
                    .clips
                    .iter()
                    .all(|clip| clip.end() <= start + 1e-9 || clip.start >= end - 1e-9)
        };
        if let Some(lane) = self.lanes.iter().position(free) {
            return lane;
        }
        let id = self.next_id();
        let (muted, duck, volume) = sounds.unwrap_or((false, false, 1.0));
        self.lanes.push(Lane {
            id,
            kind,
            muted,
            duck,
            hidden: false,
            locked: false,
            name: String::new(),
            volume,
            clips: Vec::new(),
        });
        self.lanes.len() - 1
    }

    /// Puts a whole media file on a lane of `kind` at `start`: the first
    /// lane where it fits, or a new one on top. Selects it.
    pub fn add_to_lane(&mut self, kind: LaneKind, media: MediaId, start: f64) -> Option<ClipId> {
        let duration = self.asset(media)?.info.duration;
        if duration <= 0.0 {
            return None;
        }
        let start = start.max(0.0);
        let lane = self.free_lane(kind, start, duration, None);
        let id = self.next_id();
        let clips = &mut self.lanes[lane].clips;
        clips.push(LaneClip::new(id, media, start, duration));
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.select(Some(id));
        Some(id)
    }

    /// The room a lane clip has: from the previous clip's end to the next
    /// clip's start.
    fn room(&self, lane: usize, index: usize) -> (f64, f64) {
        let clips = &self.lanes[lane].clips;
        let before = if index > 0 { clips[index - 1].end() } else { 0.0 };
        let after = clips.get(index + 1).map_or(f64::INFINITY, |clip| clip.start);
        (before, after)
    }

    /// Moves a lane clip to start at `start`, stopping at its neighbors.
    pub fn move_lane_clip(&mut self, id: ClipId, start: f64) {
        let Some((lane, index)) = self.unlocked_position(id) else {
            return;
        };
        let (before, after) = self.room(lane, index);
        let clip = &mut self.lanes[lane].clips[index];
        let latest = (after - clip.duration).max(before);
        clip.start = start.clamp(before, latest);
    }

    /// Moves one edge of a lane clip, within its media and its neighbors.
    pub fn trim_lane_clip(&mut self, id: ClipId, edge: Edge, delta: f64) {
        let Some((lane, index)) = self.unlocked_position(id) else {
            return;
        };
        let (before, after) = self.room(lane, index);
        let still = self.is_still(self.lanes[lane].clips[index].media);
        let held = self.is_held(id);
        let length = (!held).then(|| self.source_length(self.lanes[lane].clips[index].media));
        let clip = &mut self.lanes[lane].clips[index];
        let mut span = Span {
            source_start: clip.source_start,
            duration: clip.duration,
            speed: clip.speed,
            reversed: clip.reversed,
        };
        let grow = match edge {
            Edge::Start => (-delta).min(clip.start - before),
            Edge::End => delta.min(after - clip.end()),
        };
        let grown = span.extend(edge, grow, length);
        (clip.source_start, clip.duration) = (span.source_start, span.duration);
        if still {
            clip.source_start = 0.0;
        }
        if edge == Edge::Start {
            clip.start -= grown;
            clip.keyframes.retime(|time| time + grown);
            if let Some(sound) = &mut clip.own_sound {
                sound.grow_start(grown, clip.speed);
            }
        }
        clip.fade_in = clip.fade_in.min(clip.duration / 2.0);
        clip.fade_out = clip.fade_out.min(clip.duration / 2.0);
    }

    /// Splits the lane clip `id` at `time`. Returns the new right half.
    pub fn split_lane_clip(&mut self, id: ClipId, time: f64) -> Option<ClipId> {
        let (lane, index) = self.unlocked_position(id)?;
        let clip = self.lanes[lane].clips[index].clone();
        let offset = time - clip.start;
        if offset <= MIN_CLIP || offset >= clip.duration - MIN_CLIP {
            return None;
        }
        let right_id = self.next_id();
        let rest = clip.duration - offset;
        let sound = own_sound::cut(clip.own_sound, clip.duration, clip.speed, offset);
        let clips = &mut self.lanes[lane].clips;
        let left = &mut clips[index];
        left.own_sound = sound.left;
        left.duration = offset;
        left.fade_out = if sound.over { clip.fade_out.min(offset / 2.0) } else { 0.0 };
        left.fade_in = clip.fade_in.min(offset / 2.0);
        left.animations.exit = None;
        settle_cut(&mut left.keyframes, offset, &mut left.look, &mut left.volume, left.own_sound.is_some());
        if clip.reversed && !clip.frozen {
            left.source_start += rest * clip.speed;
        }
        let mut right = LaneClip {
            id: right_id,
            start: clip.start + offset,
            source_start: match (clip.frozen, clip.reversed) {
                (false, false) => clip.source_start + offset * clip.speed,
                _ => clip.source_start,
            },
            duration: rest,
            own_sound: sound.right,
            fade_in: if sound.ahead { clip.fade_in.min(rest / 2.0) } else { 0.0 },
            fade_out: clip.fade_out.min(rest / 2.0),
            animations: Animations { enter: None, ..clip.animations },
            phase: clip.phase + offset,
            ..clip
        };
        right.keyframes.retime(|time| time - offset);
        settle_cut(&mut right.keyframes, rest, &mut right.look, &mut right.volume, right.own_sound.is_some());
        clips.insert(index + 1, right);
        self.select(Some(right_id));
        Some(right_id)
    }

    /// The lane clip under `time` that is selected, if any.
    pub fn selected_lane_clip_at(&self, time: f64) -> Option<ClipId> {
        let (_, clip) = self.lane_clip(self.selected()?)?;
        (clip.start < time && time < clip.end()).then_some(clip.id)
    }

    /// The speed and fades of any clip: (speed, fade in, fade out, length).
    pub fn timing(&self, id: ClipId) -> Option<(f64, f64, f64, f64)> {
        let (piece, heard) = (self.piece(id)?, self.heard(id));
        let fade = |fade: f64| heard.map_or(fade, |heard| heard.fade(fade));
        Some((piece.speed, fade(piece.fade_in), fade(piece.fade_out), piece.duration))
    }

    /// Changes a clip's speed, keeping the same stretch of media: it gets
    /// shorter when faster. On a lane it stops at the next clip.
    pub fn set_speed(&mut self, id: ClipId, speed: f64) {
        if self.is_held(id) || self.is_locked(id) {
            return;
        }
        let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        if let Some((lane, index)) = self.lane_position(id) {
            let (_, after) = self.room(lane, index);
            let clip = &mut self.lanes[lane].clips[index];
            let span = clip.duration * clip.speed;
            retime_for_speed(&mut clip.keyframes, clip.speed / speed, clip.own_sound.is_some());
            clip.speed = speed;
            clip.duration = (span / speed).min(after - clip.start).max(MIN_TRIM);
            if clip.reversed {
                // It goes on starting with the same picture.
                clip.source_start = (clip.source_start + span - clip.duration * speed).max(0.0);
            }
            clip.fade_in = clip.fade_in.min(clip.duration / 2.0);
            clip.fade_out = clip.fade_out.min(clip.duration / 2.0);
        } else if let Some(clip) = self.clips.iter_mut().find(|c| c.id == id) {
            let span = clip.duration * clip.speed;
            retime_for_speed(&mut clip.keyframes, clip.speed / speed, clip.own_sound.is_some());
            clip.speed = speed;
            clip.duration = (span / speed).max(MIN_TRIM);
            clip.fade_in = clip.fade_in.min(clip.duration / 2.0);
            clip.fade_out = clip.fade_out.min(clip.duration / 2.0);
        }
    }

    pub fn set_lane_duck(&mut self, lane: LaneId, duck: bool) {
        if let Some(lane) = self.lanes.iter_mut().find(|l| l.id == lane) {
            lane.duck = duck;
        }
    }

    /// One level for the whole clip, in place of any volume keyframes
    /// (`set_volume_at` edits those).
    pub fn set_volume(&mut self, id: ClipId, volume: f32) {
        if let Some(clip) = self.settings(id) {
            *clip.volume = volume.clamp(0.0, MAX_VOLUME);
            clip.keyframes.volume = Default::default();
        }
    }

    pub fn sound(&self, id: ClipId) -> Option<Sound> {
        self.lane_clip(id)
            .map(|(_, clip)| clip.sound)
            .or_else(|| self.clips.iter().find(|clip| clip.id == id).map(|clip| clip.sound))
    }

    pub fn set_sound(&mut self, id: ClipId, sound: Sound) {
        if self.is_locked(id) {
            return;
        }
        let sound = sound.clamped();
        if let Some((lane, index)) = self.lane_position(id) {
            self.lanes[lane].clips[index].sound = sound;
        } else if let Some(clip) = self.clips.iter_mut().find(|clip| clip.id == id) {
            clip.sound = sound;
        }
    }

    pub fn set_overlay_layout(&mut self, id: ClipId, scale: f32, position: (f32, f32)) {
        if let Some((lane, index)) = self.unlocked_position(id) {
            let clip = &mut self.lanes[lane].clips[index];
            clip.scale = scale.clamp(0.1, 1.0);
            clip.position = (position.0.clamp(0.0, 1.0), position.1.clamp(0.0, 1.0));
        }
    }

    pub fn toggle_lane_mute(&mut self, lane: LaneId) {
        if let Some(lane) = self.lanes.iter_mut().find(|l| l.id == lane) {
            lane.muted = !lane.muted;
        }
    }

    /// Pictures from video lanes at `time`, bottom lane first.
    pub fn overlays(&self, time: f64) -> Vec<Overlay> {
        self.lanes
            .iter()
            .filter(|lane| lane.kind == LaneKind::Video && !lane.hidden)
            .filter_map(|lane| {
                let clip = lane.clips.iter().find(|clip| clip.start <= time && time < clip.end())?;
                let asset = self.asset(clip.media)?;
                asset.info.video?;
                let into = time - clip.start;
                let look = clip.keyframes.look_at(clip.look, into);
                let size = self.fitted(clip.media, &look).unwrap_or((1.0, 1.0));
                let size = (size.0 * clip.scale, size.1 * clip.scale);
                let (look, shown) = clip.animations.apply(look, into, clip.phase, clip.duration, size);
                Some(Overlay {
                    source: FrameSource {
                        path: asset.path.clone(),
                        time: clip.source_time(time),
                        fill: false,
                        look,
                        reversed: clip.reversed && !clip.frozen,
                        clip_time: effect_time(&clip.effects, into + clip.phase),
                        effects: clip.effects.clone(),
                        shown,
                        background: Background::Black,
                    },
                    scale: clip.scale,
                    position: clip.position,
                })
            })
            .collect()
    }

    /// Whether any clip has its background removed.
    pub(crate) fn cuts_out(&self) -> bool {
        let mut lanes = self.lanes.iter().flat_map(|lane| &lane.clips);
        self.clips.iter().any(|clip| clip.look.cutout.is_some()) || lanes.any(|clip| clip.look.cutout.is_some())
    }

    /// Whether a clip that shows between two moments has its background
    /// removed with the fine model.
    pub(crate) fn cuts_out_finely(&self, start: f64, end: f64) -> bool {
        self.cuts_out_between(start, end, |cutout| cutout.quality == Quality::Fine)
    }

    /// Whether a clip that shows between two moments has its background
    /// removed in such a way.
    pub(crate) fn cuts_out_between(&self, start: f64, end: f64, way: impl Fn(&Cutout) -> bool) -> bool {
        // A single picture is the one at the start.
        let shows = |from: f64, to: f64| (from < end || from <= start) && to >= start;
        let clips = self.pictures();
        clips.iter().any(|clip| clip.look.cutout.as_ref().is_some_and(&way) && shows(clip.from, clip.to))
    }

    /// The videos that show between two moments: from when, until when, and
    /// how many different pictures a second they have there.
    pub(crate) fn video_rates(&self, start: f64, end: f64) -> Vec<(f64, f64, f64)> {
        let clips = self.pictures().into_iter().filter(|clip| clip.from <= end && clip.to >= start);
        let rate = |clip: Showing| {
            let info = &self.asset(clip.media)?.info;
            let video = info.video.filter(|_| !info.still)?;
            Some((clip.from, clip.to, video.frame_rate * clip.speed))
        };
        clips.filter_map(rate).collect()
    }

    /// The clips with a place in the picture.
    fn pictures(&self) -> Vec<Showing<'_>> {
        let placed: Vec<PlacedClip> = self.placed().filter(|_| !self.main.hidden).collect();
        // A transition shows both clips on either side of the cut.
        let beyond = |pair: Option<&[PlacedClip]>| {
            let transition = pair.and_then(|pair| self.transition_between(pair[0].clip, pair[1].clip));
            transition.map_or(0.0, |(_, duration)| duration / 2.0)
        };
        let main = placed.iter().enumerate().map(|(n, placed_clip)| {
            let before = beyond(n.checked_sub(1).and_then(|before| placed.get(before..=n)));
            let after = beyond(placed.get(n..n + 2));
            let clip = placed_clip.clip;
            Showing {
                from: placed_clip.start - before,
                to: placed_clip.end() + after,
                look: &clip.look,
                media: clip.media,
                speed: if clip.frozen { 0.0 } else { clip.speed },
            }
        });
        let lanes = self.lanes.iter().filter(|lane| lane.kind == LaneKind::Video && !lane.hidden);
        let lanes = lanes.flat_map(|lane| &lane.clips).map(|clip| Showing {
            from: clip.start,
            to: clip.end(),
            look: &clip.look,
            media: clip.media,
            speed: if clip.frozen { 0.0 } else { clip.speed },
        });
        main.chain(lanes).collect()
    }

    /// The sound of `source` for transcription. A chosen track or clip is
    /// heard at full volume even if muted, since it was picked on purpose;
    /// `All` is the mix as it plays. `None` when it has no sound.
    pub fn transcription_plan(&self, source: CaptionSource) -> Option<TranscriptionPlan> {
        let pieces: Vec<Piece> = match source {
            CaptionSource::All => {
                let end = self.duration();
                let sources = self.mix(0.0, true);
                return sources
                    .iter()
                    .any(|source| source.has_audio)
                    .then_some(TranscriptionPlan { sources, start: 0.0, end });
            }
            CaptionSource::Main => self.placed().map(|p| Piece::main(&p)).collect(),
            CaptionSource::Lane(lane) => {
                let lane = self.lanes.iter().find(|l| l.id == lane)?;
                lane.clips.iter().map(|c| Piece::lane(c, lane)).collect()
            }
            CaptionSource::Clip(id) => vec![self.piece(id)?],
        };
        let start = pieces.iter().map(|p| p.start).fold(f64::INFINITY, f64::min);
        let end = pieces.iter().map(|p| p.start + p.duration).fold(0.0, f64::max);
        let sources: Vec<AudioSource> = pieces
            .into_iter()
            .flat_map(|piece| {
                // Heard plainly: no fades, ducking or volume.
                let piece = Piece {
                    volume: 1.0,
                    level: 1.0,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    duck: false,
                    volume_keys: Default::default(),
                    ..piece
                };
                self.sources(&piece, start, true)
            })
            .collect();
        sources
            .iter()
            .any(|source| source.has_audio)
            .then_some(TranscriptionPlan { sources, start, end })
    }

    /// `piece` as sounds to mix from timeline `time` on: what is heard of
    /// it, then silence for as long as the clip outlasts that. Nothing if it
    /// is over by then. `heard` ignores the volume when deciding if it has
    /// sound (transcription listens to muted clips).
    fn sources(&self, piece: &Piece, time: f64, heard: bool) -> Vec<AudioSource> {
        let end = piece.start + piece.duration;
        let Some(asset) = self.asset(piece.media).filter(|_| end > time) else {
            return Vec::new();
        };
        let level = piece.level * piece.master;
        let mut volume_keys = piece.volume_keys.clone();
        volume_keys.map(|volume| volume * level);
        let volume = piece.volume * level;
        let audible = match volume_keys.keys() {
            [] => volume > 0.0,
            keys => keys.iter().any(|key| key.value > 0.0),
        };
        // A timeline stretch of the clip, from `start` on.
        let placed = |start: f64, stretch: Heard, has_audio: bool, volume_keys: Curve<f32>| {
            let skip = (time - start).max(0.0);
            // Backwards, what is first heard is the end of its stretch.
            let into = if stretch.reversed { stretch.duration - skip } else { skip };
            (stretch.duration > skip).then(|| AudioSource {
                path: asset.path.clone(),
                has_audio,
                start: (start - time).max(0.0),
                source_start: stretch.source_start + into * stretch.speed,
                duration: stretch.duration - skip,
                volume,
                volume_keys,
                master: piece.master,
                speed: stretch.speed,
                reversed: stretch.reversed,
                fade_in: stretch.fade(piece.fade_in),
                fade_out: stretch.fade(piece.fade_out),
                clip_offset: skip,
                clip_length: stretch.duration,
                duck: piece.duck,
                sound: piece.sound,
            })
        };
        let stretch = Heard::new(piece, asset.info.duration);
        let has_audio = asset.info.has_audio && !piece.silent && (heard || audible);
        let sound = stretch.and_then(|stretch| {
            // Fades and keyframes are timed from where the sound starts.
            volume_keys.retime(|at| at - stretch.offset);
            placed(piece.start + stretch.offset, stretch, has_audio, volume_keys)
        });
        let over = stretch.map_or(0.0, |stretch| stretch.end());
        let silent = stretch.is_none_or(|stretch| stretch.ends_before(piece.duration)).then(|| {
            let rest = Heard { offset: over, duration: piece.duration - over, source_start: 0.0, speed: 1.0, reversed: false };
            placed(piece.start + over, rest, false, Curve::default())
        });
        sound.into_iter().chain(silent.flatten()).collect()
    }

    /// Every sound to mix from timeline `time` on: the main track, then
    /// the lanes. Starts are measured from `time`.
    pub fn audio_plan(&self, time: f64) -> Vec<AudioSource> {
        self.mix(time, false)
    }

    /// `audio_plan`, or with `plain` the same at full track and master
    /// volume: a level set by ear mustn't hide words from transcription.
    fn mix(&self, time: f64, plain: bool) -> Vec<AudioSource> {
        let master = if plain { 1.0 } else { self.master_volume };
        let level = |volume: f32| if plain && volume > 0.0 { 1.0 } else { volume };
        let quiet = self.main.hidden || self.main.muted;
        let main = self.placed().map(|placed| {
            let piece = Piece::main(&placed);
            Piece { silent: piece.silent || quiet, level: level(self.main.volume), ..piece }
        });
        let lanes = self
            .lanes
            .iter()
            .filter(|lane| !lane.muted && !lane.hidden)
            .flat_map(|lane| {
                let level = level(lane.volume);
                lane.clips.iter().map(move |clip| Piece { level, ..Piece::lane(clip, lane) })
            });
        main.chain(lanes)
            .map(|piece| Piece { master, ..piece })
            .collect::<Vec<_>>()
            .iter()
            .flat_map(|piece| self.sources(piece, time, false))
            .collect()
    }
}

/// Keeps keyframes on the pictures they were put on as the speed changes;
/// those of the volume stay where they are with a sound that does.
fn retime_for_speed(keyframes: &mut Keyframes, by: f64, own_sound: bool) {
    let volume = own_sound.then(|| keyframes.volume.clone());
    keyframes.retime(|time| time * by);
    if let Some(volume) = volume {
        keyframes.volume = volume;
    }
}

/// Drops the keyframes a cut left out of reach. Those of the volume stay
/// with a sound of its own pace: they are needed again if it goes back to
/// the picture's.
fn settle_cut(keyframes: &mut Keyframes, duration: f64, look: &mut Look, volume: &mut f32, own_sound: bool) {
    let kept = own_sound.then(|| std::mem::take(&mut keyframes.volume));
    keyframes.settle(duration, look, volume);
    if let Some(kept) = kept {
        keyframes.volume = kept;
    }
}

/// The time effects see: only when they need it, so a held picture stays
/// the same picture.
fn effect_time(effects: &[Effect], into: f64) -> f64 {
    if effects.iter().any(|effect| effect.kind.moves()) { into } else { 0.0 }
}

/// A clip's sound, wherever it sits.
struct Piece {
    media: MediaId,
    start: f64,
    source_start: f64,
    duration: f64,
    volume: f32,
    speed: f64,
    fade_in: f64,
    fade_out: f64,
    duck: bool,
    sound: Sound,
    reversed: bool,
    own_sound: Option<OwnSound>,
    volume_keys: Curve<f32>,
    /// The volume of its track, and of everything.
    level: f32,
    master: f32,
    /// A freeze frame: it only keeps time.
    silent: bool,
}

impl Piece {
    fn main(placed: &PlacedClip) -> Self {
        let clip = placed.clip;
        Self {
            media: clip.media,
            start: placed.start,
            source_start: clip.source_start,
            duration: clip.duration,
            volume: clip.volume,
            speed: clip.speed,
            fade_in: clip.fade_in,
            fade_out: clip.fade_out,
            duck: false,
            sound: clip.sound,
            reversed: clip.reversed,
            own_sound: clip.own_sound,
            volume_keys: clip.keyframes.volume.clone(),
            level: 1.0,
            master: 1.0,
            silent: clip.frozen,
        }
    }

    fn lane(clip: &LaneClip, lane: &Lane) -> Self {
        Self {
            media: clip.media,
            start: clip.start,
            source_start: clip.source_start,
            duration: clip.duration,
            volume: clip.volume,
            speed: clip.speed,
            fade_in: clip.fade_in,
            fade_out: clip.fade_out,
            duck: lane.duck,
            sound: clip.sound,
            reversed: clip.reversed,
            own_sound: clip.own_sound,
            volume_keys: clip.keyframes.volume.clone(),
            level: 1.0,
            master: 1.0,
            silent: clip.frozen,
        }
    }
}

/// One sound to mix: a stretch of a file placed in time.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSource {
    pub path: PathBuf,
    /// False for a clip without sound (or muted): it only keeps time.
    pub has_audio: bool,
    /// Seconds from the start of playback.
    pub start: f64,
    /// Where in the file it begins; reversed, it goes back from there.
    pub source_start: f64,
    /// Timeline seconds it plays for, from `start`.
    pub duration: f64,
    /// With the track's volume and the master volume in it, like the
    /// keyframes that stand in for it where there are some (timed from the
    /// clip's start).
    pub volume: f32,
    pub volume_keys: Curve<f32>,
    /// The master volume alone, the same for every source.
    pub master: f32,
    /// Media seconds per timeline second.
    pub speed: f64,
    pub reversed: bool,
    /// Fades, in timeline seconds, measured on the whole clip.
    pub fade_in: f64,
    pub fade_out: f64,
    /// How far into its clip this source begins (playback started midway),
    /// and the clip's whole length: where the fades fall.
    pub clip_offset: f64,
    pub clip_length: f64,
    /// Lowered while the other sources have sound.
    pub duck: bool,
    pub sound: Sound,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(duration: f64) -> media::MediaInfo {
        media::MediaInfo {
            duration,
            video: None,
            has_audio: true,
            still: false,
        }
    }

    fn track() -> (VideoTrack, MediaId, MediaId) {
        let mut track = VideoTrack::default();
        let a = track.add_media("a.mp4".into(), info(10.0));
        let b = track.add_media("b.mp4".into(), info(4.0));
        track.append(a);
        track.append(b);
        (track, a, b)
    }

    #[test]
    fn clips_sit_end_to_end() {
        let (track, _, b) = track();
        assert_eq!(track.duration(), 14.0);
        let at = track.clip_at(12.0).unwrap();
        assert_eq!(at.clip.media, b);
        assert_eq!(at.start, 10.0);
        assert_eq!(at.source_time(12.0), 2.0);
        assert!(track.clip_at(14.0).is_none());
    }

    #[test]
    fn split_keeps_the_picture_in_place() {
        let (mut track, a, _) = track();
        let right = track.split_at(3.0).unwrap();
        assert_eq!(track.duration(), 14.0);
        let placed: Vec<_> = track.placed().map(|p| (p.start, p.clip.duration)).collect();
        assert_eq!(placed, [(0.0, 3.0), (3.0, 7.0), (10.0, 4.0)]);
        let at = track.clip_at(5.0).unwrap();
        assert_eq!((at.clip.id, at.clip.media), (right, a));
        assert_eq!(at.source_time(5.0), 5.0);
        // Too close to an edge.
        assert!(track.split_at(3.01).is_none());
    }

    #[test]
    fn delete_ripples_later_clips_back() {
        let (mut track, _, b) = track();
        track.split_at(3.0);
        assert!(track.delete_selected());
        assert_eq!(track.duration(), 7.0);
        assert_eq!(track.clip_at(4.0).unwrap().clip.media, b);
        assert!(!track.delete_selected());
    }

    #[test]
    fn audio_plan_starts_mid_clip() {
        let (track, _, _) = track();
        let plan = track.audio_plan(8.0);
        assert_eq!(plan.len(), 2);
        assert_eq!((plan[0].start, plan[0].source_start, plan[0].duration), (0.0, 8.0, 2.0));
        assert_eq!((plan[1].start, plan[1].source_start, plan[1].duration), (2.0, 0.0, 4.0));
    }

    #[test]
    fn reorder_by_dropping() {
        let (mut track, a, b) = track();
        let clip_b = track.clip_at(12.0).unwrap().clip.id;
        // Drop b near the start: it goes first.
        let index = track.drop_index(clip_b, 0.5);
        assert_eq!(index, 0);
        track.move_clip(clip_b, index);
        let order: Vec<_> = track.placed().map(|p| p.clip.media).collect();
        assert_eq!(order, [b, a]);
        assert_eq!(track.duration(), 14.0);
    }

    #[test]
    fn trimming_stays_inside_the_media() {
        let (mut track, _, _) = track();
        let first = track.clip_at(0.0).unwrap().clip.id;
        track.trim(first, Edge::Start, 2.0);
        let clip = track.clip_at(0.0).unwrap().clip.clone();
        assert_eq!((clip.source_start, clip.duration), (2.0, 8.0));
        track.trim(first, Edge::Start, -5.0);
        let clip = track.clip_at(0.0).unwrap().clip.clone();
        assert_eq!((clip.source_start, clip.duration), (0.0, 10.0));
        track.trim(first, Edge::End, 5.0);
        assert_eq!(track.clip_at(0.0).unwrap().clip.duration, 10.0);
        track.trim(first, Edge::End, -100.0);
        assert!((track.clip_at(0.0).unwrap().clip.duration - MIN_TRIM).abs() < 1e-9);
    }

    fn with_video(duration: f64) -> media::MediaInfo {
        media::MediaInfo {
            duration,
            video: Some(media::VideoInfo {
                width: 640,
                height: 360,
                frame_rate: 30.0,
            }),
            has_audio: false,
            still: false,
        }
    }

    #[test]
    fn transitions_blend_across_the_cut() {
        let mut track = VideoTrack::default();
        let a = track.add_media("a.mp4".into(), with_video(4.0));
        let b = track.add_media("b.mp4".into(), with_video(4.0));
        let first = track.append(a).unwrap();
        track.append(b);
        assert!(matches!(track.frame_plan(3.9), FramePlan::Single(_)));
        track.set_transition(
            first,
            Some(Transition {
                kind: TransitionKind::Dissolve,
                duration: 1.0,
            }),
        );
        assert_eq!(track.duration(), 8.0, "transitions don't change the length");

        let FramePlan::Blend { from, to, progress, .. } = track.frame_plan(3.75) else {
            panic!("expected a blend");
        };
        assert!((progress - 0.25).abs() < 1e-6);
        let (from, to) = (from.unwrap(), to.unwrap());
        assert_eq!((from.path.to_str(), to.path.to_str()), (Some("a.mp4"), Some("b.mp4")));
        assert!((from.time - 3.75).abs() < 1e-9);
        assert_eq!(to.time, 0.0, "the incoming clip holds its first frame");

        let FramePlan::Blend { from, to, progress, .. } = track.frame_plan(4.25) else {
            panic!("expected a blend");
        };
        assert!((progress - 0.75).abs() < 1e-6);
        let held = from.unwrap().time;
        assert!(held > 3.99 && held <= 4.0 - HOLD_BEFORE_CUT, "the outgoing clip holds its last frame: {held}");
        assert!((to.unwrap().time - 0.25).abs() < 1e-9);
        assert!(matches!(track.frame_plan(4.6), FramePlan::Single(_)));

        // The last clip's transition has nothing to lead into.
        let last = track.clip_at(5.0).unwrap().clip.id;
        track.set_transition(last, Some(Transition { kind: TransitionKind::WipeLeft, duration: 1.0 }));
        assert!(track.transition_after(last).is_none());
    }

    #[test]
    fn split_moves_the_transition_to_the_right_half() {
        let mut track = VideoTrack::default();
        let a = track.add_media("a.mp4".into(), with_video(4.0));
        let b = track.add_media("b.mp4".into(), with_video(4.0));
        let first = track.append(a).unwrap();
        track.append(b);
        let fade = Transition { kind: TransitionKind::FadeBlack, duration: 0.5 };
        track.set_transition(first, Some(fade));
        let right = track.split_at(2.0).unwrap();
        assert_eq!(track.transition_after(first), None);
        assert_eq!(track.transition_after(right), Some(fade));
    }

    #[test]
    fn overlapping_adds_open_new_lanes() {
        let (mut track, a, b) = track();
        let music = track.add_to_lane(LaneKind::Audio, b, 1.0).unwrap();
        let second = track.add_to_lane(LaneKind::Audio, b, 6.0).unwrap();
        assert_eq!(track.lanes().len(), 1, "6..10 fits after 1..5 on the same lane");
        track.add_to_lane(LaneKind::Audio, a, 2.0).unwrap();
        assert_eq!(track.lanes().len(), 2, "an overlap opens a new lane");
        track.add_to_lane(LaneKind::Video, b, 0.0).unwrap();
        assert_eq!(track.lanes().len(), 3, "kinds don't share lanes");
        assert_eq!(track.duration(), 14.0);
        let _ = (music, second);
    }

    #[test]
    fn lane_clips_stop_at_their_neighbors() {
        let (mut track, _, b) = track();
        let first = track.add_to_lane(LaneKind::Audio, b, 0.0).unwrap();
        let second = track.add_to_lane(LaneKind::Audio, b, 10.0).unwrap();
        track.move_lane_clip(first, 8.0);
        assert_eq!(track.lane_clip(first).unwrap().1.start, 6.0, "stops against the next clip");
        track.move_lane_clip(second, 0.0);
        assert_eq!(track.lane_clip(second).unwrap().1.start, 10.0, "stops against the previous clip");
        track.trim_lane_clip(second, Edge::End, 10.0);
        assert_eq!(track.lane_clip(second).unwrap().1.duration, 4.0, "within its media");
        track.trim_lane_clip(second, Edge::Start, -10.0);
        let (_, clip) = track.lane_clip(second).unwrap();
        assert_eq!((clip.start, clip.source_start), (10.0, 0.0), "the media has nothing before 0");
        let right = track.split_lane_clip(second, 12.0).unwrap();
        assert_eq!(track.lane_clip(right).unwrap().1.source_start, 2.0);
        track.select(Some(right));
        track.delete_selected();
        assert!(track.lane_clip(right).is_none());
    }

    #[test]
    fn audio_plan_mixes_every_track() {
        let (mut track, _, b) = track();
        let music = track.add_to_lane(LaneKind::Audio, b, 3.0).unwrap();
        track.set_volume(music, 0.3);
        let plan = track.audio_plan(4.0);
        let lane = plan.iter().find(|s| (s.volume - 0.3).abs() < 1e-6).unwrap();
        assert_eq!((lane.start, lane.source_start, lane.duration), (0.0, 1.0, 3.0));
        let lane_id = track.lanes()[0].id;
        track.toggle_lane_mute(lane_id);
        assert!(track.audio_plan(4.0).iter().all(|s| (s.volume - 0.3).abs() > 1e-6));
    }

    #[test]
    fn overlays_come_from_video_lanes() {
        let mut track = VideoTrack::default();
        let a = track.add_media("a.mp4".into(), with_video(4.0));
        track.append(a);
        let pip = track.add_to_lane(LaneKind::Video, a, 1.0).unwrap();
        track.set_overlay_layout(pip, 0.4, (0.8, 0.2));
        assert!(track.overlays(0.5).is_empty());
        let overlays = track.overlays(2.0);
        assert_eq!(overlays.len(), 1);
        assert_eq!((overlays[0].scale, overlays[0].position), (0.4, (0.8, 0.2)));
        assert_eq!(overlays[0].source.time, 1.0);
    }

    #[test]
    fn transcription_can_listen_to_one_track_or_clip() {
        let (mut track, a, b) = track();
        let music = track.add_to_lane(LaneKind::Audio, b, 3.0).unwrap();
        let lane = track.lanes()[0].id;
        track.set_volume(music, 0.2);
        track.toggle_lane_mute(lane);

        // All: what you hear, so the muted lane is left out.
        let all = track.transcription_plan(CaptionSource::All).unwrap();
        assert_eq!((all.start, all.end, all.sources.len()), (0.0, 14.0, 2));

        // One lane: heard at full volume despite the mute, timed from its start.
        let plan = track.transcription_plan(CaptionSource::Lane(lane)).unwrap();
        assert_eq!((plan.start, plan.end), (3.0, 7.0));
        assert_eq!(plan.sources.len(), 1);
        assert_eq!((plan.sources[0].start, plan.sources[0].volume), (0.0, 1.0));

        // One main-track clip.
        let second = track.clip_at(12.0).unwrap().clip.id;
        let plan = track.transcription_plan(CaptionSource::Clip(second)).unwrap();
        assert_eq!((plan.start, plan.end), (10.0, 14.0));
        assert_eq!(plan.sources[0].source_start, 0.0);

        let main = track.transcription_plan(CaptionSource::Main).unwrap();
        assert_eq!((main.start, main.end, main.sources.len()), (0.0, 14.0, 2));
        assert!(track.transcription_plan(CaptionSource::Lane(9999)).is_none());
        let _ = a;
    }

    #[test]
    fn the_format_sets_the_frame() {
        let mut track = VideoTrack::default();
        let a = track.add_media("a.mp4".into(), with_video(4.0));
        let clip = track.append(a).unwrap();
        assert_eq!(track.output_size(), (640, 360), "original: the first clip's size");
        track.set_aspect(Aspect::Portrait9x16);
        assert_eq!(track.output_size(), (1080, 1920));
        track.set_fit(clip, FitMode::Fill);
        let FramePlan::Single(source) = track.frame_plan(1.0) else { panic!() };
        assert!(source.fill);
        // A split keeps how the halves fill the frame.
        let right = track.split_at(2.0).unwrap();
        let FramePlan::Single(source) = track.frame_plan(3.0) else { panic!() };
        assert!(source.fill);
        let _ = right;
    }

    #[test]
    fn speed_changes_length_but_not_the_media_used() {
        let (mut track, a, b) = track();
        let first = track.clip_at(0.0).unwrap().clip.id;
        track.set_speed(first, 2.0);
        assert_eq!(track.duration(), 5.0 + 4.0, "10 s of media at 2× takes 5 s");
        // Halfway through the clip is 5 s into the media.
        let at = track.clip_at(2.5).unwrap();
        assert_eq!((at.clip.media, at.source_time(2.5)), (a, 5.0));
        // Splitting keeps the media where it was.
        let right = track.split_at(2.5).unwrap();
        let right_clip = track.placed().find(|p| p.clip.id == right).unwrap();
        assert_eq!((right_clip.clip.source_start, right_clip.clip.speed), (5.0, 2.0));
        // Trimming can't reach past the media's end at this speed.
        track.trim(right, Edge::End, 100.0);
        let right_clip = track.placed().find(|p| p.clip.id == right).unwrap();
        assert_eq!(right_clip.clip.duration, 2.5);
        // Speed limits.
        track.set_speed(first, 100.0);
        assert_eq!(track.timing(first).unwrap().0, MAX_SPEED);
        let _ = b;
    }

    #[test]
    fn a_slower_lane_clip_stops_at_its_neighbor() {
        let (mut track, _, b) = track();
        let first = track.add_to_lane(LaneKind::Audio, b, 0.0).unwrap();
        track.add_to_lane(LaneKind::Audio, b, 6.0).unwrap();
        track.set_speed(first, 0.5); // would be 8 s, but the next starts at 6
        assert_eq!(track.lane_clip(first).unwrap().1.duration, 6.0);
    }

    #[test]
    fn fades_stay_within_the_clip_and_reach_the_mix() {
        let (mut track, _, _) = track();
        let first = track.clip_at(0.0).unwrap().clip.id;
        track.set_fades(first, 1.0, 20.0);
        let (_, fade_in, fade_out, _) = track.timing(first).unwrap();
        assert_eq!((fade_in, fade_out), (1.0, 5.0), "at most half the clip");
        // Starting playback mid-clip still knows where the fades fall.
        let plan = track.audio_plan(3.0);
        assert_eq!((plan[0].clip_offset, plan[0].clip_length, plan[0].fade_in), (3.0, 10.0, 1.0));
        // A split leaves the fade-in on the left and the fade-out on the right.
        let right = track.split_at(4.0).unwrap();
        assert_eq!(track.timing(first).unwrap().1..track.timing(first).unwrap().2, 1.0..0.0);
        assert_eq!(track.timing(right).unwrap().2, 3.0, "6 s right half: at most 3 s");
    }

    fn picture(still: bool) -> media::MediaInfo {
        media::MediaInfo {
            duration: 5.0,
            video: Some(media::VideoInfo { width: 160, height: 90, frame_rate: 25.0 }),
            has_audio: !still,
            still,
        }
    }

    #[test]
    fn photos_stretch_to_any_length() {
        let mut track = VideoTrack::default();
        let photo = track.add_media("logo.png".into(), picture(true));
        let main = track.append(photo).unwrap();
        track.trim(main, Edge::End, 55.0);
        assert_eq!(track.main_duration(), 60.0);
        track.trim(main, Edge::Start, -10.0);
        assert_eq!(track.main_duration(), 70.0);
        let over = track.add_to_lane(LaneKind::Video, photo, 20.0).unwrap();
        track.trim_lane_clip(over, Edge::Start, -8.0);
        let (_, clip) = track.lane_clip(over).unwrap();
        assert_eq!((clip.start, clip.duration, clip.source_start), (12.0, 13.0, 0.0));
        // Speed would only change its length behind the user's back.
        track.set_speed(over, 2.0);
        assert_eq!(track.lane_clip(over).unwrap().1.duration, 13.0);
        assert_eq!(track.frame_rate(), 30.0, "a photo sets no frame rate");
    }

    #[test]
    fn a_freeze_frame_holds_the_picture_in_silence() {
        let mut track = VideoTrack::default();
        let video = track.add_media("a.mp4".into(), picture(false));
        track.append(video);
        let frozen = track.freeze_at(2.0, 3.0).unwrap();
        assert_eq!(track.main_duration(), 8.0);
        let time_at = |t: f64| match track.frame_plan(t) {
            FramePlan::Single(source) => source.time,
            other => panic!("{other:?}"),
        };
        assert_eq!((time_at(1.0), time_at(2.5), time_at(4.9)), (1.0, 2.0, 2.0));
        assert!((time_at(6.0) - 3.0).abs() < 1e-9, "the rest plays on after it");
        let heard: Vec<bool> = track.audio_plan(0.0).iter().map(|s| s.has_audio).collect();
        assert_eq!(heard, [true, false, true]);
        assert_eq!(track.selected(), Some(frozen));
        // Splitting it keeps the same picture on both sides.
        track.split_at(3.0).unwrap();
        let FramePlan::Single(source) = track.frame_plan(4.0) else { panic!() };
        assert_eq!(source.time, 2.0);
    }

    #[test]
    fn freezing_at_an_edge_goes_beside_the_clip() {
        let mut track = VideoTrack::default();
        let video = track.add_media("a.mp4".into(), picture(false));
        let clip = track.append(video).unwrap();
        let first = track.freeze_at(0.0, 1.0).unwrap();
        assert_eq!((track.clip_index(first), track.clip_index(clip)), (Some(0), Some(1)));
        let last = track.freeze_at(5.99, 1.0).unwrap();
        assert_eq!(track.clip_index(last), Some(2));
        assert_eq!(track.main_duration(), 7.0);
    }

    #[test]
    fn copies_keep_their_settings() {
        let mut track = VideoTrack::default();
        let video = track.add_media("a.mp4".into(), picture(false));
        let first = track.append(video).unwrap();
        track.append(video);
        let look = Look { opacity: 0.5, ..Look::default() };
        track.set_look(first, look);
        track.set_speed(first, 2.0);
        track.select(Some(first));
        let copy = track.duplicate_selected().unwrap();
        assert_eq!(track.clip_index(copy), Some(1));
        assert_eq!(track.look(copy), Some(look));
        assert_eq!(track.main_duration(), 10.0);

        let over = track.add_to_lane(LaneKind::Video, video, 1.0).unwrap();
        let next = track.duplicate_selected().unwrap();
        assert_eq!(track.lane_clip(next).unwrap().1.start, 6.0);
        // Pasted over itself, it needs a lane of its own.
        track.select(Some(over));
        let copied = track.copy_selected().unwrap();
        track.paste(&copied, 2.0).unwrap();
        assert_eq!(track.lanes().len(), 2);
        // Media that is gone can't be pasted.
        assert!(VideoTrack::default().paste(&copied, 0.0).is_none());
    }

    #[test]
    fn a_copy_takes_over_the_transition() {
        let (mut track, ..) = track();
        let first = track.clip_at(0.0).unwrap().clip.id;
        let fade = Transition { kind: TransitionKind::Dissolve, duration: 0.5 };
        track.set_transition(first, Some(fade));
        track.select(Some(first));
        let copy = track.duplicate_selected().unwrap();
        assert_eq!(track.transition_after(first), None);
        assert_eq!(track.transition_after(copy), Some(fade));
    }

    #[test]
    fn detached_audio_keeps_off_lanes_that_sound_different() {
        let mut track = VideoTrack::default();
        let video = track.add_media("a.mp4".into(), picture(false));
        let clip = track.append(video).unwrap();
        let music = track.add_to_lane(LaneKind::Audio, video, 20.0).unwrap();
        let music = track.lane_clip(music).unwrap().0.id;
        track.set_lane_duck(music, true);
        let sound = track.detach_audio(clip).unwrap();
        let lane = track.lane_clip(sound).unwrap().0;
        assert!(lane.id != music && !lane.duck && !lane.muted);

        // From a muted overlay, it stays muted.
        let over = track.add_to_lane(LaneKind::Video, video, 40.0).unwrap();
        let id = track.lane_clip(over).unwrap().0.id;
        track.toggle_lane_mute(id);
        let sound = track.detach_audio(over).unwrap();
        assert!(track.lane_clip(sound).unwrap().0.muted);
    }

    #[test]
    fn projects_from_before_looks_still_load() {
        let mut track = VideoTrack::default();
        let video = track.add_media("a.mp4".into(), picture(false));
        track.append(video);
        track.add_to_lane(LaneKind::Video, video, 0.0);
        let mut json = serde_json::to_value(&track).unwrap();
        for clip in ["/clips/0", "/lanes/0/clips/0"] {
            let clip = json.pointer_mut(clip).unwrap().as_object_mut().unwrap();
            clip.remove("look");
            clip.remove("frozen");
        }
        json.pointer_mut("/media/0/info").unwrap().as_object_mut().unwrap().remove("still");
        let loaded: VideoTrack = serde_json::from_value(json).unwrap();
        assert!(loaded.content_eq(&track));
    }

    #[test]
    fn detached_audio_sounds_the_same() {
        let mut track = VideoTrack::default();
        let video = track.add_media("a.mp4".into(), picture(false));
        track.append(video);
        let clip = track.append(video).unwrap();
        track.trim(clip, Edge::Start, 1.0);
        track.set_speed(clip, 2.0);
        track.set_volume(clip, 0.7);
        track.set_fades(clip, 0.5, 0.25);
        let heard = |track: &VideoTrack| -> Vec<AudioSource> {
            let mut plan = track.audio_plan(0.0);
            plan.retain(|source| source.has_audio);
            plan
        };
        let before = heard(&track);
        let sound = track.detach_audio(clip).unwrap();
        assert_eq!(heard(&track), before);
        let (lane, placed) = track.lane_clip(sound).unwrap();
        assert_eq!((lane.kind, placed.start, placed.duration), (LaneKind::Audio, 5.0, 2.0));
        // Nothing left to take, from either.
        assert!(track.detach_audio(clip).is_none() && track.detach_audio(sound).is_none());
        // The video can go and the sound stays.
        track.select(Some(clip));
        track.delete_selected();
        assert!(track.lane_clip(sound).is_some());
    }
}
