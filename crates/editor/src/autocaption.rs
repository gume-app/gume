//! Automatic captions: the timeline's sound, transcribed on this machine by
//! whisper.cpp. The speech model is downloaded once, on first use, from a
//! pinned upload and checked against its SHA-256.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::captions::{CueText, WordTiming};
use crate::download::ModelFile;
use crate::mixer::TrackAudio;
use crate::video_track::AudioSource;

/// Whisper listens at 16 kHz.
const SAMPLE_RATE: u32 = 16_000;
/// Longest caption, in characters, before whisper starts a new one.
const MAX_CAPTION_CHARS: i32 = 42;

/// The models' home: an exact revision, so the checksums never go stale.
const MODEL_BASE_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1";

/// The language spoken, or automatic detection. Every model knows all of
/// them, so picking another language never needs a download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    /// Whisper's code, or "auto".
    code: &'static str,
    name: &'static str,
}

impl Language {
    pub const AUTO: Self = Self { code: "auto", name: "Auto" };

    /// Common languages, named in their own language.
    pub const ALL: [Self; 31] = [
        Self::AUTO,
        Self { code: "pt", name: "Português" },
        Self { code: "en", name: "English" },
        Self { code: "es", name: "Español" },
        Self { code: "fr", name: "Français" },
        Self { code: "de", name: "Deutsch" },
        Self { code: "it", name: "Italiano" },
        Self { code: "nl", name: "Nederlands" },
        Self { code: "pl", name: "Polski" },
        Self { code: "ru", name: "Русский" },
        Self { code: "uk", name: "Українська" },
        Self { code: "tr", name: "Türkçe" },
        Self { code: "ar", name: "العربية" },
        Self { code: "he", name: "עברית" },
        Self { code: "hi", name: "हिन्दी" },
        Self { code: "ja", name: "日本語" },
        Self { code: "ko", name: "한국어" },
        Self { code: "zh", name: "中文" },
        Self { code: "id", name: "Bahasa Indonesia" },
        Self { code: "vi", name: "Tiếng Việt" },
        Self { code: "th", name: "ไทย" },
        Self { code: "sv", name: "Svenska" },
        Self { code: "da", name: "Dansk" },
        Self { code: "no", name: "Norsk" },
        Self { code: "fi", name: "Suomi" },
        Self { code: "cs", name: "Čeština" },
        Self { code: "el", name: "Ελληνικά" },
        Self { code: "ro", name: "Română" },
        Self { code: "hu", name: "Magyar" },
        Self { code: "ca", name: "Català" },
        Self { code: "gl", name: "Galego" },
    ];

    pub fn label(self) -> &'static str {
        self.name
    }

    /// Whisper's code ("pt", "en", … or "auto").
    pub fn code_str(self) -> &'static str {
        self.code
    }

    /// The language with this code, or automatic.
    pub fn from_code(code: &str) -> Self {
        Self::ALL.into_iter().find(|l| l.code == code).unwrap_or(Self::AUTO)
    }

    fn code(self) -> &'static str {
        self.code
    }

    /// The computer's language when it is in the list, else automatic.
    pub fn from_system() -> Self {
        let locale = sys_locale::get_locale().unwrap_or_default().to_lowercase();
        let prefix = locale.split(['-', '_']).next().unwrap_or_default();
        Self::ALL
            .into_iter()
            .skip(1)
            .find(|language| language.code == prefix)
            .unwrap_or(Self::AUTO)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Fast,
    Better,
    Best,
}

impl Quality {
    fn model(self) -> ModelFile {
        let (file, size, sha256) = match self {
            // Both multilingual, 8-bit quantized.
            Self::Fast => (
                "ggml-base-q8_0.bin",
                81_768_585,
                "c577b9a86e7e048a0b7eada054f4dd79a56bbfa911fbdacf900ac5b567cbb7d9",
            ),
            Self::Better => (
                "ggml-small-q8_0.bin",
                264_464_607,
                "49c8fb02b65e6049d5fa6c04f81f53b867b5ec9540406812c643f177317f779f",
            ),
            // Medium, 5-bit: the most accurate, and the slowest.
            Self::Best => (
                "ggml-medium-q5_0.bin",
                539_212_467,
                "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
            ),
        };
        ModelFile { what: "speech model", url: format!("{MODEL_BASE_URL}/{file}"), file, size, sha256 }
    }

    pub const ALL: [Self; 3] = [Self::Fast, Self::Better, Self::Best];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast => "Faster",
            Self::Better => "Better",
            Self::Best => "Best",
        }
    }

    /// The download size in MB, for the prompt.
    pub fn megabytes(self) -> u64 {
        self.model().megabytes()
    }

    pub fn is_downloaded(self) -> bool {
        self.model().is_downloaded()
    }
}

