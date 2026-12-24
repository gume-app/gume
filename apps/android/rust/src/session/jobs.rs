//! Work that takes a while, on threads of its own: export, captions, model
//! downloads, loudness and beats. The app asks `jobs` now and then, which
//! also brings finished results into the edit.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use editor::autocaption::{self, Cue, Language, Quality};
use editor::cutout::{self, DownloadEvent};
use editor::export::{
    self, ExportEvent, ExportFormat, ExportJob, ExportOptions, ExportQuality, GifSize, OutputOptions, Resolution,
};
use editor::sound::Sound;
use editor::video_track::{CaptionSource, ClipId, MediaId};
use flume::{Receiver, TryRecvError};
use serde_json::{Value, json};

use super::command::{Answer, Command, Handled, Problem, named, problem};
use super::Session;

/// How something in the background is getting on.
#[derive(Default)]
struct Progress {
    fraction: f32,
    cancel: Arc<AtomicBool>,
    /// "code: text" when it failed.
    done: Option<Result<(), String>>,
}

impl Progress {
    fn is_running(&self) -> bool {
        self.done.is_none()
    }

    fn error(&self) -> Option<&String> {
        self.done.as_ref().and_then(|done| done.as_ref().err())
    }
}

/// Stops the thread too when the job is dropped.
impl Drop for Progress {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

struct Export {
    progress: Progress,
    events: Receiver<ExportEvent>,
    path: PathBuf,
}

struct Captions {
    progress: Progress,
    events: Receiver<autocaption::Event>,
    stage: &'static str,
    /// The stretch of the timeline listened to.
    span: (f64, f64),
    source: CaptionSource,
    count: usize,
}

struct Download {
    progress: Progress,
    events: Receiver<autocaption::Event>,
    quality: Quality,
}

/// Of what fine background removal needs.
struct CutoutDownload {
    progress: Progress,
    events: Receiver<DownloadEvent>,
    quality: cutout::Quality,
}

/// Clips whose loudness is being measured together, with their files: ids
/// are reused after undoing an import.
struct Measuring {
    clips: Vec<(ClipId, PathBuf)>,
    gains: Receiver<Vec<Result<f32, String>>>,
}

/// The rhythm of one media file. Not part of the edit: it is only shown.
struct Beats {
    path: PathBuf,
    shown: bool,
    /// `None` while listening for them.
    times: Option<Vec<f64>>,
    found: Receiver<Result<Vec<f64>, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Beats {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub(super) struct Jobs {
    export: Option<Export>,
    captions: Option<Captions>,
    model: Option<Download>,
    cutout_model: Option<CutoutDownload>,
    measuring: Vec<Measuring>,
    beats: HashMap<MediaId, Beats>,
    /// To tell the user, once.
    notes: Vec<Value>,
}

impl Jobs {
    pub(super) fn stop(&mut self) {
        *self = Self::default();
    }

    fn is_busy(&self) -> bool {
        self.export.as_ref().is_some_and(|job| job.progress.is_running())
            || self.captions.as_ref().is_some_and(|job| job.progress.is_running())
            || self.model.as_ref().is_some_and(|job| job.progress.is_running())
            || self.cutout_model.as_ref().is_some_and(|job| job.progress.is_running())
            || !self.measuring.is_empty()
            || self.beats.values().any(|beats| beats.times.is_none())
    }
}

/// The engine's own words, behind a code the app can translate.
fn coded(error: &str) -> String {
    let lower = error.to_lowercase();
    let code = if lower.contains("cancelled") {
        "cancelled"
    // Its words speak of a download too.
    } else if error == cutout::FINE_MODEL_MISSING {
        "fine_model_missing"
    } else if lower.contains("could not save") {
        "cannot_save"
    } else if lower.contains("download") {
        "download"
    } else if lower.contains("no sound") {
        "no_sound"
    } else if lower.contains("timeline is empty") {
        "empty_timeline"
    } else if lower.contains("range is empty") {
        "empty_range"
    } else {
        "failed"
    };
    format!("{code}: {error}")
}

/// Runs `work` on a thread; what it returns arrives on the channel, or the
/// channel closes when it crashed.
fn in_background<T: Send + 'static>(name: &str, work: impl FnOnce() -> T + Send + 'static) -> Result<Receiver<T>, Problem> {
    let (sender, receiver) = flume::bounded(1);
    let started = std::thread::Builder::new().name(name.into()).spawn(move || drop(sender.send(work())));
    started.map(|_| receiver).map_err(|error| problem("failed", error.to_string()))
}

fn busy() -> Problem {
    problem("busy", "One is running already")
}

impl Session {
    pub(super) fn job_command(&mut self, op: &str, command: &Command) -> Handled {
        let answer = match op {
            "export" => self.start_export(command)?,
            "captions" => self.start_captions(command)?,
            "download_model" => {
                if self.jobs.model.as_ref().is_some_and(|job| job.progress.is_running()) {
                    return Err(busy());
                }
                let quality = command.choice("quality", &Quality::ALL)?;
                let progress = Progress::default();
                let events = autocaption::spawn_download(quality, progress.cancel.clone());
                self.jobs.model = Some(Download { progress, events, quality });
                json!({})
            }
            "download_cutout_model" => {
                if self.jobs.cutout_model.as_ref().is_some_and(|job| job.progress.is_running()) {
                    return Err(busy());
                }
                let quality = command.choice_or("quality", &cutout::Quality::ALL, cutout::Quality::Fine)?;
                let progress = Progress::default();
                let events = cutout::spawn_download(quality, progress.cancel.clone());
                self.jobs.cutout_model = Some(CutoutDownload { progress, events, quality });
                json!({})
            }
            "normalize" => self.normalize(command)?,
            "beats" => self.show_beats(command)?,
            "cancel" => {
                let progress = match command.text("job")? {
                    "export" => self.jobs.export.as_ref().map(|job| &job.progress),
                    "captions" => self.jobs.captions.as_ref().map(|job| &job.progress),
                    "model" => self.jobs.model.as_ref().map(|job| &job.progress),
                    "cutout_model" => self.jobs.cutout_model.as_ref().map(|job| &job.progress),
                    other => return Err(super::command::unknown("job", other)),
                };
                if let Some(progress) = progress {
                    progress.cancel.store(true, Ordering::SeqCst);
                }
                Value::Null
            }
            // Also one still running: dropping it stops it.
            "clear" => {
                match command.text("job")? {
                    "export" => self.jobs.export = None,
                    "captions" => self.jobs.captions = None,
                    "model" => self.jobs.model = None,
                    "cutout_model" => self.jobs.cutout_model = None,
                    other => return Err(super::command::unknown("job", other)),
                }
                Value::Null
            }
            _ => return Ok(None),
        };
        Ok(Some(answer))
    }

