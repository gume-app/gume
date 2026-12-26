//! Renders the timeline (or a stretch of it) to an MP4: each frame is the
//! video under it (fit and centered on black) with its captions drawn on
//! top, and the sound is the video track's audio, as playback hears it.
//! Also to a GIF, one picture, or the sound alone.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use media::{EncodeSettings, Encoder, GifEncoder, Streams, VideoCodec};

use crate::ahead::Moment;
use crate::mixer::TrackAudio;
use crate::caption_render::CaptionPainter;
use crate::captions::CaptionTrack;
use crate::cutout::{FINE_MODEL_MISSING, Quality};
use crate::record::WavWriter;
use crate::render::Decoders;
use crate::video_track::VideoTrack;

const SAMPLE_RATE: u32 = 48_000;
const AUDIO_BIT_RATE: f64 = 192_000.0;

/// Output height (or width, for portrait) of an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// The project's own frame size.
    Source,
    P720,
    P1080,
    P1440,
    P2160,
}

impl Resolution {
    pub const ALL: [Self; 5] = [Self::P720, Self::P1080, Self::P1440, Self::P2160, Self::Source];

    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "Same as video",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "2K",
            Self::P2160 => "4K",
        }
    }

    fn short_side(self) -> Option<u32> {
        match self {
            Self::Source => None,
            Self::P720 => Some(720),
            Self::P1080 => Some(1080),
            Self::P1440 => Some(1440),
            Self::P2160 => Some(2160),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportQuality {
    Smaller,
    Recommended,
    Higher,
}

impl ExportQuality {
    pub const ALL: [Self; 3] = [Self::Smaller, Self::Recommended, Self::Higher];

    pub fn label(self) -> &'static str {
        match self {
            Self::Smaller => "Smaller file",
            Self::Recommended => "Recommended",
            Self::Higher => "Higher quality",
        }
    }

    fn bits_per_pixel(self) -> f32 {
        match self {
            Self::Smaller => 0.08,
            Self::Recommended => 0.15,
            Self::Higher => 0.25,
        }
    }
}

/// Frame rates offered; `None` keeps the video's own.
pub const FRAME_RATES: [Option<u32>; 6] = [None, Some(24), Some(25), Some(30), Some(50), Some(60)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    pub resolution: Resolution,
    pub frame_rate: Option<u32>,
    pub quality: ExportQuality,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            resolution: Resolution::P1080,
            frame_rate: None,
            quality: ExportQuality::Recommended,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportFormat {
    #[default]
    Mp4,
    /// Smaller files at the same quality, where the system can write them.
    Hevc,
    M4a,
    Wav,
    Gif,
    /// One frame.
    Png,
}

impl ExportFormat {
    pub const ALL: [Self; 6] = [Self::Mp4, Self::Hevc, Self::M4a, Self::Wav, Self::Gif, Self::Png];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4 (H.264)",
            Self::Hevc => "MP4 (HEVC)",
            Self::M4a => "Audio only (M4A)",
            Self::Wav => "Audio only (WAV)",
            Self::Gif => "GIF",
            Self::Png => "Current frame (PNG)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 | Self::Hevc => "mp4",
            Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Gif => "gif",
            Self::Png => "png",
        }
    }

    /// Whether this computer can write it. The first call for HEVC tries
    /// the encoder, which may take a moment.
    pub fn is_available(self) -> bool {
        self != Self::Hevc || media::hevc_available()
    }

    pub fn has_sound(self) -> bool {
        !matches!(self, Self::Gif | Self::Png)
    }

    pub fn has_picture(self) -> bool {
        !matches!(self, Self::M4a | Self::Wav)
    }
}

/// The longer side of a GIF: they get huge fast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GifSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl GifSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "Small (320 px)",
            Self::Medium => "Medium (480 px)",
            Self::Large => "Large (640 px)",
        }
    }

    fn long_side(self) -> u32 {
        match self {
            Self::Small => 320,
            Self::Medium => 480,
            Self::Large => 640,
        }
    }
}

pub const GIF_FRAME_RATES: [u32; 3] = [10, 15, 20];
/// Video bit rates offered, in bits per second; `None` follows the quality.
pub const VIDEO_BIT_RATES: [Option<u32>; 7] = [
    None,
    Some(4_000_000),
    Some(8_000_000),
    Some(12_000_000),
    Some(20_000_000),
    Some(40_000_000),
    Some(80_000_000),
];
/// M4A and MP4 sound, in bits per second.
pub const AUDIO_BIT_RATES: [u32; 4] = [128_000, 192_000, 256_000, 320_000];

/// What kind of file to write, and how much of the timeline. The default is
/// what `spawn` does: all of it, as an MP4.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutputOptions {
    pub format: ExportFormat,
    /// Timeline seconds, start and end; `None` is everything. A PNG is the
    /// frame at the start.
    pub range: Option<(f64, f64)>,
    /// MP4 only: `None` follows `ExportOptions::quality`.
    pub video_bit_rate: Option<u32>,
    pub audio_bit_rate: u32,
    pub gif_size: GifSize,
    pub gif_frame_rate: u32,
}

impl Default for OutputOptions {
    fn default() -> Self {
        Self {
            format: ExportFormat::Mp4,
            range: None,
            video_bit_rate: None,
            audio_bit_rate: AUDIO_BIT_RATE as u32,
            gif_size: GifSize::Medium,
            gif_frame_rate: 15,
        }
    }
}

impl OutputOptions {
    /// The stretch exported of a timeline this long: (start, end).
    pub fn span(&self, duration: f64) -> (f64, f64) {
        let (start, end) = self.range.unwrap_or((0.0, duration));
        let start = start.clamp(0.0, duration.max(0.0));
        (start, end.clamp(start, duration.max(0.0)))
    }

    /// What the video encoder is asked for: HEVC needs about 60 % of the
    /// bits for the same quality.
    fn bit_rate(&self, settings: &EncodeSettings) -> f64 {
        let pixels = settings.width as f64 * settings.height as f64 * settings.frame_rate as f64;
        let share = if self.format == ExportFormat::Hevc { 0.6 } else { 1.0 };
        self.video_bit_rate
            .map_or(pixels * settings.bits_per_pixel as f64 * share, f64::from)
    }
}

/// Like `estimated_size`, for any kind of file and stretch of the timeline.
/// `duration` is the whole timeline's. GIF and PNG depend a lot on the
/// picture: a rough middle.
pub fn estimated_output_size(video: &VideoTrack, options: ExportOptions, output: &OutputOptions, duration: f64) -> f64 {
    let (start, end) = output.span(duration);
    let seconds = end - start;
    let settings = encode_settings(video, options);
    let audio = output.audio_bit_rate as f64;
    match output.format {
        ExportFormat::Mp4 | ExportFormat::Hevc => (output.bit_rate(&settings) + audio) * seconds / 8.0,
        ExportFormat::M4a => audio * seconds / 8.0,
        ExportFormat::Wav => SAMPLE_RATE as f64 * 4.0 * seconds,
        ExportFormat::Gif => {
            let (width, height) = gif_dimensions(video, output.gif_size);
            width as f64 * height as f64 * 0.5 * output.gif_frame_rate.clamp(1, 50) as f64 * seconds
        }
        ExportFormat::Png => settings.width as f64 * settings.height as f64 * 1.5,
    }
}

fn gif_dimensions(video: &VideoTrack, size: GifSize) -> (u32, u32) {
    let (width, height) = video.output_size();
    let scale = (size.long_side() as f64 / width.max(height).max(1) as f64).min(1.0);
    let side = |length: u32| ((length as f64 * scale).round() as u32).max(2) & !1;
    (side(width), side(height))
}