/// Start, end and text, in seconds.
pub type Cue = (f64, f64, CueText);

pub enum Event {
    Downloading(f32),
    Reading,
    Transcribing(f32),
    /// Start, end and words, timed from the start of what was heard.
    Done(Vec<Cue>),
    Failed(String),
}

/// Downloads a model without transcribing anything.
pub fn spawn_download(quality: Quality, cancel: Arc<AtomicBool>) -> flume::Receiver<Event> {
    let (events, receiver) = flume::unbounded();
    std::thread::Builder::new()
        .name("model-download".into())
        .spawn(move || {
            let result = fetch(quality, &cancel, &events);
            let _ = events.send(match result {
                Ok(()) => Event::Done(Vec::new()),
                Err(error) => Event::Failed(error),
            });
        })
        .expect("failed to start the model download thread");
    receiver
}

pub fn spawn(
    plan: Vec<AudioSource>,
    duration: f64,
    quality: Quality,
    language: Language,
    cancel: Arc<AtomicBool>,
) -> flume::Receiver<Event> {
    let (events, receiver) = flume::unbounded();
    std::thread::Builder::new()
        .name("auto-captions".into())
        .spawn(move || {
            let result = run(plan, duration, quality, language, &cancel, &events);
            let _ = events.send(match result {
                Ok(cues) => Event::Done(cues),
                Err(error) => Event::Failed(error),
            });
        })
        .expect("failed to start the auto-caption thread");
    receiver
}

fn run(
    plan: Vec<AudioSource>,
    duration: f64,
    quality: Quality,
    language: Language,
    cancel: &Arc<AtomicBool>,
    events: &flume::Sender<Event>,
) -> Result<Vec<Cue>, String> {
    if !plan.iter().any(|segment| segment.has_audio) {
        return Err("No sound on the timeline to transcribe".into());
    }
    fetch(quality, cancel, events)?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Cancelled".into());
    }

    let _ = events.send(Event::Reading);
    let mut parts = Vec::new();
    for (plan, part) in listening_parts(plan, duration) {
        parts.push((timeline_audio(plan, part.duration, cancel)?, part));
    }
    transcribe(&quality.model().path(), &parts, language, cancel, events)
}

/// A stretch to transcribe by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    /// Where it is on the timeline, from the start of the plan.
    start: f64,
    duration: f64,
    /// It is listened to forwards, but plays backwards.
    reversed: bool,
}

impl Part {
    /// A cue heard in this part, where it is on the timeline. Words said
    /// backwards don't follow the text, so those timings are left out: a
    /// highlight runs through the text the way it is read.
    fn place(&self, (start, end, text): Cue) -> Cue {
        if self.reversed {
            let start = start.min(self.duration);
            let after = (self.duration - end).max(0.0);
            (self.start + after, self.start + self.duration - start, CueText::from(text.text))
        } else {
            (self.start + start, self.start + end, text)
        }
    }
}

/// Everything that plays forwards, mixed, then each reversed clip alone and
/// turned around: nobody understands speech backwards.
fn listening_parts(plan: Vec<AudioSource>, duration: f64) -> Vec<(Vec<AudioSource>, Part)> {
    let (backward, forward): (Vec<_>, Vec<_>) = plan.into_iter().partition(|source| source.reversed);
    let mut parts = Vec::new();
    if forward.iter().any(|source| source.has_audio) {
        parts.push((forward, Part { start: 0.0, duration, reversed: false }));
    }
    for source in backward.into_iter().filter(|source| source.has_audio) {
        let part = Part { start: source.start, duration: source.duration, reversed: true };
        let turned = AudioSource {
            start: 0.0,
            source_start: (source.source_start - source.duration * source.speed).max(0.0),
            reversed: false,
            volume: 1.0,
            volume_keys: Default::default(),
            fade_in: 0.0,
            fade_out: 0.0,
            clip_offset: 0.0,
            clip_length: source.duration,
            duck: false,
            ..source
        };
        parts.push((vec![turned], part));
    }
    parts
}

/// Downloads the model, unless it is there.
fn fetch(quality: Quality, cancel: &AtomicBool, events: &flume::Sender<Event>) -> Result<(), String> {
    if quality.is_downloaded() {
        return Ok(());
    }
    quality.model().download(cancel, |fraction| {
        let _ = events.send(Event::Downloading(fraction));
    })
}