    /// How the jobs are getting on. Finished ones come into the edit here.
    pub(super) fn poll_jobs(&mut self) -> Value {
        self.poll_export();
        self.poll_model();
        self.poll_cutout_model();
        let changed = [self.poll_captions(), self.poll_loudness(), self.poll_beats()];
        if changed.contains(&true) {
            self.revision += 1;
        }
        let export = self.jobs.export.as_ref().map(|job| {
            json!({
                "progress": job.progress.fraction, "done": !job.progress.is_running(),
                "error": job.progress.error(), "path": job.path.display().to_string(),
            })
        });
        let captions = self.jobs.captions.as_ref().map(|job| {
            json!({
                "stage": job.stage, "progress": job.progress.fraction, "done": !job.progress.is_running(),
                "error": job.progress.error(), "count": job.count,
            })
        });
        let model = self.jobs.model.as_ref().map(|job| {
            json!({
                "quality": named(&job.quality), "progress": job.progress.fraction,
                "done": !job.progress.is_running(), "error": job.progress.error(),
            })
        });
        let cutout_model = self.jobs.cutout_model.as_ref().map(|job| {
            json!({
                "quality": named(&job.quality), "progress": job.progress.fraction,
                "done": !job.progress.is_running(), "error": job.progress.error(),
            })
        });
        json!({
            "export": export, "captions": captions, "model": model, "cutout_model": cutout_model,
            "busy": self.jobs.is_busy(),
            "notes": std::mem::take(&mut self.jobs.notes), "revision": self.revision,
        })
    }

    // --- Export -----------------------------------------------------------