/// The encoder settings for exporting `video` with `options`.
pub fn encode_settings(video: &VideoTrack, options: ExportOptions) -> EncodeSettings {
    let (base_width, base_height) = video.output_size();
    let (width, height) = match options.resolution.short_side() {
        Some(short) => {
            let scale = short as f64 / base_width.min(base_height) as f64;
            (
                (base_width as f64 * scale).round() as u32,
                (base_height as f64 * scale).round() as u32,
            )
        }
        None => (base_width, base_height),
    };
    EncodeSettings {
        width: width.max(2) & !1,
        height: height.max(2) & !1,
        frame_rate: options
            .frame_rate
            .unwrap_or_else(|| video.frame_rate().round().clamp(1.0, 60.0) as u32),
        sample_rate: SAMPLE_RATE,
        bits_per_pixel: options.quality.bits_per_pixel(),
    }
}

/// About how big the file will be, in bytes.
pub fn estimated_size(settings: &EncodeSettings, duration: f64) -> f64 {
    let video = settings.width as f64
        * settings.height as f64
        * settings.frame_rate as f64
        * settings.bits_per_pixel as f64;
    (video + AUDIO_BIT_RATE) * duration / 8.0
}

pub enum ExportEvent {
    Progress(f32),
    Done { encoder: &'static str },
    Failed(String),
}

/// A snapshot of the project to render.
pub struct ExportJob {
    pub video: VideoTrack,
    pub captions: CaptionTrack,
    pub texts: CaptionTrack,
    pub duration: f64,
    pub options: ExportOptions,
}

pub fn spawn(
    job: ExportJob,
    path: PathBuf,
    cancel: Arc<AtomicBool>,
) -> flume::Receiver<ExportEvent> {
    spawn_as(job, OutputOptions::default(), path, cancel)
}

/// Like `spawn`, choosing the kind of file and the stretch of the timeline.
pub fn spawn_as(
    job: ExportJob,
    output: OutputOptions,
    path: PathBuf,
    cancel: Arc<AtomicBool>,
) -> flume::Receiver<ExportEvent> {
    let (events, receiver) = flume::unbounded();
    std::thread::Builder::new()
        .name("export".into())
        .spawn(move || {
            let result = check(&job, &output).and_then(|()| {
                // Written beside the file and put in its place once whole:
                // what was there stays if this fails or is cancelled.
                let (path, unfinished) = places(&path)?;
                let _note = Note::write(&unfinished, &path);
                let mut result = run(&job, &output, &unfinished, &cancel, &events);
                // Also when cancelled during the very last step.
                if cancel.load(Ordering::SeqCst) {
                    result = Err("Export cancelled".into());
                }
                let result = result.and_then(|encoder| {
                    let placed = crate::paths::finish(&unfinished, &path);
                    placed.map(|()| encoder).map_err(|error| format!("Could not save the file: {error}"))
                });
                if result.is_err() {
                    crate::paths::discard(&unfinished);
                }
                result
            });
            let _ = events.send(match result {
                Ok(encoder) => ExportEvent::Done { encoder },
                Err(error) => ExportEvent::Failed(error),
            });
        })
        .expect("failed to start the export thread");
    receiver
}

/// Says that an export is being written, for the next start of the app if
/// this one ends before it does. Locked for as long as that goes on.
struct Note {
    path: PathBuf,
    _lock: std::fs::File,
}

fn notes_dir() -> PathBuf {
    // Tests leave the data of whoever runs them alone.
    let data = if cfg!(test) { std::env::temp_dir().join("gume-test-data") } else { crate::paths::app_data_dir() };
    data.join("exports")
}

impl Note {
    /// Without one the export goes on all the same.
    fn write(unfinished: &Path, path: &Path) -> Option<Self> {
        let folder = notes_dir();
        std::fs::create_dir_all(&folder).ok()?;
        let note = folder.join(format!("{}.json", unfinished.file_stem()?.to_str()?.trim_start_matches('.')));
        let mut file = std::fs::File::create(&note).ok()?;
        file.try_lock().ok()?;
        std::io::Write::write_all(&mut file, serde_json::to_string(&[unfinished, path]).ok()?.as_bytes()).ok()?;
        Some(Self { path: note, _lock: file })
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Deletes what exports cut short by a crash, or by closing the app, left
/// half written. Those still going on, in another window, are let be.
pub fn clear_unfinished() {
    for entry in std::fs::read_dir(notes_dir()).into_iter().flatten().flatten() {
        let Ok(mut file) = std::fs::File::options().read(true).write(true).open(entry.path()) else { continue };
        if file.try_lock().is_err() {
            continue;
        }
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut file, &mut text);
        if let Ok([unfinished, path]) = serde_json::from_str::<[PathBuf; 2]>(&text) {
            let ours = unfinished.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(".export-"));
            if ours {
                crate::paths::discard(&unfinished);
            }
            // Made only to keep the name.
            if std::fs::metadata(&path).is_ok_and(|file| file.is_file() && file.len() == 0) {
                let _ = std::fs::remove_file(path);
            }
        }
        drop(file);
        let _ = std::fs::remove_file(entry.path());
    }
}

/// Where an export to `path` ends up, and where it is written until it is
/// whole: in the same folder, as moving it from another disk would copy it.
fn places(path: &Path) -> Result<(PathBuf, PathBuf), String> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    // A link stays one, and gets the file it leads to replaced.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if path.exists() {
        // Now rather than after all the work: it may be protected, or open
        // in another program.
        let opened = std::fs::OpenOptions::new().write(true).open(&path);
        opened.map_err(|error| format!("Could not replace the file: {error}"))?;
    }
    let mut name = format!(".export-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    // The kind of file is told by it.
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        name = format!("{name}.{extension}");
    }
    let unfinished = crate::paths::unfinished(&path, &name);
    Ok((path, unfinished))
}

fn check(job: &ExportJob, output: &OutputOptions) -> Result<(), String> {
    if job.duration <= 0.0 {
        return Err("The timeline is empty".into());
    }
    let (start, end) = output.span(job.duration);
    if output.format != ExportFormat::Png && end <= start {
        return Err("Nothing to export: the chosen range is empty".into());
    }
    if !output.format.is_available() {
        return Err("This computer can't write HEVC; choose MP4 (H.264)".into());
    }
    let heard = |source: &crate::video_track::AudioSource| source.has_audio && source.start < end - start;
    if !output.format.has_picture() && !job.video.audio_plan(start).iter().any(heard) {
        return Err("There is no sound to export".into());
    }
    if needs_fine_model(&job.video, output) {
        return Err(FINE_MODEL_MISSING.into());
    }
    Ok(())
}

/// Whether a clip in this export has its background removed finely and the
/// model for it isn't here yet. The export would fail: offer
/// `cutout::spawn_download` first.
pub fn needs_fine_model(video: &VideoTrack, output: &OutputOptions) -> bool {
    uses_fine_model(video, output) && !Quality::Fine.is_ready()
}

/// Whether a clip in this export has its background removed finely, which
/// takes many times longer than the rest of the work.
pub fn uses_fine_model(video: &VideoTrack, output: &OutputOptions) -> bool {
    let (start, end) = output.span(video.duration());
    output.format.has_picture() && video.cuts_out_finely(start, end)
}

fn run(
    job: &ExportJob,
    output: &OutputOptions,
    path: &Path,
    cancel: &AtomicBool,
    events: &flume::Sender<ExportEvent>,
) -> Result<&'static str, String> {
    let report = |done: u64, total: u64| {
        if cancel.load(Ordering::SeqCst) {
            return Err("Export cancelled".to_string());
        }
        if done % 10 == 0 {
            let _ = events.send(ExportEvent::Progress(done as f32 / total as f32));
        }
        Ok(())
    };
    match output.format {
        ExportFormat::Mp4 | ExportFormat::Hevc => write_video(job, output, path, &report),
        ExportFormat::M4a | ExportFormat::Wav => write_sound(job, output, path, &report),
        ExportFormat::Gif => write_gif(job, output, path, &report),
        ExportFormat::Png => write_png(job, output, path),
    }
}

