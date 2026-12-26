//! The open project: media, the video and caption tracks, and playback.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{AppContext, Context, RenderImage, SharedString};

use crate::audio::AudioPlayer;
use crate::autocaption::{self, Language, Quality};
use crate::captions::{CaptionId, CaptionStyle, CaptionTrack, Edge, SelectMode};
use crate::history::{EditState, History};
use crate::frames::to_render_image;
use crate::look::Look;
use crate::video_track::{
    CaptionSource, ClipId, DEFAULT_TRANSITION, LaneId, LaneKind, MediaId, TrackId, Transition, TransitionKind,
    VideoTrack,
};

pub(crate) mod assistant;
mod clips;
mod cutout;
mod exporting;
mod library;
mod motion;
mod pauses;
mod recording;
mod selection;
mod sound;
mod texts;
mod ui;

pub(crate) use clips::DropPlace;
pub(crate) use pauses::{KEEP_OF_PAUSE, SHORTEST_PAUSE};
pub(crate) use recording::VoiceOver;
pub(crate) use selection::Marquee;
pub(crate) use ui::{BrowserTab, InspectorTab, MAX_TIMELINE_ZOOM, PreviewTool, UiState};

use selection::Clipboard;

/// Where imported videos go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ImportTarget {
    Main,
    Audio,
    /// Only to the media library.
    Library,
    /// Dropped on the timeline: the first one starts at this time.
    At(DropPlace, f64),
}

pub(crate) const FILE_IN_USE: &str = "This project uses that file: choose another name";

/// Which captions-like track an item belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextTrack {
    Captions,
    Texts,
}

/// Whether two paths lead to one file, also through symlinks and (except
/// on Windows) hard links.
fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |path: &Path| std::fs::metadata(path).ok().map(|file| (file.dev(), file.ino()));
        id(a).is_some_and(|a| id(b) == Some(a))
    }
    #[cfg(not(unix))]
    a.canonicalize().is_ok_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}

/// How long a freeze frame holds, at first.
const FREEZE_DURATION: f64 = 2.0;

/// Ready-made text styles in the Text tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextPreset {
    Plain,
    Title,
    Label,
}

impl TextPreset {
    fn style(self) -> (CaptionStyle, &'static str, (f32, f32)) {
        let base = CaptionStyle {
            background: false,
            ..CaptionStyle::default()
        };
        match self {
            Self::Plain => (base, "Text", (0.5, 0.5)),
            Self::Title => (
                CaptionStyle {
                    font_size: 64.0,
                    bold: true,
                    ..base
                },
                "Title",
                (0.5, 0.3),
            ),
            Self::Label => (
                CaptionStyle {
                    font_size: 26.0,
                    color: 0xFFD60A,
                    background: true,
                    ..base
                },
                "Label",
                (0.2, 0.15),
            ),
        }
    }
}

/// Waveform resolution: peaks per second of sound.
pub(crate) const PEAKS_PER_SECOND: u32 = 50;

pub(crate) struct Project {
    pub captions: CaptionTrack,
    /// Free-standing text items (titles, labels), placed anywhere.
    pub texts: CaptionTrack,
    pub video: VideoTrack,
    /// The cut whose transition is selected, by the clip before it.
    pub selected_transition: Option<ClipId>,
    /// Seconds.
    pub playhead: f64,
    pub thumbnails: HashMap<MediaId, Arc<RenderImage>>,
    /// Sound outlines for drawing waveforms, `PEAKS_PER_SECOND` per second.
    pub waveforms: HashMap<MediaId, Arc<Vec<f32>>>,
    /// Media whose sound couldn't be read: no outline will come.
    unheard: HashSet<MediaId>,
    /// The file each media item's pictures and sound outline were asked
    /// for: undo can give an id another file.
    previewed: HashMap<MediaId, PathBuf>,
    filmstrips: library::Filmstrips,
    pub status: Option<SharedString>,
    /// Bumped on every play and pause, so a stale playback loop stops.
    playback: u64,
    playing: bool,
    /// Timeline seconds per second while playing; negative goes back.
    rate: f64,
    /// How loud the left and right are right now, 0 to 1.
    pub levels: (f32, f32),
    audio: AudioPlayer,
    /// Bumped on every change of sound, so only the last of a drag restarts
    /// the playback.
    replays: u64,
    export: Option<ExportProgress>,
    autocaption: Option<ExportProgress>,
    /// The project file, once saved or opened.
    pub file: Option<PathBuf>,
    /// Resolution, frame rate and quality for the next export.
    pub export_options: crate::export::ExportOptions,
    /// The kind of file, and what else only some kinds have. Its range is
    /// filled in on export.
    pub export_output: crate::export::OutputOptions,
    /// Export only between the marks, when there are any.
    pub export_marks: bool,
    /// The kinds of file this computer can write; empty until known.
    pub export_formats: Vec<crate::export::ExportFormat>,
    /// The stretch marked with I and O.
    pub mark_in: Option<f64>,
    pub mark_out: Option<f64>,
    /// The export window is open.
    pub export_dialog: bool,
    /// The edit as last saved (or opened), to tell unsaved changes.
    saved: EditState,
    /// Where this session keeps its unsaved work, once it has written it.
    /// Any other autosave is someone else's: never overwritten or deleted.
    autosave: Option<PathBuf>,
    /// Bumped whenever another project takes this one's place, so work
    /// started for the old one is dropped.
    generation: u64,
    /// Media whose files weren't found when the project was opened.
    pub missing: Vec<MediaId>,
    /// A newer release, if there is one.
    pub update: Option<crate::update::Update>,
    /// A speech model downloading on its own, from the models list.
    model_download: Option<(Quality, ExportProgress)>,
    /// The fine background removal model downloading.
    fine_model_download: Option<ExportProgress>,
    /// The language automatic captions listen for.
    pub caption_language: Language,
    /// What automatic captions listen to.
    pub caption_source: CaptionSource,
    history: History,
    clipboard: Option<Clipboard>,
    /// The last video exported, to show it in its folder.
    pub exported: Option<PathBuf>,
    /// What the panels share: tabs, tools, zoom, snapping.
    pub ui: UiState,
    /// What was selected before a rectangle was dragged.
    marquee: selection::Selected,
    /// The rhythm found in media, in seconds into the file.
    beats: HashMap<MediaId, sound::Beats>,
    /// Clips whose loudness is being measured.
    measuring: Vec<ClipId>,
    recording: Option<recording::Recording>,
    pauses: pauses::Pauses,
    /// The microphones found; see `find_microphones`.
    pub microphones: Vec<String>,
    /// The one to record from, or the system's default.
    pub microphone: Option<String>,
    /// Keep the timeline silent while recording, for those without
    /// headphones.
    pub record_muted: bool,
}