    fn export_options(&self, command: &Command) -> Result<(ExportOptions, OutputOptions), Problem> {
        let whole = |name: &str| -> Result<Option<u32>, Problem> {
            if command.has(name) { command.read(name).map(Some) } else { Ok(None) }
        };
        let usual = OutputOptions::default();
        let options = ExportOptions {
            resolution: command.choice_or("resolution", &Resolution::ALL, Resolution::P1080)?,
            frame_rate: whole("frame_rate")?.map(|rate| rate.clamp(1, 120)),
            quality: command.choice_or("quality", &ExportQuality::ALL, ExportQuality::Recommended)?,
        };
        let output = OutputOptions {
            format: command.choice_or("format", &ExportFormat::ALL, usual.format)?,
            range: if command.has("range") { Some(command.read("range")?) } else { None },
            video_bit_rate: whole("video_bit_rate")?.map(|rate| rate.clamp(100_000, 200_000_000)),
            audio_bit_rate: whole("audio_bit_rate")?.unwrap_or(usual.audio_bit_rate).clamp(32_000, 512_000),
            gif_size: command.choice_or("gif_size", &GifSize::ALL, usual.gif_size)?,
            gif_frame_rate: whole("gif_frame_rate")?.unwrap_or(usual.gif_frame_rate).clamp(1, 50),
        };
        Ok((options, output))
    }

    pub(super) fn estimate(&self, command: &Command) -> Answer {
        let (options, output) = self.export_options(command)?;
        let bytes = export::estimated_output_size(&self.video, options, &output, self.duration());
        let settings = export::encode_settings(&self.video, options);
        Ok(json!({
            "bytes": bytes.max(0.0) as u64, "width": settings.width, "height": settings.height,
            "frame_rate": settings.frame_rate,
            // The export would fail: the app offers the download first.
            "needs_fine_model": export::needs_fine_model(&self.video, &output),
        }))
    }

    fn start_export(&mut self, command: &Command) -> Answer {
        if self.jobs.export.as_ref().is_some_and(|job| job.progress.is_running()) {
            return Err(busy());
        }
        let duration = self.duration();
        if duration <= 0.0 {
            return Err(problem("empty_timeline", "The timeline is empty"));
        }
        let (options, output) = self.export_options(command)?;
        let path = PathBuf::from(command.text("path")?);
        // Writing over a clip's own file would destroy it.
        if self.video.media().iter().any(|asset| asset.path == path) || self.file.as_ref() == Some(&path) {
            return Err(problem("cannot_save", "That file is used in the project"));
        }
        let job = ExportJob {
            video: self.video.clone(),
            captions: self.captions.clone(),
            texts: self.texts.clone(),
            duration,
            options,
        };
        let progress = Progress::default();
        let events = export::spawn_as(job, output, path.clone(), progress.cancel.clone());
        self.jobs.export = Some(Export { progress, events, path });
        Ok(json!({}))
    }

    fn poll_export(&mut self) {
        let Some(job) = &mut self.jobs.export else { return };
        while job.progress.is_running() {
            match job.events.try_recv() {
                Ok(ExportEvent::Progress(fraction)) => job.progress.fraction = fraction,
                Ok(ExportEvent::Done { .. }) => {
                    job.progress.fraction = 1.0;
                    job.progress.done = Some(Ok(()));
                }
                Ok(ExportEvent::Failed(error)) => job.progress.done = Some(Err(coded(&error))),
                Err(TryRecvError::Empty) => break,
                // The thread ended without a word.
                Err(TryRecvError::Disconnected) => job.progress.done = Some(Err(crashed())),
            }
        }
    }

    // --- Captions ---------------------------------------------------------

    fn caption_source(&self, command: &Command) -> Result<CaptionSource, Problem> {
        if !command.has("source") {
            return Ok(CaptionSource::All);
        }
        let source = command.value("source")?;
        let id = match source.as_str() {
            Some("all") => return Ok(CaptionSource::All),
            Some("main") => return Ok(CaptionSource::Main),
            Some(id) => id.parse().ok(),
            None => source.as_u64(),
        };
        match id {
            Some(id) if self.video.lanes().iter().any(|lane| lane.id == id) => Ok(CaptionSource::Lane(id)),
            Some(id) if self.video.track_of(id).is_some() => Ok(CaptionSource::Clip(id)),
            _ => Err(problem("no_clip", "That clip is gone")),
        }
    }

