//! One open edit for the Android app: the tracks, undo, and the JSON
//! commands the app sends. It gets the whole timeline back as JSON, so the
//! Kotlin side stays a thin view over the same engine the desktop app uses.
//! PROTOCOL.md has every command.
//!
//! `Bridge` is what the app holds. Reading files, drawing and decoding
//! happen without the session's lock, so a command never waits for them.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use editor::ahead::{Moment, Stretch};
use editor::caption_render::CaptionPainter;
use editor::captions::{Caption, CaptionTrack, srt};
use editor::history::{EditState, History};
use editor::project_file;
use editor::render::{Decoders, Settle};
use editor::video_track::{AudioSource, MediaId, VideoTrack};
use serde_json::{Value, json};

mod catalog;
mod clips;
mod command;
mod framing;
mod jobs;
mod library;
mod selection;
mod state;
mod texts;
#[cfg(test)]
mod tests;

use command::Command;
pub use command::Problem;
use command::{Answer, problem};
pub use texts::text_picture;

/// How long a drag may rest before its next move is a new undo step: a
/// finger can hold still for a while. Not for those with `rebase`: they end
/// only when the app says so.
const DRAG_REST: Duration = Duration::from_secs(10);

/// What the app holds: the session, and what draws it.
#[derive(Default)]
pub struct Bridge {
    session: Mutex<Session>,
    preview: Mutex<Option<Decoders>>,
    painter: Painter,
}

struct Painter(CaptionPainter);

impl Default for Painter {
    fn default() -> Self {
        Self(CaptionPainter::new())
    }
}

/// A panic elsewhere is no reason to stop working: commands put things
/// back as they were.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What a command needs from files, read before it runs.
enum Files {
    None,
    Media(Vec<(PathBuf, media::MediaInfo)>, usize),
    Project(Box<project_file::Loaded>),
    Text(String),
}

impl Files {
    /// A project is only opened once.
    fn again(&self) -> Self {
        match self {
            Self::Media(files, failed) => Self::Media(files.clone(), *failed),
            Self::Text(text) => Self::Text(text.clone()),
            Self::None | Self::Project(_) => Self::None,
        }
    }
}

impl Bridge {
    /// Runs one command and returns the new state (or its answer), or what
    /// is wrong.
    pub fn command(&self, json: &str) -> Result<Value, Problem> {
        let command = Command::parse(json)?;
        match command.op() {
            "catalog" => return Ok(catalog::catalog()),
            "boxes" => return Ok(self.boxes(command.time("at")?)),
            "export_srt" => {
                let text = lock(&self.session).captions.to_srt();
                std::fs::write(command.text("path")?, text)
                    .map_err(|error| problem("cannot_save", format!("Could not save: {error}")))?;
                return Ok(json!({}));
            }
            _ => {}
        }
        let files = read_files(&command)?;
        lock(&self.session).command(&command, files)
    }

    fn boxes(&self, time: f64) -> Value {
        let (size, clips, captions, texts) = {
            let session = lock(&self.session);
            let time = session.shown(time);
            let (captions, texts) = session.items_at(time);
            (session.video.output_size(), session.clip_boxes(time), captions, texts)
        };
        let all: Vec<&Caption> = captions.iter().chain(&texts).collect();
        let (width, height) = (size.0 as f32, size.1 as f32);
        // All at once: captions in the same place stack up.
        let boxes = self.painter.0.boxes(size.0, size.1, all.iter().copied());
        let found: Vec<Option<Value>> = all
            .iter()
            .zip(boxes)
            .map(|(item, area)| {
                area.map(|area| {
                    json!({
                        "id": item.id, "rotation": area.rotation,
                        "x": area.center.0 / width, "y": area.center.1 / height,
                        "width": area.width / width, "height": area.height / height,
                    })
                })
            })
            .collect();
        let (captions, texts) = found.split_at(captions.len());
        let list = |boxes: &[Option<Value>]| boxes.iter().flatten().cloned().collect::<Vec<_>>();
        json!({ "clips": clips, "captions": list(captions), "texts": list(texts) })
    }

    /// The preview frame at `time` with captions and text drawn in, as
    /// RGBA at most `max_width` × `max_height`. Returns (width, height, pixels).
    /// While `playing`, the clips' next pictures may be begun before they are
    /// asked for; the next call without it ends that.
    pub fn render_frame(&self, time: f64, max_width: u32, max_height: u32, playing: bool) -> (u32, u32, Vec<u8>) {
        self.frame(time, (max_width, max_height), playing, false)
    }