pub(crate) struct ExportProgress {
    pub fraction: f32,
    cancel: Arc<AtomicBool>,
}

impl Project {
    pub(crate) fn new() -> Self {
        Self {
            captions: CaptionTrack::default(),
            texts: CaptionTrack::default(),
            video: VideoTrack::default(),
            selected_transition: None,
            playhead: 0.0,
            thumbnails: HashMap::new(),
            waveforms: HashMap::new(),
            unheard: HashSet::new(),
            previewed: HashMap::new(),
            filmstrips: Default::default(),
            status: None,
            playback: 0,
            playing: false,
            rate: 1.0,
            levels: (0.0, 0.0),
            audio: AudioPlayer::new(),
            replays: 0,
            export: None,
            autocaption: None,
            file: None,
            export_options: crate::export::ExportOptions::default(),
            export_output: Default::default(),
            export_marks: true,
            export_formats: Vec::new(),
            mark_in: None,
            mark_out: None,
            export_dialog: false,
            saved: EditState {
                captions: CaptionTrack::default(),
                texts: CaptionTrack::default(),
                video: VideoTrack::default(),
            },
            autosave: None,
            generation: 0,
            missing: Vec::new(),
            update: None,
            model_download: None,
            fine_model_download: None,
            caption_language: Language::from_system(),
            caption_source: CaptionSource::All,
            history: History::default(),
            clipboard: None,
            exported: None,
            ui: UiState::default(),
            marquee: Default::default(),
            beats: HashMap::new(),
            measuring: Vec::new(),
            recording: None,
            pauses: Default::default(),
            microphones: Vec::new(),
            microphone: None,
            record_muted: true,
        }
    }

    pub(crate) fn duration(&self) -> f64 {
        self.video
            .duration()
            .max(self.captions.duration())
            .max(self.texts.duration())
    }