    fn start_captions(&mut self, command: &Command) -> Answer {
        if self.jobs.captions.as_ref().is_some_and(|job| job.progress.is_running()) {
            return Err(busy());
        }
        let quality = command.choice_or("quality", &Quality::ALL, Quality::Better)?;
        let language = Language::from_code(command.optional_text("language")?.unwrap_or("auto"));
        let source = self.caption_source(command)?;
        let plan = self.video.transcription_plan(source).ok_or_else(|| problem("no_sound", "No sound to listen to"))?;
        let progress = Progress::default();
        let span = (plan.start, plan.end);
        let events = autocaption::spawn(plan.sources, span.1 - span.0, quality, language, progress.cancel.clone());
        self.jobs.captions = Some(Captions { progress, events, stage: "starting", span, source, count: 0 });
        Ok(json!({}))
    }

    fn poll_captions(&mut self) -> bool {
        let Some(job) = &mut self.jobs.captions else { return false };
        let mut arrived = None;
        while job.progress.is_running() && arrived.is_none() {
            match job.events.try_recv() {
                Ok(autocaption::Event::Downloading(fraction)) => {
                    (job.stage, job.progress.fraction) = ("downloading", fraction);
                }
                Ok(autocaption::Event::Reading) => (job.stage, job.progress.fraction) = ("reading", 0.0),
                Ok(autocaption::Event::Transcribing(fraction)) => {
                    (job.stage, job.progress.fraction) = ("listening", fraction);
                }
                // Called off while the last words were being written.
                Ok(autocaption::Event::Done(_)) if job.progress.cancel.load(Ordering::SeqCst) => {
                    job.progress.done = Some(Err(coded("Cancelled")));
                }
                Ok(autocaption::Event::Done(cues)) => arrived = Some(cues),
                Ok(autocaption::Event::Failed(error)) => job.progress.done = Some(Err(coded(&error))),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => job.progress.done = Some(Err(crashed())),
            }
        }
        let Some(cues) = arrived else { return false };
        let (span, source) = (job.span, job.source);
        let cues: Vec<Cue> = cues
            .into_iter()
            .map(|(start, end, text)| (start + span.0, (end + span.0).min(span.1), text))
            .filter(|(start, end, _)| start < end)
            .collect();
        (job.count, job.progress.fraction) = (cues.len(), 1.0);
        job.progress.done = Some(Ok(()));
        self.bring_captions(cues, span, source);
        true
    }

    pub(super) fn bring_captions(&mut self, cues: Vec<Cue>, span: (f64, f64), source: CaptionSource) {
        let arrived = self.arrive(|session| {
            let before = session.caption_ids();
            if source == CaptionSource::All {
                session.captions.replace_all(cues.clone());
            } else {
                session.captions.replace_range(span.0, span.1, cues.clone());
            }
            let new: Vec<_> = session.caption_ids().into_iter().filter(|id| !before.contains(id)).collect();
            session.settle_captions(&new);
            Ok(Value::Null)
        });
        self.note_failure(arrived);
    }

    fn poll_model(&mut self) {
        let Some(job) = &mut self.jobs.model else { return };
        while job.progress.is_running() {
            match job.events.try_recv() {
                Ok(autocaption::Event::Downloading(fraction)) => job.progress.fraction = fraction,
                Ok(autocaption::Event::Done(_)) => {
                    job.progress.fraction = 1.0;
                    job.progress.done = Some(Ok(()));
                }
                Ok(autocaption::Event::Failed(error)) => job.progress.done = Some(Err(coded(&error))),
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => job.progress.done = Some(Err(crashed())),
            }
        }
    }

    fn poll_cutout_model(&mut self) {
        let Some(job) = &mut self.jobs.cutout_model else { return };
        while job.progress.is_running() {
            match job.events.try_recv() {
                Ok(DownloadEvent::Progress(fraction)) => job.progress.fraction = fraction,
                Ok(DownloadEvent::Done) => {
                    job.progress.fraction = 1.0;
                    job.progress.done = Some(Ok(()));
                }
                Ok(DownloadEvent::Failed(error)) => job.progress.done = Some(Err(coded(&error))),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => job.progress.done = Some(Err(crashed())),
            }
        }
    }