    /// `render_frame` for a preview under a finger: going back it doesn't
    /// wait for long, but gives the nearest picture there is, until `settle`
    /// says to ask again.
    pub fn render_soon(&self, time: f64, max_width: u32, max_height: u32, playing: bool) -> (u32, u32, Vec<u8>) {
        self.frame(time, (max_width, max_height), playing, true)
    }

    /// While nobody waits for a picture: a few milliseconds of work on what
    /// may be asked for next.
    pub fn settle(&self) -> Settle {
        lock(&self.preview).as_mut().map_or(Settle::Done, Decoders::settle)
    }

    fn frame(&self, time: f64, max: (u32, u32), playing: bool, soon: bool) -> (u32, u32, Vec<u8>) {
        let (frame, shown, time, captions, texts) = {
            let session = lock(&self.session);
            let time = session.shown(time);
            let (captions, texts) = session.items_at(time);
            let video = &session.video;
            let stretch = if playing { Stretch::around(video, time, session.duration()) } else { None };
            let shown = stretch.ok_or_else(|| Moment::of(video, time));
            (video.output_size(), shown, time, captions, texts)
        };
        let (w, h) = (frame.0 as f64, frame.1 as f64);
        let scale = (max.0 as f64 / w).min(max.1 as f64 / h).min(1.0);
        let side = |length: f64| ((length * scale) as u32).max(2) & !1;
        let size = (side(w), side(h));
        let mut preview = lock(&self.preview);
        let decoders = preview.get_or_insert_with(|| Decoders::new(size, true).for_moving());
        decoders.resize(size);
        let mut pixels = match &shown {
            Ok(stretch) => decoders.play(stretch).to_vec(),
            Err(moment) if soon => decoders.render_soon(&moment.plan, &moment.overlays),
            Err(moment) => decoders.render_with(&moment.plan, &moment.overlays),
        };
        drop(preview);
        self.painter.0.draw_at(&mut pixels, size.0, size.1, captions.iter().chain(&texts), time);
        to_rgba(&mut pixels);
        (size.0, size.1, pixels)
    }

    /// A small picture of a media item, RGBA, for the library and clips.
    pub fn thumbnail(&self, media: MediaId, width: u32, height: u32) -> Option<(u32, u32, Vec<u8>)> {
        let (path, info) = self.media(media)?;
        info.video?;
        let mut decoder = media::VideoDecoder::open(&path, width, height).ok()?;
        let frame = decoder.frame_at((info.duration / 3.0).min(1.0)).ok()??;
        let mut rgba = frame.bgra;
        to_rgba(&mut rgba);
        Some((frame.width, frame.height, rgba))
    }

    pub fn waveform(&self, media: MediaId) -> Vec<f32> {
        self.media(media).and_then(|(path, _)| media::peaks(&path, 50).ok()).unwrap_or_default()
    }

    pub fn media(&self, media: MediaId) -> Option<(PathBuf, media::MediaInfo)> {
        lock(&self.session).video.asset(media).map(|asset| (asset.path.clone(), asset.info.clone()))
    }

    /// Every sound from `time` on, for a playback mix.
    pub fn audio_plan(&self, time: f64) -> Vec<AudioSource> {
        lock(&self.session).video.audio_plan(time)
    }
}

/// Android bitmaps want RGBA.
pub fn to_rgba(bgra: &mut [u8]) {
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}

fn probe(path: &Path) -> Result<media::MediaInfo, Problem> {
    media::probe(path).map_err(|error| problem("cannot_read", format!("Could not open the file: {error}")))
}

fn read_files(command: &Command) -> Result<Files, Problem> {
    let path = || command.text("path").map(PathBuf::from);
    let media = || {
        let path = path()?;
        let info = probe(&path)?;
        Ok::<_, Problem>(Files::Media(vec![(path, info)], 0))
    };
    match command.op() {
        "import" if command.has("paths") => {
            let paths: Vec<PathBuf> = command.read("paths")?;
            let mut read = Vec::new();
            let mut failed = None;
            let count = paths.len();
            for path in paths {
                match probe(&path) {
                    Ok(info) => read.push((path, info)),
                    Err(error) => failed = Some(error),
                }
            }
            match failed {
                // One odd file doesn't keep the others out.
                Some(error) if read.is_empty() => Err(error),
                _ => {
                    let bad = count - read.len();
                    Ok(Files::Media(read, bad))
                }
            }
        }
        "import" | "relink" | "voice_over" => media(),
        "replace_media" if command.has("path") => media(),
        "open" => match project_file::load(&path()?) {
            Ok(loaded) => Ok(Files::Project(Box::new(loaded))),
            Err(error) if error.contains("newer Gume") => Err(problem("newer_project", error)),
            Err(error) => Err(problem("cannot_open", error)),
        },
        "import_srt" => {
            // Old subtitle files are rarely UTF-8.
            let bytes = std::fs::read(path()?).map_err(|error| problem("cannot_read", error.to_string()))?;
            Ok(Files::Text(match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(error) => error.into_bytes().iter().map(|&byte| byte as char).collect(),
            }))
        }
        _ => Ok(Files::None),
    }
}