    /// Tells one opened project from the next.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.playing
    }

    /// Playing forward at normal speed: what comes next is known.
    pub(crate) fn plays_on(&self) -> bool {
        self.playing && self.rate == 1.0
    }

    /// While recording a voice-over the playhead goes on by itself.
    pub(crate) fn seek(&mut self, time: f64, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            return;
        }
        self.playhead = time.clamp(0.0, self.duration());
        self.replay(cx);
        cx.notify();
    }

    /// Moves the playhead by whole frames, stopping playback.
    pub(crate) fn step_frames(&mut self, frames: i32, cx: &mut Context<Self>) {
        // The voice-over goes along with the playback.
        if self.recording.is_some() {
            return;
        }
        if self.playing {
            self.pause(cx);
        }
        self.seek(frame_step(self.playhead, self.frame_rate(), frames), cx);
    }

    pub(crate) fn nearest_frame(&self, time: f64) -> f64 {
        frame_step(time, self.frame_rate(), 0)
    }

    /// Frames per second of the timeline; never zero.
    pub(crate) fn frame_rate(&self) -> f64 {
        self.video.frame_rate().max(1.0)
    }

    pub(crate) fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.stop_recording(cx);
        } else if self.playing {
            self.pause(cx);
        } else {
            self.play(cx);
        }
    }

    pub(crate) fn pause(&mut self, cx: &mut Context<Self>) {
        self.playing = false;
        self.playback += 1;
        self.levels = (0.0, 0.0);
        self.audio.stop();
        cx.notify();
    }

    /// K: pauses, and ends a voice-over.
    pub(crate) fn pause_or_stop(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.stop_recording(cx);
        } else if self.playing {
            self.pause(cx);
        }
    }

    pub(crate) fn play(&mut self, cx: &mut Context<Self>) {
        self.rate = 1.0;
        self.start_playback(cx);
    }

    /// J and L: plays back or forward, faster each time.
    pub(crate) fn shuttle(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            return;
        }
        self.rate = shuttle_rate(self.playing.then_some(self.rate), forward);
        self.start_playback(cx);
    }

    /// Picks up a change while playing.
    fn replay(&mut self, cx: &mut Context<Self>) {
        if self.playing {
            self.start_playback(cx);
        }
    }

    /// `replay` once a slider rests for a moment.
    fn replay_soon(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if !self.playing {
            return;
        }
        self.replays += 1;
        let change = self.replays;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let _ = this.update(cx, |project, cx| {
                if project.replays == change {
                    project.replay(cx);
                }
            });
        })
        .detach();
    }

    fn start_playback(&mut self, cx: &mut Context<Self>) {
        let duration = self.duration();
        // A voice-over may go on past the end of the timeline.
        if self.recording.is_none() {
            if duration <= 0.0 {
                return;
            }
            if self.rate > 0.0 && self.playhead >= duration - 0.01 {
                self.playhead = 0.0;
            } else if self.rate < 0.0 && self.playhead <= 0.01 {
                self.playhead = duration;
            }
        }
        self.playing = true;
        self.playback += 1;
        let generation = self.playback;
        let (origin, rate) = (self.playhead, self.rate);
        let silent = self.recording.is_some() && self.record_muted;
        if rate == 1.0 && !silent {
            self.audio.play(self.video.audio_plan(origin));
        } else {
            self.audio.stop();
        }
        let started = Instant::now();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep_going = this.update(cx, |project, cx| {
                    if project.playback != generation {
                        return false;
                    }
                    let time = origin + started.elapsed().as_secs_f64() * rate;
                    let end = project.duration();
                    if project.recording.is_none() && (time >= end || time <= 0.0) {
                        project.playhead = time.clamp(0.0, end);
                        project.pause(cx);
                        return false;
                    }
                    project.playhead = time;
                    project.levels = project.audio.levels();
                    cx.notify();
                    true
                });
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn track(&self, track: TextTrack) -> &CaptionTrack {
        match track {
            TextTrack::Captions => &self.captions,
            TextTrack::Texts => &self.texts,
        }
    }

    pub(crate) fn track_mut(&mut self, track: TextTrack) -> &mut CaptionTrack {
        match track {
            TextTrack::Captions => &mut self.captions,
            TextTrack::Texts => &mut self.texts,
        }
    }

    fn snapshot(&self) -> EditState {
        EditState {
            captions: self.captions.clone(),
            texts: self.texts.clone(),
            video: self.video.clone(),
        }
    }

    /// Call before changing the edit, so the change can be undone.
    pub(crate) fn checkpoint(&mut self) {
        let before = self.snapshot();
        self.history.record(before);
    }

    /// Like `checkpoint`, but quick repeats with the same key (typing in a
    /// field) undo together.
    pub(crate) fn checkpoint_coalesced(&mut self, key: String) {
        let before = self.snapshot();
        self.history.record_coalesced(key, before);
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        let current = self.snapshot();
        if let Some(state) = self.history.undo(current) {
            self.restore(state, cx);
        }
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        let current = self.snapshot();
        if let Some(state) = self.history.redo(current) {
            self.restore(state, cx);
        }
    }

    pub(crate) fn restore(&mut self, state: EditState, cx: &mut Context<Self>) {
        self.captions = state.captions;
        self.texts = state.texts;
        self.video = state.video;
        for (id, path) in self.changed_files() {
            self.missing.retain(|missing| *missing != id);
            if path.exists() {
                self.load_previews(id, path, cx);
            } else {
                release(self.forget_previews(id), cx);
                self.previewed.insert(id, path);
                self.missing.push(id);
            }
        }
        self.edited(cx);
    }

    /// Media whose file isn't the one its pictures were made from.
    fn changed_files(&self) -> Vec<(MediaId, PathBuf)> {
        let changed = self.video.media().iter().filter(|asset| self.previewed.get(&asset.id) != Some(&asset.path));
        changed.map(|asset| (asset.id, asset.path.clone())).collect()
    }

    /// Drops all that was read from the file of a media item, and gives its
    /// pictures back for `release`.
    fn forget_previews(&mut self, id: MediaId) -> Vec<Arc<RenderImage>> {
        self.previewed.remove(&id);
        self.waveforms.remove(&id);
        self.unheard.remove(&id);
        if let Some(beats) = self.beats.remove(&id) {
            beats.cancel.store(true, Ordering::SeqCst);
        }
        let mut pictures = self.filmstrips.forget(id);
        pictures.extend(self.thumbnails.remove(&id));
        pictures
    }

    /// Playback, playhead and what is selected, after the timeline changed.
    fn edited(&mut self, cx: &mut Context<Self>) {
        if self.selected_transition.is_some_and(|clip| self.video.transition_after(clip).is_none()) {
            self.selected_transition = None;
        }
        self.drop_lost_keyframe();
        if self.recording.is_none() {
            self.playhead = self.playhead.min(self.duration());
        }
        self.replay(cx);
        cx.notify();
    }

    /// The keyframe picked on the timeline may be gone: Delete then means
    /// the clip again.
    fn drop_lost_keyframe(&mut self) {
        let lost = |(clip, at): (ClipId, f64)| {
            !crate::keyframes::Property::ALL.into_iter().any(|property| self.video.has_keyframe_at(clip, property, at))
        };
        if self.ui.keyframe.is_some_and(lost) {
            self.ui.keyframe = None;
        }
    }

    /// One undo step that may change anything on the timeline.
    fn edit<R>(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self) -> R) -> R {
        self.checkpoint();
        let result = change(self);
        self.edited(cx);
        result
    }

    fn say(&mut self, status: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some(status.into());
        cx.notify();
    }

    /// Whether a clip can't be changed because its track is locked; says so.
    fn is_blocked(&mut self, clip: ClipId, cx: &mut Context<Self>) -> bool {
        let locked = self.video.is_locked(clip);
        if locked {
            self.say("That track is locked: unlock it to change its clips", cx);
        }
        locked
    }

    pub(crate) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.captions.clear_selection();
        self.texts.clear_selection();
        self.video.select(None);
        self.selected_transition = None;
        self.ui.keyframe = None;
        cx.notify();
    }

    /// Selects in the caption list: also moves the playhead to it.
    pub(crate) fn select_caption(&mut self, id: CaptionId, mode: SelectMode, cx: &mut Context<Self>) {
        if let Some(start) = self.select_item(TextTrack::Captions, id, mode, cx) {
            self.seek(start, cx);
        }
    }

    /// Selects the cut after `clip`, adding a dissolve if it has none yet.
    pub(crate) fn select_transition(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        if self.video.transition_after(clip).is_none() {
            if self.is_blocked(clip, cx) {
                return;
            }
            self.checkpoint();
            self.video.set_transition(
                clip,
                Some(Transition {
                    kind: TransitionKind::Dissolve,
                    duration: DEFAULT_TRANSITION,
                }),
            );
        }
        self.selected_transition = Some(clip);
        cx.notify();
    }

    pub(crate) fn set_transition(&mut self, transition: Option<Transition>, cx: &mut Context<Self>) {
        if let Some(clip) = self.selected_transition {
            self.edit(cx, |project| project.video.set_transition(clip, transition));
        }
    }

    /// Replaces every caption (an imported .srt, or generated captions).
    pub(crate) fn replace_captions(&mut self, cues: Vec<(f64, f64, String)>, cx: &mut Context<Self>) {
        self.checkpoint();
        self.captions.replace_all(cues);
        cx.notify();
    }

    pub(crate) fn add_caption(&mut self, cx: &mut Context<Self>) {
        self.checkpoint();
        let start = self.playhead;
        let id = self.captions.add_caption(start);
        self.select_item(TextTrack::Captions, id, SelectMode::Replace, cx);
    }

    /// Typing in the inspector: one undo step per burst of typing.
    pub(crate) fn set_item_text(&mut self, track: TextTrack, id: CaptionId, text: String, cx: &mut Context<Self>) {
        if self.track(track).get(id).is_some_and(|item| item.text == text) {
            return;
        }
        self.checkpoint_coalesced(format!("text-{track:?}-{id}"));
        self.track_mut(track).set_text(id, text);
        cx.notify();
    }

    pub(crate) fn add_text(&mut self, preset: TextPreset, cx: &mut Context<Self>) {
        let (style, text, anchor) = preset.style();
        self.checkpoint();
        self.clear_selection(cx);
        let start = self.playhead;
        self.texts.add_text(start, 3.0, text.to_string(), style, anchor);
        cx.notify();
    }

    pub(crate) fn trim_item(&mut self, track: TextTrack, id: CaptionId, edge: Edge, delta: f64, cx: &mut Context<Self>) {
        self.track_mut(track).trim(id, edge, delta);
        cx.notify();
    }

    pub(crate) fn trim_clip(&mut self, clip: ClipId, edge: Edge, delta: f64, cx: &mut Context<Self>) {
        self.video.trim(clip, edge, delta);
        self.playhead = self.playhead.min(self.duration());
        cx.notify();
    }

    /// Holds the picture under the playhead for a couple of seconds.
    pub(crate) fn freeze_frame(&mut self, cx: &mut Context<Self>) {
        if self.video.clip_at(self.playhead).is_none() {
            self.status = Some("Put the playhead on a main-track clip to freeze its picture".into());
            return cx.notify();
        }
        if self.video.main_track().locked {
            return self.say("The main track is locked: unlock it first", cx);
        }
        self.checkpoint();
        self.clear_selection(cx);
        self.video.freeze_at(self.playhead, FREEZE_DURATION);
        self.edited(cx);
    }

    /// Moves the selected video clip's sound to an audio track of its own.
    pub(crate) fn detach_audio(&mut self, cx: &mut Context<Self>) {
        let Some(clip) = self.video.selected().filter(|clip| self.video.can_detach_audio(*clip)) else {
            self.status = Some("Select a video clip with sound to detach its audio".into());
            return cx.notify();
        };
        self.checkpoint();
        self.video.detach_audio(clip);
        self.status = Some("The sound is on its own audio track now".into());
        self.edited(cx);
    }

    pub(crate) fn colors_to_all(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        self.checkpoint();
        self.video.colors_to_all(clip);
        self.status = Some("Colors applied to every clip (undo to go back)".into());
        cx.notify();
    }

    /// Jumps to the previous or next cut on the main track.
    pub(crate) fn seek_cut(&mut self, forward: bool, cx: &mut Context<Self>) {
        let cuts = self.video.placed().map(|placed| placed.start).chain([0.0, self.duration()]);
        let at = self.playhead;
        let target = if forward {
            cuts.filter(|cut| *cut > at + 0.001).min_by(f64::total_cmp)
        } else {
            cuts.filter(|cut| *cut < at - 0.001).max_by(f64::total_cmp)
        };
        if let Some(target) = target {
            self.seek(target, cx);
        }
    }

    pub(crate) fn add_to_timeline(&mut self, media: MediaId, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.video.append(media));
    }

    /// Puts media on an overlay or audio lane at the playhead.
    pub(crate) fn add_to_lane(&mut self, kind: LaneKind, media: MediaId, cx: &mut Context<Self>) {
        self.checkpoint();
        self.clear_selection(cx);
        let at = self.playhead;
        self.video.add_to_lane(kind, media, at);
        self.edited(cx);
    }

    pub(crate) fn set_lane_duck(&mut self, lane: LaneId, duck: bool, cx: &mut Context<Self>) {
        self.checkpoint();
        self.video.set_lane_duck(lane, duck);
        self.replay(cx);
        cx.notify();
    }

    pub(crate) fn trim_lane_clip(&mut self, clip: ClipId, edge: Edge, delta: f64, cx: &mut Context<Self>) {
        self.video.trim_lane_clip(clip, edge, delta);
        cx.notify();
    }

    /// Reads each file in the background, then adds it to the media
    /// library and the end of the video track.
    pub(crate) fn import(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.import_to(paths, ImportTarget::Main, cx)
    }

    /// Imports files: videos go to `target` (the end of the main track, or
    /// an audio lane for their sound); sound-only files always go to an
    /// audio lane at the playhead, like music in CapCut.
    pub(crate) fn import_to(&mut self, paths: Vec<PathBuf>, target: ImportTarget, cx: &mut Context<Self>) {
        self.status = Some(format!("Importing {}…", counted(paths.len(), "file")).into());
        cx.notify();
        let probing = cx.background_spawn(async move {
            paths
                .into_iter()
                .map(|path| {
                    let info = media::probe(&path);
                    (path, info)
                })
                .collect::<Vec<_>>()
        });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let results = probing.await;
            let _ = this.update(cx, |project, cx| {
                if project.generation != generation {
                    return;
                }
                // Nothing to undo if none could be read.
                if results.iter().any(|(_, info)| info.is_ok()) {
                    project.checkpoint();
                }
                let mut target = target;
                let mut imported = 0;
                let mut picked = Vec::new();
                let mut failed = Vec::new();
                for (path, info) in results {
                    match info {
                        Ok(info) => {
                            let (id, new) = project.library_item(path.clone(), info);
                            project.place_import(id, &mut target);
                            if !picked.contains(&id) {
                                picked.push(id);
                            }
                            if new {
                                project.load_previews(id, path, cx);
                            }
                            imported += 1;
                        }
                        Err(error) => failed.push(format!(
                            "{}: {error}",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        )),
                    }
                }
                if !picked.is_empty() {
                    project.ui.pick_media(picked);
                }
                project.status = Some(if failed.is_empty() {
                    format!("Imported {}", counted(imported, "file")).into()
                } else {
                    format!("Could not open {}", failed.join(", ")).into()
                });
                project.edited(cx);
            });
        })
        .detach();
    }

    /// Whether `id` still means the file at `path`, in the same project.
    fn is_current(&self, generation: u64, id: MediaId, path: &Path) -> bool {
        self.generation == generation && self.video.asset(id).is_none_or(|asset| asset.path == path)
    }

    /// The thumbnail and waveform for a media item, made in the background.
    fn load_previews(&mut self, id: MediaId, path: PathBuf, cx: &mut Context<Self>) {
        let Some(asset) = self.video.asset(id) else {
            return;
        };
        let (has_video, has_audio, duration) =
            (asset.info.video.is_some(), asset.info.has_audio, asset.info.duration);
        release(self.forget_previews(id), cx);
        self.previewed.insert(id, path.clone());
        if has_video {
            self.load_thumbnail(id, path.clone(), duration, cx);
            if !self.video.asset(id).is_some_and(|asset| asset.info.still) {
                self.queue_filmstrip(id, path.clone(), duration, cx);
            }
        }
        if has_audio {
            let generation = self.generation;
            let reading = cx.background_spawn({
                let path = path.clone();
                async move { media::peaks(&path, PEAKS_PER_SECOND).ok() }
            });
            cx.spawn(async move |this, cx| {
                let peaks = reading.await;
                let _ = this.update(cx, |project, cx| {
                    if project.is_current(generation, id, &path) {
                        match peaks {
                            Some(peaks) => drop(project.waveforms.insert(id, Arc::new(peaks))),
                            None => drop(project.unheard.insert(id)),
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    fn load_thumbnail(&mut self, id: MediaId, path: PathBuf, duration: f64, cx: &mut Context<Self>) {
        let generation = self.generation;
        let decoding = cx.background_spawn({
            let path = path.clone();
            async move {
                let mut decoder = media::VideoDecoder::open(&path, 320, 180).ok()?;
                decoder.frame_at((duration / 3.0).min(1.0)).ok().flatten()
            }
        });
        cx.spawn(async move |this, cx| {
            if let Some(frame) = decoding.await {
                let _ = this.update(cx, |project, cx| {
                    if project.is_current(generation, id, &path) {
                        project.thumbnails.insert(id, to_render_image(frame));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn export_progress(&self) -> Option<f32> {
        self.export.as_ref().map(|export| export.fraction)
    }

    pub(crate) fn cancel_export(&mut self, cx: &mut Context<Self>) {
        if let Some(export) = &self.export {
            export.cancel.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    pub(crate) fn set_aspect(&mut self, aspect: crate::video_track::Aspect, cx: &mut Context<Self>) {
        self.checkpoint();
        self.video.set_aspect(aspect);
        cx.notify();
    }

    pub(crate) fn set_fit(&mut self, clip: ClipId, fit: crate::video_track::FitMode, cx: &mut Context<Self>) {
        self.checkpoint();
        self.video.set_fit(clip, fit);
        cx.notify();
    }

    fn is_footage(&self, path: &Path) -> bool {
        // The project as saved counts too: its file still needs those media.
        let mut media = self.video.media().iter().chain(self.saved.video.media());
        media.any(|asset| same_file(&asset.path, path))
    }

    /// Whether writing to `path` would destroy the footage or the project.
    pub(crate) fn uses_file(&self, path: &Path) -> bool {
        self.is_footage(path) || self.file.as_ref().is_some_and(|file| same_file(file, path))
    }

    /// The chosen source, or `All` if its track or clip is gone.
    pub(crate) fn effective_caption_source(&self) -> CaptionSource {
        let exists = match self.caption_source {
            CaptionSource::All | CaptionSource::Main => true,
            CaptionSource::Lane(lane) => self.video.lanes().iter().any(|l| l.id == lane),
            CaptionSource::Clip(clip) => {
                self.video.lane_clip(clip).is_some()
                    || self.video.placed().any(|placed| placed.clip.id == clip)
            }
        };
        if exists { self.caption_source } else { CaptionSource::All }
    }

    /// A short name for a caption source, for the picker.
    pub(crate) fn caption_source_label(&self, source: CaptionSource) -> String {
        match source {
            CaptionSource::All => "All tracks".into(),
            CaptionSource::Main => self.track_name(TrackId::Main),
            CaptionSource::Lane(lane) => self.track_name(TrackId::Lane(lane)),
            CaptionSource::Clip(clip) => {
                let media = self
                    .video
                    .lane_clip(clip)
                    .map(|(_, c)| c.media)
                    .or_else(|| self.video.placed().find(|p| p.clip.id == clip).map(|p| p.clip.media));
                let name = media
                    .and_then(|media| self.video.asset(media))
                    .map_or("clip".to_string(), |asset| asset.name.clone());
                format!("Clip: {name}")
            }
        }
    }

    /// Progress of automatic captions: what it is doing and how far along.
    pub(crate) fn autocaption_progress(&self) -> Option<f32> {
        self.autocaption.as_ref().map(|job| job.fraction)
    }

    pub(crate) fn cancel_autocaption(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.autocaption {
            job.cancel.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    /// Transcribes the timeline's sound in the background and replaces the
    /// captions with the result (one undo step brings the old ones back).
    pub(crate) fn auto_captions(&mut self, quality: Quality, cx: &mut Context<Self>) {
        if self.autocaption.is_some() {
            return;
        }
        let source = self.effective_caption_source();
        let Some(plan) = self.video.transcription_plan(source) else {
            self.status = Some("Nothing to listen to there: no sound".into());
            return cx.notify();
        };
        let (start, end) = (plan.start, plan.end);
        let place = Box::new(move |project: &mut Self, heard, _: &mut Context<Self>| match heard {
            Some(Ok(cues)) if !Vec::is_empty(&cues) => {
                let count = cues.len();
                project.checkpoint();
                if source == CaptionSource::All {
                    project.captions.replace_all(cues);
                } else {
                    project.captions.replace_range(start, end, cues);
                }
                project.status = Some(format!("Generated {count} captions (Cmd/Ctrl+Z to undo)").into());
            }
            _ => {}
        });
        self.write_captions(plan, quality, self.caption_language, place, cx);
    }

    /// Listens to `plan` and gives `place` the captions, in timeline time,
    /// or why there are none; `None` when another project was opened
    /// meanwhile. Whoever sets what this returns cancels it.
    fn write_captions(
        &mut self,
        plan: crate::video_track::TranscriptionPlan,
        quality: Quality,
        language: Language,
        place: assistant::Report<Option<Result<Vec<autocaption::Cue>, String>>>,
        cx: &mut Context<Self>,
    ) -> Arc<AtomicBool> {
        let (offset, end) = (plan.start, plan.end);
        let cancel = Arc::new(AtomicBool::new(false));
        let events = autocaption::spawn(plan.sources, end - offset, quality, language, cancel.clone());
        self.autocaption = Some(ExportProgress { fraction: 0.0, cancel: cancel.clone() });
        self.status = Some("Preparing automatic captions…".into());
        cx.notify();
        let generation = self.generation;

        cx.spawn(async move |this, cx| {
            let heard = loop {
                let event = match events.recv_async().await {
                    Ok(autocaption::Event::Done(cues)) => break Ok(cues),
                    Ok(autocaption::Event::Failed(error)) => break Err(error),
                    Err(_) => break Err("Listening stopped unexpectedly".into()),
                    Ok(event) => event,
                };
                let _ = this.update(cx, |project, cx| {
                    if project.generation != generation {
                        return;
                    }
                    let (status, fraction) = match event {
                        autocaption::Event::Downloading(f) => {
                            (format!("Downloading the speech model… {:.0}%", f * 100.0), f)
                        }
                        autocaption::Event::Transcribing(f) => (format!("Listening… {:.0}%", f * 100.0), f),
                        _ => ("Reading the sound…".into(), 0.0),
                    };
                    project.status = Some(status.into());
                    if let Some(job) = &mut project.autocaption {
                        job.fraction = fraction;
                    }
                    cx.notify();
                });
            };
            let _ = this.update(cx, |project, cx| {
                project.autocaption = None;
                if project.generation != generation {
                    // Cancelled by opening another project.
                    place(project, None, cx);
                    return cx.notify();
                }
                // Back to timeline time, kept inside what was heard.
                let heard = heard.map(|cues| {
                    let cues = cues.into_iter().map(|(a, b, text)| (a + offset, (b + offset).min(end), text));
                    cues.filter(|(a, b, _)| a < b).collect::<Vec<_>>()
                });
                match &heard {
                    Ok(cues) if cues.is_empty() => project.status = Some("No speech found".into()),
                    Ok(_) => {}
                    Err(error) => project.status = Some(error.clone().into()),
                }
                place(project, Some(heard), cx);
                cx.notify();
            });
        })
        .detach();
        cancel
    }

    /// The model downloading from the models list, and how far along.
    pub(crate) fn model_download(&self) -> Option<(Quality, f32)> {
        self.model_download.as_ref().map(|(quality, job)| (*quality, job.fraction))
    }

    pub(crate) fn cancel_model_download(&mut self, cx: &mut Context<Self>) {
        if let Some((_, job)) = &self.model_download {
            job.cancel.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    pub(crate) fn download_model(&mut self, quality: Quality, cx: &mut Context<Self>) {
        if self.model_download.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let events = autocaption::spawn_download(quality, cancel.clone());
        self.model_download = Some((quality, ExportProgress { fraction: 0.0, cancel }));
        cx.notify();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv_async().await {
                let finished = matches!(event, autocaption::Event::Done(_) | autocaption::Event::Failed(_));
                let _ = this.update(cx, |project, cx| {
                    match event {
                        autocaption::Event::Downloading(fraction) => {
                            if let Some((_, job)) = &mut project.model_download {
                                job.fraction = fraction;
                            }
                        }
                        autocaption::Event::Done(_) => {
                            project.model_download = None;
                            project.status = Some(format!("{} speech model ready", quality.label()).into());
                        }
                        autocaption::Event::Failed(error) => {
                            project.model_download = None;
                            project.status = Some(error.into());
                        }
                        _ => {}
                    }
                    cx.notify();
                });
                if finished {
                    break;
                }
            }
        })
        .detach();
    }

    // --- Project files -------------------------------------------------

    /// Changes since the last save (or since it was opened).
    pub(crate) fn is_dirty(&self) -> bool {
        // Asked on every frame drawn, so without copying the edit.
        !(self.captions.content_eq(&self.saved.captions)
            && self.texts.content_eq(&self.saved.texts)
            && self.video.content_eq(&self.saved.video))
    }

    pub(crate) fn name(&self) -> String {
        self.file
            .as_ref()
            .and_then(|path| path.file_stem())
            .map_or("Untitled".to_string(), |stem| stem.to_string_lossy().into_owned())
    }

    /// Starts the background work: autosave every 30 seconds, one check for
    /// a newer release, and the list of fonts.
    pub(crate) fn start_background_tasks(&mut self, cx: &mut Context<Self>) {
        cx.background_spawn(async { crate::export::clear_unfinished() }).detach();
        let reading = cx.background_spawn(async { crate::captions::font_families() });
        cx.spawn(async move |this, cx| {
            let fonts = reading.await;
            let _ = this.update(cx, |project, cx| {
                project.ui.fonts = fonts;
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(30)).await;
                let alive = this.update(cx, |project, _| project.autosave());
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let checking = cx.background_spawn(async move { crate::update::check() });
        cx.spawn(async move |this, cx| {
            if let Some(update) = checking.await {
                let _ = this.update(cx, |project, cx| {
                    project.update = Some(update);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Keeps unsaved work in the app data folder; clears it once saved.
    pub(crate) fn autosave(&mut self) {
        if !self.is_dirty() {
            return self.clear_autosave();
        }
        let path = self
            .autosave
            .clone()
            .unwrap_or_else(|| own_autosave_file());
        if crate::project_file::save(&path, &self.snapshot(), self.file.as_deref()).is_ok() {
            self.autosave = Some(path);
        }
    }

    fn clear_autosave(&mut self) {
        if let Some(path) = self.autosave.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Unsaved work another session left behind, the newest first.
    pub(crate) fn leftover_autosave(&self) -> Option<PathBuf> {
        let first = crate::paths::autosave_file();
        std::fs::read_dir(first.parent()?)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            // "autosave.gume" (older versions), "autosave 1234.gume"…
            .filter(|path| crate::project_file::is_project(path))
            .filter(|path| path.file_stem().is_some_and(|stem| stem.to_string_lossy().starts_with("autosave")))
            .filter(|path| self.autosave.as_ref() != Some(path))
            .max_by_key(|path| std::fs::metadata(path).and_then(|file| file.modified()).ok())
    }

    /// Makes a leftover autosave this session's own, under a name that a
    /// session still running won't write to.
    fn adopt_autosave(&mut self, leftover: &Path) {
        self.clear_autosave();
        let path = own_autosave_file();
        if std::fs::rename(leftover, &path).is_ok() {
            self.autosave = Some(path);
        }
    }

    /// Saves the project; false (and a status saying why) if it couldn't.
    fn save_to(&mut self, mut path: PathBuf) -> bool {
        if path.extension().is_none() {
            // The dialog asked about the name without it.
            path.set_extension(crate::project_file::EXTENSION);
            path = crate::paths::unused(path);
        }
        if self.is_footage(&path) {
            self.status = Some(FILE_IN_USE.into());
            return false;
        }
        match crate::project_file::save(&path, &self.snapshot(), None) {
            Ok(()) => {
                self.saved = self.snapshot();
                crate::paths::remember_project(&path);
                self.clear_autosave();
                self.status = Some(format!("Saved {}", path.display()).into());
                self.file = Some(path);
                true
            }
            Err(error) => {
                self.status = Some(error.into());
                false
            }
        }
    }

    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        self.save_then(|_, _| {}, cx)
    }

    /// Saves, asking where for a new project, then runs `then`, but only
    /// if the save worked.
    pub(crate) fn save_then(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.file.clone() else {
            return self.save_as_then(then, cx);
        };
        if self.save_to(path) {
            then(self, cx);
        }
        cx.notify();
    }

    pub(crate) fn save_as(&mut self, cx: &mut Context<Self>) {
        self.save_as_then(|_, _| {}, cx)
    }

    fn save_as_then(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let directory = self
            .file
            .as_ref()
            .and_then(|path| path.parent().map(PathBuf::from))
            .unwrap_or_else(crate::paths::videos_dir);
        let name = format!("{}.{}", self.name(), crate::project_file::EXTENSION);
        let chosen = cx.prompt_for_new_path(&directory, Some(&name));
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let (path, asked) = match chosen.await {
                Ok(Ok(Some(path))) => (path, true),
                // No file dialogs on this desktop: a free name, as for exports.
                Ok(Err(_)) => (crate::paths::unused(directory.join(name)), false),
                _ => return,
            };
            let _ = this.update(cx, |project, cx| {
                if project.generation != generation {
                    project.status = Some("Not saved: another project was opened meanwhile".into());
                } else if project.save_to(path) {
                    let saved = project.status.clone();
                    then(project, cx);
                    // Nobody chose that name, so keep saying where it went.
                    if !asked && project.status.is_none() {
                        project.status = saved;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens a project file, replacing the current edit.
    pub(crate) fn open_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match crate::project_file::load(&path) {
            Ok(loaded) => {
                self.load(loaded.state, loaded.missing, cx);
                self.saved = self.snapshot();
                crate::paths::remember_project(&path);
                self.status = Some(match self.missing.len() {
                    0 => format!("Opened {}", path.file_stem().unwrap_or_default().to_string_lossy()).into(),
                    n => format!("Opened; {} not found: locate in Media", counted(n, "media file")).into(),
                });
                self.file = Some(path);
            }
            Err(error) => self.status = Some(error.into()),
        }
        cx.notify();
    }

    /// Brings back a leftover autosave: the edit is unsaved again.
    pub(crate) fn recover_autosave(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match crate::project_file::load(&path) {
            Ok(loaded) => {
                self.load(loaded.state, loaded.missing, cx);
                self.adopt_autosave(&path);
                self.file = loaded.original;
                // Compared with the saved file if there is one, else with nothing.
                self.saved = self
                    .file
                    .as_ref()
                    .and_then(|file| crate::project_file::load(file).ok())
                    .map_or(
                        EditState {
                            captions: CaptionTrack::default(),
                            texts: CaptionTrack::default(),
                            video: VideoTrack::default(),
                        },
                        |saved| saved.state,
                    );
                self.status = Some("Recovered your unsaved changes".into());
            }
            Err(error) => self.status = Some(error.into()),
        }
        cx.notify();
    }

    pub(crate) fn new_project(&mut self, cx: &mut Context<Self>) {
        self.load(
            EditState {
                captions: CaptionTrack::default(),
                texts: CaptionTrack::default(),
                video: VideoTrack::default(),
            },
            Vec::new(),
            cx,
        );
        self.saved = self.snapshot();
        self.file = None;
        self.status = None;
        self.clear_autosave();
        cx.notify();
    }

    fn load(&mut self, state: EditState, missing: Vec<MediaId>, cx: &mut Context<Self>) {
        if self.playing {
            self.pause(cx);
        }
        self.generation += 1;
        self.cancel_autocaption(cx);
        self.abandon_recording(cx);
        self.stop_finding_beats();
        self.measuring.clear();
        (self.mark_in, self.mark_out) = (None, None);
        self.ui.new_project();
        self.export_dialog = false;
        self.caption_source = CaptionSource::All;
        self.captions = state.captions;
        self.texts = state.texts;
        self.video = state.video;
        self.selected_transition = None;
        self.history = History::default();
        self.playhead = 0.0;
        self.missing = missing;
        let mut pictures = self.filmstrips.clear();
        pictures.extend(self.thumbnails.drain().map(|(_, picture)| picture));
        release(pictures, cx);
        self.waveforms.clear();
        self.unheard.clear();
        self.pauses = Default::default();
        self.previewed = self.video.media().iter().map(|asset| (asset.id, asset.path.clone())).collect();
        let assets: Vec<_> = self
            .video
            .media()
            .iter()
            .filter(|asset| !self.missing.contains(&asset.id))
            .map(|asset| (asset.id, asset.path.clone()))
            .collect();
        for (id, path) in assets {
            self.load_previews(id, path, cx);
        }
        cx.notify();
    }

    /// Points a missing media item at a file the user found.
    pub(crate) fn relink(&mut self, media: MediaId, path: PathBuf, cx: &mut Context<Self>) {
        let probing = cx.background_spawn({
            let path = path.clone();
            async move { media::probe(&path) }
        });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let info = probing.await;
            let _ = this.update(cx, |project, cx| match info {
                _ if project.generation != generation => {}
                Ok(info) => {
                    project.checkpoint();
                    let old = project.video.asset(media).map(|asset| asset.path.clone());
                    if let (Some(clipboard), Some(old)) = (&mut project.clipboard, old) {
                        clipboard.file_moved(&old, &path);
                    }
                    project.video.relink(media, path.clone(), info);
                    project.missing.retain(|id| *id != media);
                    project.load_previews(media, path, cx);
                    project.status = Some("Media found".into());
                    cx.notify();
                }
                Err(error) => {
                    project.status = Some(format!("Could not open that file: {error}").into());
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// Takes pictures no longer shown out of the graphics memory. Deferred: the
/// window being drawn or clicked in is out of reach until then.
fn release(pictures: Vec<Arc<RenderImage>>, cx: &mut Context<Project>) {
    if !pictures.is_empty() {
        cx.defer(move |cx| pictures.into_iter().for_each(|picture| cx.drop_image(picture, None)));
    }
}

/// "1 file", "2 files".
fn counted(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// The time `frames` from the frame at `time`.
fn frame_step(time: f64, frame_rate: f64, frames: i32) -> f64 {
    ((time * frame_rate).round() + f64::from(frames)) / frame_rate
}

/// The next speed of J and L, from the one playing now: 1, 2, 4 either way.
fn shuttle_rate(current: Option<f64>, forward: bool) -> f64 {
    let way = if forward { 1.0 } else { -1.0 };
    match current {
        Some(rate) if rate * way > 0.0 => (rate * 2.0).clamp(-4.0, 4.0),
        _ => way,
    }
}

/// A free autosave name no other running window can pick.
fn own_autosave_file() -> PathBuf {
    let name = format!("autosave {}.{}", std::process::id(), crate::project_file::EXTENSION);
    crate::paths::unused(crate::paths::autosave_file().with_file_name(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gume-desktop-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(super) fn info() -> media::MediaInfo {
        media::MediaInfo {
            duration: 60.0,
            video: Some(media::VideoInfo { width: 160, height: 90, frame_rate: 30.0 }),
            has_audio: true,
            still: false,
        }
    }

    pub(super) fn with_clip(path: impl Into<PathBuf>) -> Project {
        let mut project = Project::new();
        let media = project.video.add_media(path.into(), info());
        let clip = project.video.append(media);
        project.video.select(clip);
        project
    }

    #[test]
    fn a_projects_own_files_are_not_overwritten() {
        let dir = temp("own-files");
        let footage = dir.join("holiday.mp4");
        std::fs::write(&footage, "footage").unwrap();
        let mut project = with_clip(&footage);
        project.file = Some(dir.join("holiday.gume"));

        assert!(project.uses_file(&footage));
        assert!(project.uses_file(&dir.join("holiday.gume")));
        assert!(project.uses_file(&dir.join("../").join(dir.file_name().unwrap()).join("holiday.mp4")));
        assert!(!project.uses_file(&dir.join("new.mp4")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&footage, dir.join("symlink.mp4")).unwrap();
            std::fs::hard_link(&footage, dir.join("hardlink.mp4")).unwrap();
            assert!(project.uses_file(&dir.join("symlink.mp4")));
            assert!(project.uses_file(&dir.join("hardlink.mp4")));
        }
        // Nor by saving the project over them.
        assert!(!project.save_to(footage.clone()));
        assert_eq!(std::fs::read_to_string(&footage).unwrap(), "footage");
        // An undone import is still in the saved project.
        project.saved = project.snapshot();
        project.video = VideoTrack::default();
        assert!(project.uses_file(&footage));
        let _ = std::fs::remove_dir_all(dir);
    }

    // One test for all of this: the app data folder is set once per process.
    #[test]
    fn autosaves_are_left_to_the_session_that_wrote_them() {
        let dir = temp("autosave");
        crate::paths::set_app_data_dir(dir.clone());
        let leftover = crate::paths::autosave_file();
        crate::project_file::save(&leftover, &with_clip("lost.mp4").snapshot(), None).unwrap();
        let lost = std::fs::read(&leftover).unwrap();
        let untouched = || std::fs::read(&leftover).is_ok_and(|now| now == lost);

        // Neither a clean project nor a changed one touches it.
        let mut project = Project::new();
        project.autosave();
        assert!(untouched());
        let media = project.video.add_media("new.mp4".into(), info());
        project.video.append(media);
        project.autosave();
        let own = project.autosave.clone().unwrap();
        assert!(own != leftover && own.exists() && untouched());
        assert_eq!(project.leftover_autosave(), Some(leftover.clone()));

        // A save that fails says so, and keeps the changes and their autosave.
        std::fs::write(dir.join("blocked"), "").unwrap();
        assert!(!project.save_to(dir.join("blocked/edit.gume")));
        assert!(project.is_dirty() && project.file.is_none() && own.exists());
        // One that works clears only this session's autosave.
        assert!(project.save_to(dir.join("edit")));
        assert_eq!(project.file, Some(dir.join("edit.gume")));
        assert!(!project.is_dirty() && !own.exists() && untouched());

        // Recovered, it belongs to this session.
        project.adopt_autosave(&leftover);
        assert!(!leftover.exists());
        assert_eq!(project.leftover_autosave(), None);
        assert_eq!(std::fs::read(project.autosave.clone().unwrap()).unwrap(), lost);
        project.autosave();
        assert!(project.autosave.is_none() && !own.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_media_id_used_again_starts_afresh() {
        let mut project = with_clip("a.mp4");
        let before = VideoTrack::default();
        let id = project.video.media()[0].id;
        project.previewed.insert(id, "a.mp4".into());
        project.waveforms.insert(id, Default::default());
        assert!(project.changed_files().is_empty());
        // The import undone, and another file imported.
        project.video = before;
        assert_eq!(project.video.add_media("b.mp4".into(), info()), id);
        assert_eq!(project.changed_files(), [(id, PathBuf::from("b.mp4"))]);
        project.forget_previews(id);
        assert!(project.waveforms.is_empty());
    }

    #[test]
    fn a_picked_keyframe_that_is_gone_is_let_go() {
        let mut project = with_clip("a.mp4");
        let clip = project.video.selected().unwrap();
        project.video.add_keyframe(clip, crate::keyframes::Property::Zoom, 2.0);
        project.ui.keyframe = Some((clip, 2.0));
        project.drop_lost_keyframe();
        assert_eq!(project.ui.keyframe, Some((clip, 2.0)));
        project.video.remove_keyframe(clip, crate::keyframes::Property::Zoom, 2.0);
        project.drop_lost_keyframe();
        assert_eq!(project.ui.keyframe, None);
    }

    #[test]
    fn frames_and_shuttle_speeds_step_evenly() {
        assert_eq!(frame_step(1.0, 25.0, 1), 26.0 / 25.0);
        // From between two frames it lands on one.
        assert_eq!(frame_step(1.013, 25.0, -1), 24.0 / 25.0);
        assert_eq!(shuttle_rate(None, true), 1.0);
        assert_eq!(shuttle_rate(Some(1.0), true), 2.0);
        assert_eq!(shuttle_rate(Some(4.0), true), 4.0);
        assert_eq!(shuttle_rate(Some(2.0), false), -1.0);
        assert_eq!(shuttle_rate(Some(-1.0), false), -2.0);
    }
}