    // --- Loudness ---------------------------------------------------------

    pub(super) fn is_measuring(&self, clip: ClipId) -> bool {
        self.jobs.measuring.iter().flat_map(|group| &group.clips).any(|(id, _)| *id == clip)
    }

    /// Of any clip: its media, where in it the clip starts, how long it is
    /// on the timeline, and its speed.
    fn clip_source(&self, id: ClipId) -> Option<(MediaId, f64, f64, f64)> {
        if let Some((_, clip)) = self.video.lane_clip(id) {
            return Some((clip.media, clip.source_start, clip.duration, clip.speed));
        }
        let clip = self.video.placed().find(|placed| placed.clip.id == id)?.clip;
        Some((clip.media, clip.source_start, clip.duration, clip.speed))
    }

    /// The part of its file a clip plays: path, start and seconds.
    fn heard_stretch(&self, id: ClipId) -> Option<(PathBuf, f64, f64)> {
        let (media, start, duration, speed) = self.clip_source(id)?;
        let asset = self.video.asset(media).filter(|asset| asset.info.has_audio)?;
        Some((asset.path.clone(), start, duration * speed))
    }

    fn normalize(&mut self, command: &Command) -> Answer {
        let on = command.switch("on")?;
        let clips = self.clips(command)?;
        if !on {
            self.forget_measuring(&clips);
            for id in clips {
                if let Some(sound) = self.video.sound(id) {
                    self.video.set_sound(id, Sound { normalize: false, ..sound });
                }
            }
            return Ok(Value::Null);
        }
        let waiting = clips.into_iter().filter(|id| !self.is_measuring(*id));
        let stretches: Vec<_> = waiting.filter_map(|id| Some((id, self.heard_stretch(id)?))).collect();
        if stretches.is_empty() {
            return if self.is_measuring(command.id("id")?) {
                Ok(Value::Null)
            } else {
                Err(problem("no_sound", "This clip has no sound to measure"))
            };
        }
        let clips = stretches.iter().map(|(id, (path, ..))| (*id, path.clone())).collect();
        let gains = in_background("loudness", move || {
            let gain = |(_, (path, start, seconds)): (ClipId, (PathBuf, f64, f64))| {
                editor::loudness::normalize_gain(&path, start, seconds)
            };
            stretches.into_iter().map(gain).collect()
        })?;
        self.jobs.measuring.push(Measuring { clips, gains });
        Ok(Value::Null)
    }

    /// Evening out was turned off: what is still being measured mustn't turn
    /// it back on.
    pub(super) fn forget_measuring(&mut self, clips: &[ClipId]) {
        for group in &mut self.jobs.measuring {
            group.clips.iter_mut().filter(|(id, _)| clips.contains(id)).for_each(|(id, _)| *id = 0);
        }
    }

    fn poll_loudness(&mut self) -> bool {
        let mut measured = Vec::new();
        let mut ended = false;
        self.jobs.measuring.retain(|group| match group.gains.try_recv() {
            Err(TryRecvError::Empty) => true,
            gains => {
                ended = true;
                let gains = gains.unwrap_or_else(|_| vec![Err("it stopped unexpectedly".into()); group.clips.len()]);
                measured.extend(group.clips.iter().cloned().zip(gains));
                false
            }
        });
        // Gone, or another clip by now.
        measured.retain(|((id, path), _)| self.heard_stretch(*id).is_some_and(|(now, ..)| now == *path));
        let failed = measured.iter().rev().find_map(|(_, gain)| gain.as_ref().err());
        if let Some(error) = failed {
            self.note(&coded(error));
        }
        let arrived = self.arrive(|session| {
            for ((id, _), gain) in &measured {
                if let (Ok(gain), Some(sound)) = (gain, session.video.sound(*id)) {
                    session.video.set_sound(*id, Sound { normalize: true, normalize_gain: *gain, ..sound });
                }
            }
            Ok(Value::Null)
        });
        self.note_failure(arrived);
        ended
    }

    fn note_failure(&mut self, arrived: Answer) {
        if let Err(problem) = arrived {
            self.jobs.notes.push(json!({ "code": problem.code, "text": problem.text }));
        }
    }