/// A drag being recorded as one undo step.
struct Drag {
    key: String,
    before: EditState,
    last: Instant,
}

pub struct Session {
    video: VideoTrack,
    captions: CaptionTrack,
    texts: CaptionTrack,
    history: History,
    drag: Option<Drag>,
    /// The key of the drag before. Its totals no longer have anything to
    /// start over from.
    over: Option<String>,
    clipboard: Option<selection::Clipboard>,
    /// Files that weren't found when the project was opened. By path, so that
    /// undoing a relink brings the loss back too.
    missing: Vec<PathBuf>,
    file: Option<PathBuf>,
    saved: EditState,
    jobs: jobs::Jobs,
    /// Goes up with every answer: the app tells newer from older by it.
    revision: u64,
    /// Goes up when the edit itself changes.
    edits: u64,
    /// Measures texts. The preview has its own, so neither waits for the other.
    painter: Painter,
    shrunk: Option<framing::Shrunk>,
}

fn empty() -> EditState {
    EditState {
        captions: CaptionTrack::default(),
        texts: CaptionTrack::default(),
        video: VideoTrack::default(),
    }
}

impl Default for Session {
    fn default() -> Self {
        let EditState { video, captions, texts } = empty();
        Self {
            video,
            captions,
            texts,
            history: History::default(),
            drag: None,
            over: None,
            clipboard: None,
            missing: Vec::new(),
            file: None,
            saved: empty(),
            jobs: jobs::Jobs::default(),
            revision: 0,
            edits: 0,
            painter: Painter::default(),
            shrunk: None,
        }
    }
}

impl Session {
    fn snapshot(&self) -> EditState {
        EditState { captions: self.captions.clone(), texts: self.texts.clone(), video: self.video.clone() }
    }

    fn restore(&mut self, state: EditState) {
        self.captions = state.captions;
        self.texts = state.texts;
        self.video = state.video;
    }

    /// Where the last clip, caption or text ends.
    fn duration(&self) -> f64 {
        self.video.duration().max(self.captions.duration()).max(self.texts.duration())
    }

    /// The time whose picture is shown at `time`: past the end, the last one.
    fn shown(&self, time: f64) -> f64 {
        let duration = self.duration();
        if time < duration - 1e-6 {
            return time;
        }
        (duration - 1.0 / self.video.frame_rate().max(1.0)).max(0.0)
    }

    fn items_at(&self, time: f64) -> (Vec<Caption>, Vec<Caption>) {
        let at = |track: &CaptionTrack| track.active_at(time).cloned().collect();
        (at(&self.captions), at(&self.texts))
    }

    fn command(&mut self, command: &Command, files: Files) -> Result<Value, Problem> {
        match command.op() {
            "jobs" => return Ok(self.poll_jobs()),
            "find" => return self.find(command),
            "estimate" => return self.estimate(command),
            // The finger is up.
            "end_drag" => {
                self.end_drag();
                return Ok(json!({}));
            }
            _ => {}
        }
        let key = command.optional_text("coalesce")?;
        // Files are read in their own time: a drag may be going on by now.
        if self.drag.is_some() && key.is_none() && matches!(files, Files::Media(..) | Files::Text(_)) {
            let result = self.arrive(|session| session.run(command, files.again()))?;
            return Ok(self.answer(result));
        }
        let before = self.snapshot();
        let rebase = command.flag("rebase");
        let going_on = self
            .drag
            .take_if(|drag| Some(drag.key.as_str()) == key && (rebase || drag.last.elapsed() < DRAG_REST));
        if rebase {
            match &going_on {
                Some(drag) => self.restore(drag.before.clone()),
                // The whole of it once more would come on top of what it did.
                None if key.is_some() && self.over.as_deref() == key => return Ok(self.answer(Value::Null)),
                None => {}
            }
        }
        // All or nothing, whatever goes wrong inside.
        let ran = catch_unwind(AssertUnwindSafe(|| self.run(command, files)))
            .unwrap_or_else(|_| Err(problem("crashed", "The engine stopped unexpectedly")));
        let result = match ran {
            Ok(result) => result,
            Err(error) => {
                self.restore(before);
                self.drag = going_on;
                return Err(error);
            }
        };
        let changed = !self.snapshot().same_content(&before);
        if changed {
            self.edits += 1;
        }
        if matches!(command.op(), "undo" | "redo" | "new" | "open") {
            // They keep the history themselves.
            self.end_drag();
        } else if let Some(drag) = going_on {
            self.drag = Some(Drag { last: Instant::now(), ..drag });
        } else if changed {
            self.end_drag();
            self.drag = key.map(|key| Drag { key: key.into(), before: before.clone(), last: Instant::now() });
            self.history.record(before);
        }
        Ok(self.answer(result))
    }