/// The timeline's sound as whisper wants it: mono, 16 kHz.
fn timeline_audio(plan: Vec<AudioSource>, duration: f64, cancel: &AtomicBool) -> Result<Vec<f32>, String> {
    // A robot is harder to understand than the person behind it.
    let plan = plan
        .into_iter()
        .map(|source| AudioSource { sound: source.sound.plain_speech(), ..source })
        .collect();
    let mut track = TrackAudio::new(plan, SAMPLE_RATE);
    let mut mono = Vec::with_capacity((duration * SAMPLE_RATE as f64) as usize + SAMPLE_RATE as usize);
    while let Some(chunk) = track.next_chunk() {
        if cancel.load(Ordering::SeqCst) {
            return Err("Cancelled".into());
        }
        mono.extend(chunk.chunks_exact(2).map(|pair| (pair[0] + pair[1]) * 0.5));
    }
    Ok(mono)
}

fn transcribe(
    model: &std::path::Path,
    parts: &[(Vec<f32>, Part)],
    language: Language,
    cancel: &Arc<AtomicBool>,
    events: &flume::Sender<Event>,
) -> Result<Vec<Cue>, String> {
    let context = WhisperContext::new_with_params(
        model,
        WhisperContextParameters::default(),
    )
    .map_err(|error| format!("Could not load the speech model: {error}"))?;
    let total = parts.iter().map(|(samples, _)| samples.len()).sum::<usize>().max(1) as f32;
    let mut cues = Vec::new();
    let mut before = 0.0;
    for (samples, part) in parts {
        let share = samples.len() as f32 / total;
        let progress = events.clone();
        let progress = move |fraction: f32| {
            let _ = progress.send(Event::Transcribing(before + fraction * share));
        };
        let heard = listen(&context, samples, language, cancel, progress)?;
        cues.extend(heard.into_iter().map(|cue| part.place(cue)));
        before += share;
    }
    cues.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(cues)
}

/// The cues in one stretch of sound, timed from its start.
fn listen(
    context: &WhisperContext,
    samples: &[f32],
    language: Language,
    cancel: &Arc<AtomicBool>,
    progress: impl Fn(f32) + 'static,
) -> Result<Vec<Cue>, String> {
    let mut state = context
        .create_state()
        .map_err(|error| format!("Could not start speech recognition: {error}"))?;

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some(language.code()));
    params.set_n_threads(
        std::thread::available_parallelism()
            .map_or(4, |count| count.get().min(8)) as i32,
    );
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    // Short, caption-sized lines, broken between words.
    params.set_token_timestamps(true);
    params.set_max_len(MAX_CAPTION_CHARS);
    params.set_split_on_word(true);
    progress(0.0);
    params.set_progress_callback_safe(move |percent: i32| progress(percent as f32 / 100.0));
    // whisper.cpp asks this between steps; `true` stops it. (Registered by
    // hand: whisper-rs 0.16's safe wrapper calls the closure through the
    // wrong type and aborts at random.)
    unsafe extern "C" fn should_abort(flag: *mut std::ffi::c_void) -> bool {
        // SAFETY: the pointer is the `AtomicBool` below, alive until `full` returns.
        unsafe { &*(flag as *const AtomicBool) }.load(Ordering::SeqCst)
    }
    // SAFETY: `cancel` outlives the `state.full` call that uses it.
    unsafe {
        params.set_abort_callback(Some(should_abort));
        params.set_abort_callback_user_data(Arc::as_ptr(cancel) as *mut std::ffi::c_void);
    }

    state
        .full(params, samples)
        .map_err(|error| {
            if cancel.load(Ordering::SeqCst) {
                "Cancelled".to_string()
            } else {
                format!("Speech recognition failed: {error}")
            }
        })?;

    let mut cues = Vec::new();
    for segment in state.as_iter() {
        let text = segment.to_str_lossy().map(|text| text.trim().to_string()).unwrap_or_default();
        // Whisper marks non-speech like "[Music]" or "(applause)".
        let marker = (text.starts_with('[') && text.ends_with(']'))
            || (text.starts_with('(') && text.ends_with(')'));
        if text.is_empty() || marker {
            continue;
        }
        // Timestamps are in hundredths of a second.
        let start = segment.start_timestamp() as f64 / 100.0;
        let end = (segment.end_timestamp() as f64 / 100.0).max(start + 0.3);
        // Whisper's own marks, like the times, are the tokens from here on.
        let tokens: Vec<_> = (0..segment.n_tokens())
            .filter_map(|index| segment.get_token(index))
            .filter(|token| token.token_id() < context.token_eot())
            .filter_map(|token| {
                let data = token.token_data();
                Some((token.to_bytes().ok()?.to_vec(), data.t0 as f64 / 100.0, data.t1 as f64 / 100.0))
            })
            .collect();
        let words = word_timings(&text, &tokens, (start, end));
        cues.push((start, end, CueText { text, words }));
    }
    Ok(cues)
}