    fn note(&mut self, coded: &str) {
        let (code, text) = coded.split_once(": ").unwrap_or(("failed", coded));
        self.jobs.notes.push(json!({ "code": code, "text": text }));
    }

    // --- Beats ------------------------------------------------------------

    fn show_beats(&mut self, command: &Command) -> Answer {
        let id = self.any_clip(command)?;
        let on = command.switch("on")?;
        let (media, ..) = self.clip_source(id).ok_or_else(|| problem("no_clip", "That clip is gone"))?;
        let (path, ..) = self.heard_stretch(id).ok_or_else(|| problem("no_sound", "This clip has no sound"))?;
        // Another file may have this id by now.
        if self.jobs.beats.get(&media).is_some_and(|beats| beats.path != path) {
            self.jobs.beats.remove(&media);
        }
        match self.jobs.beats.get_mut(&media) {
            Some(beats) if on || beats.times.is_some() => beats.shown = on,
            // Not found yet, and not wanted any more.
            Some(_) => drop(self.jobs.beats.remove(&media)),
            None if on => {
                let cancel = Arc::new(AtomicBool::new(false));
                let found = in_background("beats", {
                    let (path, cancel) = (path.clone(), cancel.clone());
                    move || editor::beats::detect(&path, &cancel)
                })?;
                self.jobs.beats.insert(media, Beats { path, shown: true, times: None, found, cancel });
            }
            None => {}
        }
        Ok(Value::Null)
    }

    fn poll_beats(&mut self) -> bool {
        let mut notes = Vec::new();
        let mut changed = false;
        self.jobs.beats.retain(|_, beats| {
            if beats.times.is_some() {
                return true;
            }
            let found = match beats.found.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Err("it stopped unexpectedly".to_string()),
                Ok(found) => found,
            };
            changed = true;
            match found {
                Ok(times) if times.is_empty() => {
                    notes.push(json!({ "code": "no_beat", "text": "No steady beat found in this sound" }));
                    false
                }
                Ok(times) => {
                    notes.push(json!({ "code": "beats_found", "count": times.len() }));
                    beats.times = Some(times);
                    true
                }
                Err(error) => {
                    notes.push(json!({ "code": "failed", "text": error }));
                    false
                }
            }
        });
        self.jobs.notes.extend(notes);
        changed
    }

    fn beats_of(&self, media: MediaId) -> Option<&Beats> {
        let beats = self.jobs.beats.get(&media).filter(|beats| beats.shown)?;
        // An id is reused after undoing an import.
        self.video.asset(media).is_some_and(|asset| asset.path == beats.path).then_some(beats)
    }

    pub(super) fn is_finding_beats(&self, media: MediaId) -> bool {
        self.beats_of(media).is_some_and(|beats| beats.times.is_none())
    }

    /// Whether they are shown for the clip's file: a clip may have none in
    /// its own stretch.
    pub(super) fn shows_beats(&self, media: MediaId) -> bool {
        self.beats_of(media).is_some()
    }

    /// The beats a clip shows, in timeline seconds from its start (last to
    /// first when it plays backwards).
    pub(super) fn clip_beats(&self, id: ClipId) -> Vec<f64> {
        let Some((media, source_start, duration, speed)) = self.clip_source(id) else {
            return Vec::new();
        };
        let Some(times) = self.beats_of(media).and_then(|beats| beats.times.as_ref()) else {
            return Vec::new();
        };
        let backwards = self.video.is_reversed(id);
        let into = times.iter().map(|beat| {
            let at = (beat - source_start) / speed;
            if backwards { duration - at } else { at }
        });
        into.filter(|at| (0.0..duration).contains(at)).collect()
    }
}

fn crashed() -> String {
    "crashed: it stopped unexpectedly".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_wrong_with_the_fine_model_has_its_code() {
        for (error, code) in [
            (cutout::FINE_MODEL_MISSING, "fine_model_missing"),
            ("Cancelled", "cancelled"),
            ("Could not download the background removal model: timeout", "download"),
            ("Download interrupted: reset", "download"),
            ("The downloaded background removal model is damaged (checksum mismatch); try again", "download"),
            ("Could not save the background removal model: No space left on device", "cannot_save"),
        ] {
            assert_eq!(coded(error), format!("{code}: {error}"));
        }
    }
}