/// Draws the timeline's frames: the clips (with any transition), then
/// captions and text on top.
struct Frames<'a> {
    job: &'a ExportJob,
    size: (u32, u32),
    decoders: Decoders,
    painter: CaptionPainter,
}

impl<'a> Frames<'a> {
    fn new(job: &'a ExportJob, size: (u32, u32)) -> Self {
        Self { job, size, decoders: Decoders::new(size, true).with_chosen_cutouts(), painter: CaptionPainter::new() }
    }

    fn at(&mut self, time: f64) -> Result<Vec<u8>, String> {
        let Moment { plan, overlays } = Moment::of(&self.job.video, time);
        let canvas = self.decoders.render_with(&plan, &overlays);
        let trouble = self.decoders.take_trouble();
        with_texts(self.job, &self.painter, self.size, canvas, trouble, time)
    }
}

/// A frame of the clips with the captions and texts of that time on it.
fn with_texts(
    job: &ExportJob,
    painter: &CaptionPainter,
    size: (u32, u32),
    mut canvas: Vec<u8>,
    trouble: Option<String>,
    time: f64,
) -> Result<Vec<u8>, String> {
    // Better no file than one with a background left in.
    if let Some(trouble) = trouble {
        return Err(trouble);
    }
    let items = job.captions.active_at(time).chain(job.texts.active_at(time));
    painter.draw_at(&mut canvas, size.0, size.1, items, time);
    Ok(canvas)
}

/// Draws `count` frames, the first at `start`, and gives each to `write` in
/// order. Where a background is removed, which takes most of the time, the
/// steps of the work go on at once: the frames are the same.
fn draw_frames(
    job: &ExportJob,
    size: (u32, u32),
    (start, fps, count): (f64, f64, u64),
    mut write: impl FnMut(u64, Vec<u8>) -> Result<(), String>,
) -> Result<(), String> {
    let time = move |index: u64| start + index as f64 / fps;
    if !job.video.cuts_out_between(start, time(count), |_| true) {
        let mut frames = Frames::new(job, size);
        return (0..count).try_for_each(|index| write(index, frames.at(time(index))?));
    }
    // Without room in between, like the steps: a frame can be 33 MB.
    let (drawn, to_write) = flume::bounded(0);
    std::thread::scope(|scope| {
        let drawing = std::thread::Builder::new().name("export-frames".into()).spawn_scoped(scope, move || {
            let Frames { mut decoders, painter, .. } = Frames::new(job, size);
            let mut times = (0..count).map(time);
            let moments = (0..count).map(|index| Moment::of(&job.video, time(index)));
            decoders.render_all(moments, |canvas, trouble| {
                let time = times.next().expect("one for each frame");
                let frame = with_texts(job, &painter, size, canvas, trouble, time);
                let good = frame.is_ok();
                // Nobody takes it once the export was cancelled or failed.
                drawn.send(frame).is_ok() && good
            });
        });
        drawing.expect("failed to start the export's drawing thread");
        // Gone with an error, it stops the drawing.
        to_write.into_iter().zip(0..count).try_for_each(|(frame, index)| write(index, frame?))
    })
}

/// The timeline's sound from a moment on, in pieces of any size, with
/// silence after its end.
struct Samples {
    audio: TrackAudio,
    buffer: Vec<f32>,
    given: u64,
}

impl Samples {
    fn new(job: &ExportJob, start: f64) -> Self {
        Self { audio: TrackAudio::new(job.video.audio_plan(start), SAMPLE_RATE), buffer: Vec::new(), given: 0 }
    }

    /// What comes next, up to `time` seconds after the start.
    fn until(&mut self, time: f64) -> Vec<f32> {
        let end = (time * SAMPLE_RATE as f64).round() as u64 * 2;
        let wanted = end.saturating_sub(self.given) as usize;
        while self.buffer.len() < wanted {
            match self.audio.next_chunk() {
                Some(chunk) => self.buffer.extend(chunk),
                None => self.buffer.resize(wanted, 0.0),
            }
        }
        self.given += wanted as u64;
        let rest = self.buffer.split_off(wanted);
        std::mem::replace(&mut self.buffer, rest)
    }
}

/// Frames that cover `seconds`. A range's length is rarely exact: 1.1 to
/// 1.2 s at 30 fps is 3 frames, not a fourth one from after the range.
fn frame_count(seconds: f64, fps: f64) -> u64 {
    ((seconds * fps - 1e-6).ceil() as u64).max(1)
}

/// Called with how far it is; an error means stop.
type Report<'a> = &'a dyn Fn(u64, u64) -> Result<(), String>;

fn write_video(job: &ExportJob, output: &OutputOptions, path: &Path, report: Report) -> Result<&'static str, String> {
    let settings = encode_settings(&job.video, job.options);
    let (start, end) = output.span(job.duration);
    let hevc = output.format == ExportFormat::Hevc;
    // Not fatal: without the codec the export falls back to MPEG-4.
    #[cfg(all(target_os = "linux", not(test)))]
    if !hevc {
        if let Err(error) = crate::openh264::prepare() {
            eprintln!("{error}");
        }
    }
    let streams = Streams {
        video: Some(if hevc { VideoCodec::Hevc } else { VideoCodec::H264 }),
        video_bit_rate: (hevc || output.video_bit_rate.is_some()).then(|| output.bit_rate(&settings) as u32),
        audio_bit_rate: output.audio_bit_rate,
    };
    let mut encoder = Encoder::create_with(path, settings, streams)
        .map_err(|error| format!("Could not start the file: {error}"))?;
    let fps = settings.frame_rate as f64;
    let count = frame_count(end - start, fps);
    let mut samples = Samples::new(job, start);
    draw_frames(job, encoder.size(), (start, fps, count), |index, frame| {
        report(index, count)?;
        encoder.write_video(&frame).map_err(|error| format!("Could not encode video: {error}"))?;
        // Sound up to the end of this frame.
        encoder
            .write_audio(&samples.until((index + 1) as f64 / fps))
            .map_err(|error| format!("Could not encode audio: {error}"))
    })?;
    let name = encoder.video_encoder_name();
    encoder
        .finish()
        .map_err(|error| format!("Could not finish the file: {error}"))?;
    Ok(name)
}

fn write_sound(job: &ExportJob, output: &OutputOptions, path: &Path, report: Report) -> Result<&'static str, String> {
    let (start, end) = output.span(job.duration);
    let mut samples = Samples::new(job, start);
    // Tenths of a second.
    let count = ((end - start) * 10.0).ceil() as u64;
    let mut pieces = (0..count).map(|index| {
        report(index, count)?;
        Ok(samples.until(((index + 1) as f64 / 10.0).min(end - start)))
    });
    if output.format == ExportFormat::Wav {
        let failed = |error| format!("Could not write the file: {error}");
        let mut wav = WavWriter::create(path, SAMPLE_RATE, 2).map_err(failed)?;
        pieces.try_for_each(|piece: Result<_, String>| wav.write(&piece?).map_err(failed))?;
        wav.finish().map_err(failed)?;
        return Ok("wav");
    }
    let streams = Streams { video: None, audio_bit_rate: output.audio_bit_rate, ..Streams::default() };
    let mut encoder = Encoder::create_with(path, encode_settings(&job.video, job.options), streams)
        .map_err(|error| format!("Could not start the file: {error}"))?;
    let failed = |error| format!("Could not encode audio: {error}");
    pieces.try_for_each(|piece| encoder.write_audio(&piece?).map_err(failed))?;
    let name = encoder.video_encoder_name();
    encoder.finish().map_err(|error| format!("Could not finish the file: {error}"))?;
    Ok(name)
}