/// When each word of `text` is said, from the start of its cue, given the
/// pieces of it whisper heard and when. Empty if that isn't known.
fn word_timings(text: &str, tokens: &[(Vec<u8>, f64, f64)], (start, end): (f64, f64)) -> Vec<WordTiming> {
    // A piece can end inside a letter, so they are only text together.
    let whole = tokens.iter().flat_map(|(bytes, ..)| bytes.iter().copied()).collect::<Vec<u8>>();
    let Ok(whole) = String::from_utf8(whole) else {
        return Vec::new();
    };
    if whole.trim() != text || tokens.iter().any(|(_, from, to)| *from < 0.0 || to < from) {
        return Vec::new();
    }
    let mut words = Vec::new();
    let mut said = 0.0f64;
    for word in whole.split_whitespace() {
        let from = word.as_ptr() as usize - whole.as_ptr() as usize;
        let range = from..from + word.len();
        let mut at = 0;
        let mut pieces = tokens.iter().filter(|(bytes, ..)| {
            let piece = at..at + bytes.len();
            at = piece.end;
            piece.start < range.end && piece.end > range.start
        });
        let Some(first) = pieces.next() else {
            return Vec::new();
        };
        let last = pieces.last().unwrap_or(first);
        // Never before the word before it, nor outside the cue.
        let inside = |time: f64| (time - start).clamp(said, (end - start).max(said));
        let timing = WordTiming { start: inside(first.1), end: inside(last.2) };
        said = timing.start;
        words.push(WordTiming { end: timing.end.max(timing.start), ..timing });
    }
    // All at one moment: whisper didn't time them.
    let timed = words.last().is_some_and(|last| last.end > words[0].start);
    if timed { words } else { Vec::new() }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn words_are_timed_by_their_pieces() {
        let piece = |text: &str, from: f64, to: f64| (text.as_bytes().to_vec(), from, to);
        let (first, second) = "ç".split_at(0).1.as_bytes().split_at(1);
        let tokens = [
            piece(" Can", 2.0, 2.3),
            (first.to_vec(), 2.3, 2.4),
            (second.to_vec(), 2.4, 2.4),
            piece("ões", 2.4, 2.6),
            piece(" do", 2.7, 2.9),
            piece(" mar", 2.8, 3.4),
            piece(".", 3.4, 3.9),
        ];
        let words = word_timings("Canções do mar.", &tokens, (2.0, 3.5));
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let expected = [(0.0, 0.6), (0.7, 0.9), (0.8, 1.5)];
        assert_eq!(words.len(), 3);
        assert!(words.iter().zip(expected).all(|(w, e)| near(w.start, e.0) && near(w.end, e.1)), "{words:?}");
        // Not what the cue says, or no times: better none.
        assert!(word_timings("Something else", &tokens, (2.0, 3.5)).is_empty());
        assert!(word_timings("a b", &[piece("a", -0.01, -0.01), piece(" b", -0.01, -0.01)], (0.0, 1.0)).is_empty());
        assert!(word_timings("a b", &[piece("a", 1.0, 1.0), piece(" b", 1.0, 1.0)], (1.0, 1.3)).is_empty());
    }

    #[test]
    fn reversed_clips_are_listened_to_forwards() {
        use crate::video_track::{LaneKind, VideoTrack};
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../media/tests/fixtures/rgb-3s.mp4");
        let mut video = VideoTrack::default();
        let media = video.add_media(path.clone(), media::probe(&path).unwrap());
        video.append(media);
        let clip = video.add_to_lane(LaneKind::Audio, media, 1.0).unwrap();
        video.trim_lane_clip(clip, crate::captions::Edge::Start, 1.0);
        video.set_speed(clip, 2.0);
        video.set_reversed(clip, true);
        let (_, placed) = video.lane_clip(clip).unwrap();
        let (start, length, media_start) = (placed.start, placed.duration, placed.source_start);
        let parts = listening_parts(video.audio_plan(0.0), video.duration());
        let [(forward, all), (turned, part)] = &parts[..] else { panic!("{}", parts.len()) };
        assert!(forward.iter().all(|source| !source.reversed) && !all.reversed);
        assert!((turned[0].source_start - media_start).abs() < 1e-9 && !turned[0].reversed);
        assert_eq!((turned[0].start, part.start, part.duration), (0.0, start, length));
        // Said 0.2 to 0.5 s from the stretch's start: heard that long before its end.
        let words = vec![WordTiming { start: 0.0, end: 0.3 }];
        let (from, to, text) = part.place((0.2, 0.5, CueText { text: "hi".into(), words }));
        assert!((from - (start + length - 0.5)).abs() < 1e-9 && (to - (start + length - 0.2)).abs() < 1e-9);
        assert!(text.words.is_empty() && text.text == "hi");
    }

    /// Downloads the fast model (82 MB) and transcribes a speech clip, so
    /// it only runs on request:
    /// `OPENCUT_SPEECH_FIXTURE=clip.mp4 cargo test -- --ignored transcribes`.
    #[test]
    #[ignore]
    fn transcribes_speech_from_the_timeline() {
        let Some(path) = std::env::var_os("OPENCUT_SPEECH_FIXTURE").map(PathBuf::from) else {
            panic!("set OPENCUT_SPEECH_FIXTURE to a video or audio file with speech");
        };
        let info = media::probe(&path).unwrap();
        let duration = info.duration;
        let plan = vec![AudioSource {
            path,
            has_audio: true,
            start: 0.0,
            source_start: 0.0,
            duration,
            volume: 1.0,
            volume_keys: Default::default(),
            master: 1.0,
            speed: 1.0,
            reversed: false,
            fade_in: 0.0,
            fade_out: 0.0,
            clip_offset: 0.0,
            clip_length: duration,
            duck: false,
            sound: Default::default(),
        }];
        let events = spawn(
            plan,
            duration,
            // OPENCUT_SPEECH_QUALITY=better tries the larger model.
            if std::env::var("OPENCUT_SPEECH_QUALITY").as_deref() == Ok("better") {
                Quality::Better
            } else {
                Quality::Fast
            },
            Language::ALL[1],
            Arc::new(AtomicBool::new(false)),
        );
        let cues = loop {
            match events.recv().unwrap() {
                Event::Done(cues) => break cues,
                Event::Failed(error) => panic!("{error}"),
                _ => {}
            }
        };
        for (start, end, text) in &cues {
            eprintln!("{start:6.2} → {end:6.2}  {text:?}");
        }
        assert!(!cues.is_empty());
        let all = cues.iter().map(|(_, _, text)| text.to_lowercase()).collect::<Vec<_>>().join(" ");
        assert!(all.contains("legenda") || all.contains("teste"), "{all}");
        assert!(cues.windows(2).all(|pair| pair[0].0 <= pair[1].0), "in time order");
        assert!(cues.iter().all(|(start, end, _)| start < end && *end <= duration + 1.0));
    }

    /// Only the chosen track is heard, and the captions land where it sits
    /// on the timeline. Same fixture variable as above.
    #[test]
    #[ignore]
    fn transcribes_one_track_in_timeline_time() {
        use crate::video_track::{CaptionSource, LaneKind, VideoTrack};
        let Some(speech) = std::env::var_os("OPENCUT_SPEECH_FIXTURE").map(PathBuf::from) else {
            panic!("set OPENCUT_SPEECH_FIXTURE to a video or audio file with speech");
        };
        let tone = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../media/tests/fixtures/rgb-3s.mp4");
        let mut video = VideoTrack::default();
        let main = video.add_media(tone.clone(), media::probe(&tone).unwrap());
        video.append(main);
        let voice = video.add_media(speech.clone(), media::probe(&speech).unwrap());
        video.add_to_lane(LaneKind::Audio, voice, 3.0).unwrap();
        let lane = video.lanes()[0].id;

        let plan = video.transcription_plan(CaptionSource::Lane(lane)).unwrap();
        assert_eq!(plan.start, 3.0);
        let events = spawn(
            plan.sources,
            plan.end - plan.start,
            Quality::Fast,
            Language::ALL[1],
            Arc::new(AtomicBool::new(false)),
        );
        let cues = loop {
            match events.recv().unwrap() {
                Event::Done(cues) => break cues,
                Event::Failed(error) => panic!("{error}"),
                _ => {}
            }
        };
        let cues: Vec<_> = cues.into_iter().map(|(a, b, t)| (a + plan.start, b + plan.start, t)).collect();
        for (start, end, text) in &cues {
            eprintln!("{start:6.2} → {end:6.2}  {text:?}");
        }
        assert!(cues[0].0 >= 3.0, "captions start where the track does");
        let all = cues.iter().map(|c| c.2.to_lowercase()).collect::<Vec<_>>().join(" ");
        assert!(all.contains("legenda") || all.contains("teste"), "{all}");
    }
}