    fn answer(&mut self, result: Value) -> Value {
        let mut state = self.state();
        if !result.is_null() {
            state["result"] = result;
        }
        state
    }

    fn end_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.over = Some(drag.key);
        }
    }

    /// An edit that comes by itself, from a job or a file just read, as an
    /// undo step of its own. In the middle of a drag it goes in before that
    /// drag, whose next move may start over from there.
    fn arrive(&mut self, change: impl Fn(&mut Self) -> Answer) -> Answer {
        let now = self.snapshot();
        let drag = self.drag.take();
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let Some(drag) = &drag else { return Ok((change(self)?, None)) };
            self.restore(drag.before.clone());
            self.keep_selection(&change)?;
            let under = self.snapshot();
            self.restore(now.clone());
            Ok((self.keep_selection(&change)?, Some(under)))
        }));
        let (result, under) = match ran.unwrap_or_else(|_| Err(problem("crashed", "The engine stopped unexpectedly"))) {
            Ok(done) => done,
            Err(error) => {
                self.restore(now);
                self.drag = drag;
                return Err(error);
            }
        };
        if !self.snapshot().same_content(&now) {
            self.edits += 1;
            self.history.record(under.clone().unwrap_or(now));
            self.drag = drag.zip(under).map(|(drag, before)| Drag { before, ..drag });
        } else {
            self.drag = drag;
        }
        Ok(result)
    }

    fn run(&mut self, command: &Command, files: Files) -> Answer {
        match command.op() {
            "state" => {}
            "undo" => {
                let current = self.snapshot();
                if let Some(state) = self.history.undo(current) {
                    self.restore(state);
                }
            }
            "redo" => {
                let current = self.snapshot();
                if let Some(state) = self.history.redo(current) {
                    self.restore(state);
                }
            }
            "new" => self.start_with(empty(), None, Vec::new()),
            "open" => {
                if let Files::Project(loaded) = files {
                    let path = PathBuf::from(command.text("path")?);
                    self.start_with(loaded.state, Some(path), loaded.missing);
                }
            }
            "save" => {
                let path = PathBuf::from(command.text("path")?);
                project_file::save(&path, &self.snapshot(), None).map_err(|error| problem("cannot_save", error))?;
                self.saved = self.snapshot();
                self.file = Some(path);
            }
            "import_srt" => {
                let Files::Text(text) = files else { return Ok(Value::Null) };
                let cues = srt::parse(&text);
                if cues.is_empty() {
                    return Err(problem("cannot_read", "There are no captions in that file"));
                }
                self.captions.replace_all(cues);
                self.settle_captions(&self.caption_ids());
            }
            "aspect" => {
                let wanted = command.text("value")?;
                let aspect = editor::video_track::Aspect::ALL
                    .into_iter()
                    .find(|aspect| aspect.label() == wanted)
                    .ok_or_else(|| command::unknown("aspect", wanted))?;
                self.video.set_aspect(aspect);
            }
            op => {
                // Each says `None` to what isn't its own.
                let answer = match self.library_command(op, command, files)? {
                    None => match self.clip_command(op, command)? {
                        None => match self.selection_command(op, command)? {
                            None => match self.text_command(op, command)? {
                                None => self.job_command(op, command)?,
                                answer => answer,
                            },
                            answer => answer,
                        },
                        answer => answer,
                    },
                    answer => answer,
                };
                return answer.ok_or_else(|| problem("bad_command", format!("unknown command {op}")));
            }
        }
        Ok(Value::Null)
    }

    /// Another project takes over: jobs for the old one mustn't end in it.
    fn start_with(&mut self, state: EditState, file: Option<PathBuf>, missing: Vec<MediaId>) {
        self.jobs.stop();
        self.restore(state);
        self.history = History::default();
        self.drag = None;
        let lost = missing.iter().filter_map(|id| self.video.asset(*id));
        self.missing = lost.map(|asset| asset.path.clone()).collect();
        self.saved = self.snapshot();
        self.file = file;
    }
}