fn write_gif(job: &ExportJob, output: &OutputOptions, path: &Path, report: Report) -> Result<&'static str, String> {
    let (start, end) = output.span(job.duration);
    let size = gif_dimensions(&job.video, output.gif_size);
    let rate = output.gif_frame_rate.clamp(1, 50);
    let mut gif =
        GifEncoder::create(path, size, rate).map_err(|error| format!("Could not start the file: {error}"))?;
    let count = frame_count(end - start, rate as f64);
    draw_frames(job, size, (start, rate as f64, count), |index, frame| {
        report(index, count)?;
        gif.write_video(&frame).map_err(|error| format!("Could not encode the GIF: {error}"))
    })?;
    gif.finish().map_err(|error| format!("Could not finish the file: {error}"))?;
    Ok("gif")
}

fn write_png(job: &ExportJob, output: &OutputOptions, path: &Path) -> Result<&'static str, String> {
    let settings = encode_settings(&job.video, job.options);
    let mut time = output.span(job.duration).0;
    // With the playhead at the very end, the last frame.
    if time >= job.duration - 1e-6 {
        time = (job.duration - 1.0 / job.video.frame_rate().max(1.0)).max(0.0);
    }
    let canvas = Frames::new(job, (settings.width, settings.height)).at(time)?;
    media::save_png(path, settings.width, settings.height, &canvas)
        .map_err(|error| format!("Could not save the picture: {error}"))?;
    Ok("png")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::CaptionStyle;

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../media/tests/fixtures/rgb-3s.mp4")
    }

    /// Cuts the green second out of the fixture, adds a caption, exports,
    /// and reads the result back.
    #[test]
    fn what_a_crash_left_half_written_is_cleared() {
        let folder = std::env::temp_dir().join(format!("gume-crash-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (unfinished, path) = (folder.join(".export-0-0.mp4"), folder.join("holiday.mp4"));
        let left = || {
            std::fs::write(&unfinished, "half").unwrap();
            std::fs::write(&path, "").unwrap();
        };
        left();
        let note = Note::write(&unfinished, &path).unwrap();
        clear_unfinished();
        assert!(unfinished.exists() && path.exists());
        // A crash lets go of the lock, and leaves the note.
        let name = note.path.clone();
        let text = std::fs::read(&name).unwrap();
        drop(note);
        assert!(!name.exists());
        std::fs::write(&name, &text).unwrap();
        clear_unfinished();
        assert!(!unfinished.exists() && !path.exists() && !name.exists());
        // A whole file is someone's.
        left();
        std::fs::write(&path, "whole").unwrap();
        std::fs::write(&name, &text).unwrap();
        clear_unfinished();
        assert!(!unfinished.exists() && path.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn exports_the_edit_with_captions_and_sound() {
        let path = fixture();
        let info = media::probe(&path).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(path, info);
        video.append(id);
        video.split_at(1.0);
        video.split_at(2.0);
        let green = video.clip_at(1.5).unwrap().clip.id;
        video.select(Some(green));
        video.delete_selected();
        assert!((video.duration() - 2.0).abs() < 0.05);

        let mut captions = CaptionTrack::default();
        captions.replace_all(vec![(0.0, 2.0, "Hi".to_string())]);
        captions.select_all();
        captions.apply_style(crate::captions::StyleChange::Color(0x00FF00));

        let out = std::env::temp_dir().join(format!("gume-export-{}.mp4", std::process::id()));
        let job = ExportJob {
            duration: video.duration(),
            video,
            captions,
            texts: CaptionTrack::default(),
            options: ExportOptions { resolution: Resolution::Source, ..ExportOptions::default() },
        };
        let events = spawn(job, out.clone(), Arc::new(AtomicBool::new(false)));
        let encoder = loop {
            match events.recv().unwrap() {
                ExportEvent::Done { encoder } => break encoder,
                ExportEvent::Failed(error) => panic!("{error}"),
                ExportEvent::Progress(_) => {}
            }
        };
        eprintln!("exported with {encoder}");

        let result = media::probe(&out).unwrap();
        assert!((result.duration - 2.0).abs() < 0.15, "{}", result.duration);
        assert!(result.has_audio);
        let size = result.video.unwrap();
        assert_eq!((size.width, size.height), (160, 90));

        // Red, then blue straight after the cut: the green second is gone.
        let mut decoder = media::VideoDecoder::open(&out, 160, 90).unwrap();
        let mut corner = |time: f64| {
            let frame = decoder.frame_at(time).unwrap().unwrap();
            let [b, g, r] = [frame.bgra[0], frame.bgra[1], frame.bgra[2]];
            (r, g, b)
        };
        let (r, g, b) = corner(0.5);
        assert!(r > 150 && g < 80 && b < 80, "{r} {g} {b}");
        let (r, g, b) = corner(1.5);
        assert!(b > 150 && r < 80 && g < 80, "{r} {g} {b}");

        let mut sound = media::AudioDecoder::open(&out, 48_000).unwrap();
        let mut peak = 0.0f32;
        while let Some(samples) = sound.next_samples().unwrap() {
            peak = samples.iter().fold(peak, |p, s| p.max(s.abs()));
        }
        assert!(peak > 0.05, "{peak}");
        let _ = std::fs::remove_file(out);
    }

    /// Red then blue with a one-second dissolve, plus a text item: the
    /// frame on the cut is a mix of both, and the text is burned in.
    #[test]
    fn exports_transitions_and_text() {
        use crate::video_track::{Transition, TransitionKind};

        let path = fixture();
        let info = media::probe(&path).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(path, info);
        video.append(id);
        video.split_at(1.0);
        video.split_at(2.0);
        let green = video.clip_at(1.5).unwrap().clip.id;
        video.select(Some(green));
        video.delete_selected();
        let red = video.clip_at(0.5).unwrap().clip.id;
        video.set_transition(
            red,
            Some(Transition {
                kind: TransitionKind::Dissolve,
                duration: 1.0,
            }),
        );

        let mut texts = CaptionTrack::default();
        let style = CaptionStyle {
            color: 0x00FF00,
            background: false,
            font_size: 150.0,
            ..CaptionStyle::default()
        };
        texts.add_text(0.0, 2.0, "OK".into(), style, (0.5, 0.5));

        let out = std::env::temp_dir().join(format!("gume-transition-{}.mp4", std::process::id()));
        let job = ExportJob {
            duration: video.duration(),
            video,
            captions: CaptionTrack::default(),
            texts,
            options: ExportOptions { resolution: Resolution::Source, ..ExportOptions::default() },
        };
        let events = spawn(job, out.clone(), Arc::new(AtomicBool::new(false)));
        loop {
            match events.recv().unwrap() {
                ExportEvent::Done { .. } => break,
                ExportEvent::Failed(error) => panic!("{error}"),
                ExportEvent::Progress(_) => {}
            }
        }

        let mut decoder = media::VideoDecoder::open(&out, 160, 90).unwrap();
        // The corner, away from the text, right on the cut: red and blue mixed.
        let frame = decoder.frame_at(1.0).unwrap().unwrap();
        let [b, g, r] = [frame.bgra[0], frame.bgra[1], frame.bgra[2]];
        assert!(r > 60 && b > 60 && g < 60, "expected a red/blue mix, got {r} {g} {b}");
        // Some green text pixels in the middle of the frame.
        let green_pixels = frame
            .bgra
            .chunks_exact(4)
            .filter(|p| p[1] > 150 && p[0] < 120 && p[2] < 120)
            .count();
        assert!(green_pixels > 20, "{green_pixels}");
        let _ = std::fs::remove_file(out);
    }

    /// Blue on the main track (muted), a red overlay at half size in the
    /// top-right corner, and the tone from an audio lane.
    #[test]
    fn exports_overlays_and_audio_lanes() {
        use crate::video_track::LaneKind;

        let path = fixture();
        let info = media::probe(&path).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(path, info);
        let main = video.append(id).unwrap();
        // Keep only the blue second on the main track, muted.
        video.trim(main, crate::captions::Edge::Start, 2.0);
        video.set_volume(main, 0.0);
        // The red first second as an overlay, half size, top right.
        let overlay = video.add_to_lane(LaneKind::Video, id, 0.0).unwrap();
        video.trim_lane_clip(overlay, crate::captions::Edge::End, -2.0);
        video.set_overlay_layout(overlay, 0.5, (1.0, 0.0));
        video.set_volume(overlay, 0.0);
        // The tone on an audio lane.
        let music = video.add_to_lane(LaneKind::Audio, id, 0.0).unwrap();
        video.trim_lane_clip(music, crate::captions::Edge::End, -2.0);
        assert!((video.duration() - 1.0).abs() < 1e-6);

        let out = std::env::temp_dir().join(format!("gume-lanes-{}.mp4", std::process::id()));
        let job = ExportJob {
            duration: video.duration(),
            video,
            captions: CaptionTrack::default(),
            texts: CaptionTrack::default(),
            options: ExportOptions { resolution: Resolution::Source, ..ExportOptions::default() },
        };
        let events = spawn(job, out.clone(), Arc::new(AtomicBool::new(false)));
        loop {
            match events.recv().unwrap() {
                ExportEvent::Done { .. } => break,
                ExportEvent::Failed(error) => panic!("{error}"),
                ExportEvent::Progress(_) => {}
            }
        }

        let mut decoder = media::VideoDecoder::open(&out, 160, 90).unwrap();
        let frame = decoder.frame_at(0.5).unwrap().unwrap();
        let pixel = |x: u32, y: u32| {
            let i = ((y * frame.width + x) * 4) as usize;
            (frame.bgra[i + 2], frame.bgra[i + 1], frame.bgra[i])
        };
        let (r, _, b) = pixel(140, 10);
        assert!(r > 150 && b < 80, "overlay corner should be red: {r} {b}");
        let (r, _, b) = pixel(20, 80);
        assert!(b > 150 && r < 80, "main track should show blue: {r} {b}");

        let mut sound = media::AudioDecoder::open(&out, 48_000).unwrap();
        let mut peak = 0.0f32;
        while let Some(samples) = sound.next_samples().unwrap() {
            peak = samples.iter().fold(peak, |p, s| p.max(s.abs()));
        }
        assert!(peak > 0.05, "the audio lane should be heard: {peak}");
        let _ = std::fs::remove_file(out);
    }

    /// Every kind of file from the green second of the fixture.
    #[test]
    fn exports_a_range_in_every_format() {
        let path = fixture();
        let mut video = VideoTrack::default();
        let id = video.add_media(path.clone(), media::probe(&path).unwrap());
        video.append(id);
        let export = |output: OutputOptions, video: &VideoTrack| {
            let extension = output.format.extension();
            let out = std::env::temp_dir()
                .join(format!("gume-range-{:?}-{}.{extension}", output.format, std::process::id()));
            let job = ExportJob {
                duration: video.duration(),
                video: video.clone(),
                captions: CaptionTrack::default(),
                texts: CaptionTrack::default(),
                options: ExportOptions { resolution: Resolution::Source, ..ExportOptions::default() },
            };
            let events = spawn_as(job, output, out.clone(), Arc::new(AtomicBool::new(false)));
            loop {
                match events.recv().unwrap() {
                    ExportEvent::Done { .. } => return Ok(out),
                    ExportEvent::Failed(error) => return Err(error),
                    ExportEvent::Progress(_) => {}
                }
            }
        };
        for format in ExportFormat::ALL {
            let output = OutputOptions { format, range: Some((1.0, 2.0)), ..OutputOptions::default() };
            let out = match export(output, &video) {
                Err(error) => {
                    assert!(!format.is_available(), "{format:?}: {error}");
                    continue;
                }
                Ok(out) => out,
            };
            let info = media::probe(&out).unwrap();
            assert_eq!(info.video.is_some(), format.has_picture(), "{format:?}");
            assert_eq!(info.has_audio, format.has_sound(), "{format:?}");
            if format != ExportFormat::Png {
                assert!((info.duration - 1.0).abs() < 0.1, "{format:?}: {}", info.duration);
            }
            if format.has_picture() {
                let mut decoder = media::VideoDecoder::open(&out, 160, 90).unwrap();
                for time in [0.1, 0.8] {
                    let frame = decoder.frame_at(time).unwrap().unwrap();
                    let [b, g, r] = [frame.bgra[0], frame.bgra[1], frame.bgra[2]];
                    assert!(g > 100 && r < 80 && b < 80, "{format:?} at {time}: {r} {g} {b}");
                }
            }
            let _ = std::fs::remove_file(out);
        }

        let empty = OutputOptions { range: Some((2.0, 2.0)), ..OutputOptions::default() };
        assert!(export(empty, &video).is_err());
        let clip = video.clip_at(0.0).unwrap().clip.id;
        // A reversed clip has its sound in the file, at the master volume.
        let mut turned = video.clone();
        turned.set_reversed(clip, true);
        turned.set_master_volume(0.5);
        let wav = OutputOptions { format: ExportFormat::Wav, ..OutputOptions::default() };
        let peak = |video: &VideoTrack| {
            let out = export(wav, video).unwrap();
            let peaks = media::peaks(&out, 50).unwrap();
            let _ = std::fs::remove_file(out);
            peaks[20..120].iter().fold(0f32, |most, peak| most.max(*peak))
        };
        assert!((peak(&turned) / peak(&video) - 0.5).abs() < 0.05);
        video.set_volume(clip, 0.0);
        let silent = OutputOptions { format: ExportFormat::M4a, ..OutputOptions::default() };
        assert_eq!(export(silent, &video), Err("There is no sound to export".into()));
    }

    #[test]
    fn a_range_has_no_frame_from_after_it() {
        assert_eq!(frame_count(1.2 - 1.1, 30.0), 3);
        assert_eq!(frame_count(2.0, 30.0), 60);
        assert_eq!(frame_count(2.01, 30.0), 61);
        assert_eq!(frame_count(0.001, 10.0), 1);
    }

    /// The picture saved is the one under the playhead, whatever frame rate
    /// is chosen for videos.
    #[test]
    fn a_png_near_the_end_is_the_frame_shown() {
        let path = fixture();
        let mut video = VideoTrack::default();
        let id = video.add_media(path.clone(), media::probe(&path).unwrap());
        let clip = video.append(id).unwrap();
        // Ends just after red turns green.
        video.trim(clip, crate::captions::Edge::End, 1.1 - video.duration());
        let duration = video.duration();
        for (time, green) in [(0.95, false), (1.05, true), (duration, true)] {
            let out = std::env::temp_dir().join(format!("gume-last-{}.png", std::process::id()));
            let job = ExportJob {
                duration,
                video: video.clone(),
                captions: CaptionTrack::default(),
                texts: CaptionTrack::default(),
                options: ExportOptions { frame_rate: Some(5), ..ExportOptions::default() },
            };
            let output = OutputOptions { format: ExportFormat::Png, range: Some((time, time)), ..Default::default() };
            let events = spawn_as(job, output, out.clone(), Arc::new(AtomicBool::new(false)));
            assert!(matches!(events.iter().last(), Some(ExportEvent::Done { .. })));
            let pixel = image::open(&out).unwrap().to_rgb8().get_pixel(20, 20).0;
            assert_eq!(pixel[1] > pixel[0], green, "{time}: {pixel:?}");
            let _ = std::fs::remove_file(out);
        }
    }

    /// Removing backgrounds draws several frames at once.
    fn cut_out(name: &str) -> (PathBuf, ExportJob) {
        let path = crate::cutout::tests::moving(name);
        let video = crate::ahead::tests::everything(&path);
        let mut texts = CaptionTrack::default();
        texts.add_text(0.1, 1.0, "Hi".into(), CaptionStyle::default(), (0.5, 0.5));
        let options = ExportOptions { resolution: Resolution::Source, ..ExportOptions::default() };
        (path, ExportJob { duration: video.duration(), video, captions: CaptionTrack::default(), texts, options })
    }

    #[test]
    fn frames_with_cut_outs_are_those_drawn_one_by_one() {
        let (path, job) = cut_out("export-same");
        let (size, start, fps, count) = ((320, 180), 0.1, 30.0, 40);
        let mut serial = Frames::new(&job, size);
        let mut next = 0;
        let same = |index: u64, frame: Vec<u8>| {
            assert_eq!(index, next);
            assert!(serial.at(start + index as f64 / fps).unwrap() == frame, "frame {index}");
            next += 1;
            Ok(())
        };
        draw_frames(&job, size, (start, fps, count), same).unwrap();
        assert_eq!(next, count);
        // Whatever stops the writing stops the drawing, and is what is told.
        let mut written = 0;
        let full = |_, _| {
            written += 1;
            if written == 3 { Err("The disk is full".to_string()) } else { Ok(()) }
        };
        assert_eq!(draw_frames(&job, size, (start, fps, count), full), Err("The disk is full".into()));
        assert_eq!(written, 3);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn an_export_with_cut_outs_ends_well_or_is_cancelled() {
        let (path, job) = cut_out("export-ends");
        let out = std::env::temp_dir().join(format!("gume-ahead-{}.mp4", std::process::id()));
        let duration = job.duration;
        let events = spawn(job, out.clone(), Arc::default());
        assert!(matches!(events.iter().last(), Some(ExportEvent::Done { .. })));
        assert!((media::probe(&out).unwrap().duration - duration).abs() < 0.15);

        let (other, job) = cut_out("export-cancelled");
        let cancel = Arc::new(AtomicBool::new(false));
        let events = spawn(job, out.clone(), cancel.clone());
        let mut last = None;
        for event in events {
            // In the middle of it.
            if matches!(event, ExportEvent::Progress(done) if done > 0.0) {
                cancel.store(true, Ordering::SeqCst);
            }
            last = Some(event);
        }
        assert!(matches!(last, Some(ExportEvent::Failed(error)) if error == "Export cancelled"));
        // The first one is still there, whole.
        assert!((media::probe(&out).unwrap().duration - duration).abs() < 0.15);
        for path in [path, other, out] {
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn a_cancelled_export_never_says_done() {
        let path = fixture();
        let mut video = VideoTrack::default();
        let id = video.add_media(path.clone(), media::probe(&path).unwrap());
        video.append(id);
        for format in [ExportFormat::Png, ExportFormat::Wav] {
            let out = std::env::temp_dir().join(format!("gume-cancel-{}.{}", std::process::id(), format.extension()));
            let job = ExportJob {
                duration: video.duration(),
                video: video.clone(),
                captions: CaptionTrack::default(),
                texts: CaptionTrack::default(),
                options: ExportOptions::default(),
            };
            let output = OutputOptions { format, ..OutputOptions::default() };
            let events = spawn_as(job, output, out.clone(), Arc::new(AtomicBool::new(true)));
            assert!(matches!(events.iter().last(), Some(ExportEvent::Failed(_))), "{format:?}");
            assert!(!out.exists());
        }
    }

    #[test]
    fn what_was_there_stays_until_the_new_one_is_whole() {
        let footage = fixture();
        let mut video = VideoTrack::default();
        let id = video.add_media(footage.clone(), media::probe(&footage).unwrap());
        video.append(id);
        let folder = std::env::temp_dir().join(format!("gume-replaced-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let out = folder.join("holiday.wav");
        std::fs::write(&out, "last year's").unwrap();
        let export = |path: &Path, cancelled: bool| {
            let job = ExportJob {
                duration: video.duration(),
                video: video.clone(),
                captions: CaptionTrack::default(),
                texts: CaptionTrack::default(),
                options: ExportOptions::default(),
            };
            let output = OutputOptions { format: ExportFormat::Wav, ..OutputOptions::default() };
            let events = spawn_as(job, output, path.to_path_buf(), Arc::new(AtomicBool::new(cancelled)));
            matches!(events.iter().last(), Some(ExportEvent::Done { .. }))
        };
        let files = || std::fs::read_dir(&folder).unwrap().count();
        assert!(!export(&out, true));
        assert_eq!((std::fs::read(&out).unwrap().as_slice(), files()), (&b"last year's"[..], 1));
        #[cfg(unix)]
        {
            let link = folder.join("link.wav");
            std::os::unix::fs::symlink(&out, &link).unwrap();
            assert!(export(&link, false));
            assert!(link.is_symlink());
            assert!(std::fs::read(&out).unwrap().starts_with(b"RIFF"), "the file it leads to");
            std::fs::remove_file(link).unwrap();
        }
        assert!(export(&out, false));
        assert!(std::fs::read(&out).unwrap().starts_with(b"RIFF"));
        assert_eq!(files(), 1, "nothing is left beside it");
        assert!(!export(&folder.join("gone").join("new.wav"), false));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_default_output_is_what_it_was() {
        let path = fixture();
        let mut video = VideoTrack::default();
        let id = video.add_media(path.clone(), media::probe(&path).unwrap());
        video.append(id);
        let (options, output) = (ExportOptions::default(), OutputOptions::default());
        let before = estimated_size(&encode_settings(&video, options), 3.0);
        assert!((estimated_output_size(&video, options, &output, 3.0) - before).abs() < 1.0);
        assert_eq!(gif_dimensions(&video, GifSize::Large), (160, 90), "never enlarged");
        assert_eq!(output.span(3.0), (0.0, 3.0));
    }

    /// Sixty pictures a second, whatever the video has: what moves by itself
    /// has as many.
    #[test]
    fn sixty_frames_a_second_reach_the_file() {
        let info = media::probe(&fixture()).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(fixture(), info);
        video.append(id);
        let path = std::env::temp_dir().join(format!("gume-sixty-{}.mp4", std::process::id()));
        let options = ExportOptions { frame_rate: Some(60), resolution: Resolution::Source, ..ExportOptions::default() };
        let job = ExportJob { video, captions: CaptionTrack::default(), texts: CaptionTrack::default(), duration: 1.0, options };
        write_video(&job, &OutputOptions::default(), &path, &|_, _| Ok(())).unwrap();
        let written = media::probe(&path);
        let _ = std::fs::remove_file(&path);
        let written = written.unwrap();
        assert!((written.video.unwrap().frame_rate - 60.0).abs() < 0.1);
        assert!((written.duration - 1.0).abs() < 0.1, "{}", written.duration);
    }

    #[test]
    fn export_size_follows_format_and_resolution() {
        use crate::video_track::Aspect;
        let path = fixture();
        let info = media::probe(&path).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(path, info);
        video.append(id);
        let size = |video: &VideoTrack, resolution| {
            let s = encode_settings(video, ExportOptions { resolution, ..ExportOptions::default() });
            (s.width, s.height, s.frame_rate)
        };
        assert_eq!(size(&video, Resolution::Source), (160, 90, 30));
        assert_eq!(size(&video, Resolution::P1080), (1920, 1080, 30));
        video.set_aspect(Aspect::Portrait9x16);
        assert_eq!(size(&video, Resolution::P720), (720, 1280, 30));
        let settings = encode_settings(&video, ExportOptions::default());
        let megabytes = estimated_size(&settings, 60.0) / 1e6;
        assert!(megabytes > 30.0 && megabytes < 100.0, "{megabytes}");
    }

    /// A 16:9 clip in a 9:16 export: Fit leaves black bars, Fill covers.
    #[test]
    fn vertical_export_fits_or_fills() {
        use crate::video_track::{Aspect, FitMode};
        let path = fixture();
        let info = media::probe(&path).unwrap();
        for (fit, expect_bars) in [(FitMode::Fit, true), (FitMode::Fill, false)] {
            let mut video = VideoTrack::default();
            let id = video.add_media(path.clone(), info.clone());
            let clip = video.append(id).unwrap();
            video.trim(clip, crate::captions::Edge::End, -2.0);
            video.set_aspect(Aspect::Portrait9x16);
            video.set_fit(clip, fit);
            let out = std::env::temp_dir().join(format!("gume-fit-{}-{fit:?}.mp4", std::process::id()));
            let job = ExportJob {
                duration: video.duration(),
                video,
                captions: CaptionTrack::default(),
                texts: CaptionTrack::default(),
                options: ExportOptions { resolution: Resolution::P720, ..ExportOptions::default() },
            };
            let events = spawn(job, out.clone(), Arc::new(AtomicBool::new(false)));
            loop {
                match events.recv().unwrap() {
                    ExportEvent::Done { .. } => break,
                    ExportEvent::Failed(error) => panic!("{error}"),
                    ExportEvent::Progress(_) => {}
                }
            }
            let probed = media::probe(&out).unwrap().video.unwrap();
            assert_eq!((probed.width, probed.height), (720, 1280));
            let mut decoder = media::VideoDecoder::open(&out, 72, 128).unwrap();
            let frame = decoder.frame_at(0.5).unwrap().unwrap();
            // Near the top edge, middle column.
            let i = ((4 * frame.width + frame.width / 2) * 4) as usize;
            let red = frame.bgra[i + 2];
            assert_eq!(red < 40, expect_bars, "{fit:?}: top edge red = {red}");
            let _ = std::fs::remove_file(out);
        }
    }

    /// Half as fast, only the picture: 6 s of it over 3 s of sound, then
    /// silence to the end of the file.
    #[test]
    fn a_slower_picture_exports_with_its_sound_as_recorded() {
        let mut video = VideoTrack::default();
        let id = video.add_media(fixture(), media::probe(&fixture()).unwrap());
        let clip = video.append(id).unwrap();
        video.set_picture_speed_only(clip, true);
        video.set_speed(clip, 0.5);
        let out = std::env::temp_dir().join(format!("gume-picture-speed-{}.wav", std::process::id()));
        let job = ExportJob {
            duration: video.duration(),
            video,
            captions: CaptionTrack::default(),
            texts: CaptionTrack::default(),
            options: ExportOptions::default(),
        };
        let output = OutputOptions { format: ExportFormat::Wav, ..OutputOptions::default() };
        let events = spawn_as(job, output, out.clone(), Arc::new(AtomicBool::new(false)));
        while !matches!(events.recv().unwrap(), ExportEvent::Done { .. }) {}
        assert!((media::probe(&out).unwrap().duration - 6.0).abs() < 0.05);
        let (peaks, own) = (media::peaks(&out, 50).unwrap(), media::peaks(&fixture(), 50).unwrap());
        let loudest = |peaks: &[f32]| peaks.iter().fold(0f32, |most, peak| most.max(*peak));
        assert!((loudest(&peaks[10..140]) / loudest(&own[10..140]) - 1.0).abs() < 0.05);
        assert!(loudest(&peaks[155..]) < 0.001);
        let _ = std::fs::remove_file(out);
    }

    /// The 3 s red/green/blue clip at 2× with a fade-out: 1.5 s long, each
    /// color for half a second, and the sound fading to nothing.
    #[test]
    fn exports_speed_and_fades() {
        let path = fixture();
        let info = media::probe(&path).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(path, info);
        let clip = video.append(id).unwrap();
        video.set_speed(clip, 2.0);
        video.set_fades(clip, 0.0, 0.5);
        assert!((video.duration() - 1.5).abs() < 1e-9);

        let out = std::env::temp_dir().join(format!("gume-speed-{}.mp4", std::process::id()));
        let job = ExportJob {
            duration: video.duration(),
            video,
            captions: CaptionTrack::default(),
            texts: CaptionTrack::default(),
            options: ExportOptions { resolution: Resolution::Source, ..ExportOptions::default() },
        };
        let events = spawn(job, out.clone(), Arc::new(AtomicBool::new(false)));
        loop {
            match events.recv().unwrap() {
                ExportEvent::Done { .. } => break,
                ExportEvent::Failed(error) => panic!("{error}"),
                ExportEvent::Progress(_) => {}
            }
        }
        let probed = media::probe(&out).unwrap();
        assert!((probed.duration - 1.5).abs() < 0.1, "{}", probed.duration);

        let mut decoder = media::VideoDecoder::open(&out, 160, 90).unwrap();
        let mut color = |time: f64| {
            let f = decoder.frame_at(time).unwrap().unwrap();
            let (r, g, b) = (f.bgra[2], f.bgra[1], f.bgra[0]);
            if r > g && r > b { 'r' } else if g > b { 'g' } else { 'b' }
        };
        assert_eq!((color(0.25), color(0.75), color(1.25)), ('r', 'g', 'b'));

        let mut sound = media::AudioDecoder::open(&out, 48_000).unwrap();
        let mut samples = Vec::new();
        while let Some(chunk) = sound.next_samples().unwrap() {
            samples.extend(chunk);
        }
        let peak = |from: f64, to: f64| {
            let (a, b) = ((from * 48_000.0) as usize * 2, (to * 48_000.0) as usize * 2);
            samples[a..b.min(samples.len())].iter().fold(0.0f32, |p, s| p.max(s.abs()))
        };
        let steady = peak(0.3, 0.7);
        assert!(steady > 0.05, "the tone plays at 2×: {steady}");
        assert!(peak(1.42, 1.48) < steady * 0.2, "faded out at the end");
        let _ = std::fs::remove_file(out);
    }

    /// A tilted, half-size blue main clip, a see-through photo over it,
    /// and a freeze frame after it.
    #[test]
    fn exports_looks_photos_and_freeze_frames() {
        use crate::look::{ColorAdjust, Look};
        use crate::video_track::LaneKind;

        let dir = std::env::temp_dir();
        let photo = dir.join(format!("gume-photo-{}.png", std::process::id()));
        // Left half opaque green, right half transparent.
        image::RgbaImage::from_fn(80, 80, |x, _| {
            image::Rgba(if x < 40 { [0, 255, 0, 255] } else { [255, 255, 255, 0] })
        })
        .save(&photo)
        .unwrap();

        let path = fixture();
        let info = media::probe(&path).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(path, info);
        let main = video.append(id).unwrap();
        video.trim(main, crate::captions::Edge::Start, 2.0);
        video.set_look(main, Look { zoom: 0.5, rotation: 90.0, ..Look::default() });
        let frozen = video.freeze_at(0.9, 1.0).unwrap();
        video.set_look(frozen, Look { color: ColorAdjust { saturation: -1.0, ..Default::default() }, ..Look::default() });
        let info = media::probe(&photo).unwrap();
        assert!(info.still && !info.has_audio);
        let photo_id = video.add_media(photo.clone(), info);
        let over = video.add_to_lane(LaneKind::Video, photo_id, 0.0).unwrap();
        video.trim_lane_clip(over, crate::captions::Edge::End, -4.5);
        video.set_overlay_layout(over, 0.5, (0.0, 0.0));

        let out = dir.join(format!("gume-looks-{}.mp4", std::process::id()));
        let job = ExportJob {
            duration: video.duration(),
            video,
            captions: CaptionTrack::default(),
            texts: CaptionTrack::default(),
            options: ExportOptions { resolution: Resolution::Source, ..ExportOptions::default() },
        };
        let events = spawn(job, out.clone(), Arc::new(AtomicBool::new(false)));
        loop {
            match events.recv().unwrap() {
                ExportEvent::Done { .. } => break,
                ExportEvent::Failed(error) => panic!("{error}"),
                ExportEvent::Progress(_) => {}
            }
        }
        let mut decoder = media::VideoDecoder::open(&out, 160, 90).unwrap();
        let mut pixel = |time: f64, x: u32, y: u32| {
            let frame = decoder.frame_at(time).unwrap().unwrap();
            let i = ((y * frame.width + x) * 4) as usize;
            (frame.bgra[i + 2], frame.bgra[i + 1], frame.bgra[i])
        };
        // 45 wide and 80 tall once turned: blue in the middle, black beside.
        let (r, g, b) = pixel(0.3, 80, 45);
        assert!(b > 150 && r < 80 && g < 80, "middle: {r} {g} {b}");
        let (r, g, b) = pixel(0.3, 120, 45);
        assert!(r < 40 && g < 40 && b < 40, "beside: {r} {g} {b}");
        // The photo fits the 90-high frame, at half: 45x45 in the corner.
        let (r, g, b) = pixel(0.3, 8, 20);
        assert!(g > 150 && r < 80 && b < 80, "photo: {r} {g} {b}");
        let (r, g, b) = pixel(0.3, 38, 20);
        assert!(r < 40 && g < 40 && b < 40, "see-through half: {r} {g} {b}");
        // The freeze frame, in gray, filling the frame.
        let (r, g, b) = pixel(1.4, 80, 45);
        assert!(r.abs_diff(b) < 12 && g.abs_diff(b) < 12 && b > 10, "gray: {r} {g} {b}");
        let _ = std::fs::remove_file(out);
        let _ = std::fs::remove_file(photo);
    }

    #[test]
    fn a_fine_cutout_shows_on_both_sides_of_a_transition() {
        use crate::cutout::Cutout;
        use crate::look::Look;
        use crate::video_track::{Transition, TransitionKind};

        let path = fixture();
        let info = media::probe(&path).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(path, info);
        video.append(id);
        video.split_at(1.0);
        video.split_at(2.0);
        let clip = |video: &VideoTrack, time| video.clip_at(time).unwrap().clip.id;
        let (before, middle) = (clip(&video, 0.5), clip(&video, 1.5));
        let fine = Look {
            cutout: Some(Cutout { quality: Quality::Fine, ..Cutout::default() }),
            ..Look::default()
        };
        video.set_look(middle, fine);
        assert!(!video.cuts_out_finely(0.2, 0.9) && !video.cuts_out_finely(2.1, 2.3));
        // Half a second past each cut.
        for clip in [before, middle] {
            video.set_transition(clip, Some(Transition { kind: TransitionKind::Dissolve, duration: 1.0 }));
        }
        for (start, end) in [(0.2, 0.7), (0.7, 0.7), (2.1, 2.3), (2.3, 2.3)] {
            assert!(video.cuts_out_finely(start, end), "{start} to {end}");
        }
        for (start, end) in [(0.0, 0.4), (0.4, 0.4), (2.6, 2.8), (2.6, 2.6)] {
            assert!(!video.cuts_out_finely(start, end), "{start} to {end}");
        }
    }

    #[test]
    fn a_fine_cutout_waits_for_its_model() {
        use crate::cutout::Cutout;
        use crate::look::Look;
        use crate::video_track::{LaneKind, TrackId};

        let path = fixture();
        let info = media::probe(&path).unwrap();
        let mut video = VideoTrack::default();
        let id = video.add_media(path, info);
        let main = video.append(id).unwrap();
        let with = |quality| Look { cutout: Some(Cutout { quality, ..Cutout::default() }), ..Look::default() };
        let output = |range| OutputOptions { range, ..OutputOptions::default() };
        video.set_look(main, with(Quality::Fast));
        assert!(!needs_fine_model(&video, &output(None)));
        // One set to fine, over the end of the main track, and frozen after.
        let over = video.add_to_lane(LaneKind::Video, id, 2.0).unwrap();
        video.set_look(over, with(Quality::Fine));
        assert!(video.cuts_out_finely(0.0, 3.0) && !video.cuts_out_finely(0.0, 1.5));
        assert!(video.cuts_out_finely(2.5, 2.5), "a single picture");
        let lane = video.lanes()[0].id;
        video.set_hidden(TrackId::Lane(lane), true);
        assert!(!video.cuts_out_finely(0.0, 5.0));
        video.set_look(main, with(Quality::Fine));
        let frozen = video.freeze_at(1.0, 1.0).unwrap();
        assert_eq!(video.look(frozen), Some(with(Quality::Fine)));

        if Quality::Fine.is_ready() {
            return;
        }
        assert!(needs_fine_model(&video, &output(Some((0.0, 0.5)))));
        let sound = OutputOptions { format: ExportFormat::Wav, ..OutputOptions::default() };
        assert!(!needs_fine_model(&video, &sound), "sound needs no picture");
        let out = std::env::temp_dir().join(format!("gume-fine-{}.mp4", std::process::id()));
        let job = ExportJob {
            duration: video.duration(),
            video,
            captions: CaptionTrack::default(),
            texts: CaptionTrack::default(),
            options: ExportOptions { resolution: Resolution::Source, ..ExportOptions::default() },
        };
        let events = spawn(job, out.clone(), Arc::new(AtomicBool::new(false)));
        let failed = events.iter().find_map(|event| match event {
            ExportEvent::Failed(error) => Some(error),
            ExportEvent::Done { .. } => panic!("exported something else"),
            ExportEvent::Progress(_) => None,
        });
        assert_eq!(failed.as_deref(), Some(FINE_MODEL_MISSING));
        assert!(!out.exists());
    }

    /// Downloads Cisco's codec, so it only runs when asked for:
    /// `cargo test -p gume-editor openh264 -- --ignored`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs the network"]
    fn openh264_encodes_h264() {
        crate::openh264::prepare().unwrap();
        let out = std::env::temp_dir().join(format!("gume-h264-{}.mp4", std::process::id()));
        let settings = EncodeSettings {
            width: 320,
            height: 180,
            frame_rate: 30,
            sample_rate: SAMPLE_RATE,
            bits_per_pixel: 0.2,
        };
        let mut encoder = Encoder::create(&out, settings).unwrap();
        assert_eq!(encoder.video_encoder_name(), "openh264");
        for index in 0..90u32 {
            let red = if index < 45 { 220 } else { 20 };
            encoder.write_video(&[20u8, 20, red, 255].repeat(320 * 180)).unwrap();
            encoder.write_audio(&vec![0.0; 3200]).unwrap();
        }
        encoder.finish().unwrap();
        let info = media::probe(&out).unwrap();
        assert!((info.duration - 3.0).abs() < 0.1, "{}", info.duration);
        let mut decoder = media::VideoDecoder::open(&out, 320, 180).unwrap();
        let mut red = |time| decoder.frame_at(time).unwrap().unwrap().bgra[2];
        // Backwards too: seeking needs the keyframes marked.
        assert!(red(0.5) > 180 && red(2.5) < 60 && red(1.0) > 180);
        let _ = std::fs::remove_file(out);
    }
}
