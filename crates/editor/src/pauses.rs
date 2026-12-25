//! Finds the pauses in what is said, to cut them out: the stretches where
//! every recording that plays is down to the sound of its room.

use std::collections::HashMap;

use crate::video_track::{LaneId, MediaId, VideoTrack};

/// Values per second in the sound outlines this reads (`media::peaks`), and
/// the steps the timeline is looked at in.
pub const PEAKS_PER_SECOND: u32 = 50;
const STEPS: f64 = PEAKS_PER_SECOND as f64;
/// In decibels, like all levels here. Below this is silence.
const SILENCE: f32 = -75.0;
/// A recording that never gets above this has nothing to hear.
const FAINT: f32 = -60.0;
/// Or has fewer steps than this that do: a click, not even a short word.
const WORD: usize = 5;
/// Steps looked at together to tell a room from a voice: short enough to
/// fit in any pause, long enough for a voice to go up and down in.
const WINDOW: usize = 15;
/// A room's sound stays within this much; a voice doesn't.
const STEADY: f32 = 10.0;
/// The least there must be between the room and the voice.
const CLEAR: f32 = 15.0;
/// The room is judged by the windows this near, when there are enough of
/// them: someone turns a fan off, or moves on to another one.
const NEAR: usize = 30;
const ENOUGH: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PauseOptions {
    /// The shortest pause to cut, in seconds.
    pub shortest: f64,
    /// Seconds of it to leave beside what is said.
    pub keep: f64,
}

impl Default for PauseOptions {
    fn default() -> Self {
        Self { shortest: 0.7, keep: 0.15 }
    }
}

/// Why pauses can't be looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPauses {
    /// The sound outline of this media isn't there yet. It may never be, if
    /// the file is gone or its sound can't be read: don't just wait for it.
    NotReady(MediaId),
    /// Nothing is heard but music.
    NoSound,
    /// The voice can't be told from what is behind it.
    Unclear,
}

/// What an outline says about its recording.
enum Recording {
    Silent,
    /// Any of it may be a voice.
    Unclear,
    /// Up to this level, for each window, it is only the room.
    Rooms(Vec<f32>),
}

fn level(peak: f32) -> f32 {
    (20.0 * peak.log10()).max(SILENCE)
}

/// The value that `part` of the others are below.
fn ranked(mut values: Vec<f32>, part: f64) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    values.get((values.len() as f64 * part) as usize).copied()
}

impl Recording {
    fn new(peaks: &[f32]) -> Self {
        let levels: Vec<f32> = peaks.iter().map(|peak| level(*peak)).collect();
        // Of what can be heard: one sentence in an hour of silence counts.
        let loud: Vec<f32> = levels.iter().copied().filter(|level| *level > FAINT).collect();
        let Some(voice) = Some(loud).filter(|loud| loud.len() >= WORD).and_then(|loud| ranked(loud, 0.98)) else {
            return Self::Silent;
        };
        let windows = levels.chunks(WINDOW).map(|window| {
            window.iter().fold((0f32, SILENCE), |(low, high), &level| (low.min(level), high.max(level)))
        });
        let rooms: Vec<(usize, f32)> = windows
            .enumerate()
            // Calls and cleaned-up sound go fully silent between words. That
            // is their room, even if no pause is long enough for a window.
            .filter(|(_, (low, high))| *low <= SILENCE || (high - low <= STEADY && *high <= voice - CLEAR))
            .map(|(window, (low, high))| (window, if low <= SILENCE { low } else { high }))
            .collect();
        // A low one: better to miss a pause than to cut a quiet voice.
        let typical = |rooms: &[(usize, f32)]| ranked(rooms.iter().map(|(_, room)| *room).collect(), 0.25);
        let Some(everywhere) = typical(&rooms) else {
            return Self::Unclear;
        };
        let at = |window: usize| {
            let first = rooms.partition_point(|(at, _)| at + NEAR < window);
            let past = rooms.partition_point(|(at, _)| *at <= window + NEAR);
            let near = Some(&rooms[first..past]).filter(|near| near.len() >= ENOUGH).and_then(typical);
            let room = near.unwrap_or(everywhere);
            room + ((voice - room) / 3.0).min(10.0)
        };
        Self::Rooms((0..levels.len().div_ceil(WINDOW)).map(at).collect())
    }

    /// Whether these steps of the outline have more than the room in them.
    fn is_voice(&self, peaks: &[f32], from: usize, to: usize) -> bool {
        (from..to.min(peaks.len())).any(|step| match self {
            Self::Silent => false,
            Self::Unclear => true,
            Self::Rooms(rooms) => level(peaks[step]) > rooms[step / WINDOW],
        })
    }
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Step {
    /// No recording plays: a title, photos, music alone. Not a pause.
    Nothing,
    Quiet,
    Sound,
}

/// The pauses, in timeline seconds and in order, for
/// `EditState::remove_ranges`. `peaks` gives the sound outline of a media
/// item. Music, the same tracks as there, isn't listened to.
pub fn find_pauses<'a>(
    video: &VideoTrack,
    peaks: impl Fn(MediaId) -> Option<&'a [f32]>,
    music: &[LaneId],
    options: PauseOptions,
) -> Result<Vec<(f64, f64)>, NoPauses> {
    let voices = video.voices(music);
    let mut recordings = HashMap::new();
    for (media, ..) in &voices {
        if !recordings.contains_key(media) {
            let peaks = peaks(*media).ok_or(NoPauses::NotReady(*media))?;
            recordings.insert(*media, (Recording::new(peaks), peaks));
        }
    }
    let end = voices.iter().map(|(_, start, heard)| start + heard.end()).fold(0.0, f64::max);
    let mut steps = vec![Step::Nothing; (end * STEPS).ceil() as usize];
    let mut unclear = false;
    for (media, start, heard) in &voices {
        let (recording, peaks) = &recordings[media];
        if matches!(recording, Recording::Silent) {
            continue;
        }
        unclear |= matches!(recording, Recording::Unclear);
        let from = start + heard.offset;
        // The place in the outline of what is heard at a step's edge.
        let place = |step: usize| {
            let into = (step as f64 / STEPS - from).clamp(0.0, heard.duration);
            let into = if heard.reversed { heard.duration - into } else { into };
            (heard.source_start + into * heard.speed) * STEPS
        };
        let last = (((from + heard.duration) * STEPS).ceil() as usize).min(steps.len());
        for step in (from * STEPS) as usize..last {
            let (a, b) = (place(step), place(step + 1));
            let voice = recording.is_voice(peaks, a.min(b) as usize, a.max(b).ceil() as usize);
            let now = if voice { Step::Sound } else { Step::Quiet };
            if now > steps[step] {
                steps[step] = now;
            }
        }
    }
    if steps.iter().all(|step| *step == Step::Nothing) {
        return Err(NoPauses::NoSound);
    }
    let (mut pauses, mut past) = (Vec::new(), 0);
    for run in steps.chunk_by(|a, b| a == b) {
        let first = past;
        past += run.len();
        if run[0] != Step::Quiet || (run.len() as f64) < options.shortest * STEPS {
            continue;
        }
        let beside = |step: Option<&Step>| if step == Some(&Step::Sound) { options.keep } else { 0.0 };
        let from = first as f64 / STEPS + beside(first.checked_sub(1).and_then(|step| steps.get(step)));
        let to = (past as f64 / STEPS - beside(steps.get(past))).min(end);
        if to - from > 1.0 / STEPS {
            pauses.push((from, to));
        }
    }
    if unclear && pauses.is_empty() { Err(NoPauses::Unclear) } else { Ok(pauses) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::{CaptionTrack, Edge};
    use crate::history::EditState;
    use crate::keyframes::Property;
    use crate::video_track::{ClipId, LaneKind, LaneTarget, TrackId};
    use std::f64::consts::TAU;

    const RATE: usize = 8_000;

    /// Speech-like sound at `time`: a buzz in syllables of all sizes, with a
    /// soft consonant between them, about 1 at its loudest.
    fn voice(time: f64) -> f64 {
        let beat = time * 4.3;
        let syllable = beat.floor();
        let size = 0.35 + 0.65 * (syllable * 12.9898).sin().abs();
        let open = (beat.fract() * TAU / 2.0).sin().powi(2);
        let buzz: f64 = (1..6).map(|n| (time * 140.0 * f64::from(n) * TAU).sin() / f64::from(n)).sum();
        buzz / 1.8 * (0.03 + 0.97 * open * size)
    }

    /// Even noise, 1 at its loudest.
    fn noise(time: f64) -> f64 {
        let n = (time * RATE as f64).round() as u64;
        let mixed = (n ^ (n >> 7)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (mixed ^ (mixed >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) as f64 / u64::MAX as f64 * 2.0 - 1.0
    }

    fn music(time: f64) -> f64 {
        let note = 220.0 * 2f64.powf((time * 2.0).floor() % 7.0 / 12.0);
        ((time * note * TAU).sin() + (time * note * 1.5 * TAU).sin()) * 0.5
    }

    fn outline(seconds: f64, sound: impl Fn(f64) -> f64) -> Vec<f32> {
        let bucket = RATE / PEAKS_PER_SECOND as usize;
        let samples: Vec<f64> = (0..(seconds * RATE as f64) as usize).map(|n| sound(n as f64 / RATE as f64)).collect();
        samples.chunks(bucket).map(|part| part.iter().fold(0f32, |most, x| most.max(x.abs() as f32))).collect()
    }

    fn within(time: f64, ranges: &[(f64, f64)]) -> bool {
        ranges.iter().any(|(from, to)| (*from..*to).contains(&time))
    }

    /// Where nobody speaks in `talk`; the third is too short to cut.
    const PAUSES: [(f64, f64); 4] = [(4.0, 6.0), (10.0, 11.0), (14.0, 14.5), (18.0, 21.0)];
    const TALK: f64 = 25.0;

    fn talk(time: f64) -> f64 {
        if within(time, &PAUSES) { 0.0 } else { voice(time) * 0.5 }
    }

    #[derive(Default)]
    struct Timeline {
        video: VideoTrack,
        peaks: HashMap<MediaId, Vec<f32>>,
    }

    impl Timeline {
        fn media(&mut self, seconds: f64, sound: impl Fn(f64) -> f64) -> MediaId {
            let video = Some(media::VideoInfo { width: 640, height: 360, frame_rate: 30.0 });
            let info = media::MediaInfo { duration: seconds, video, has_audio: true, still: false };
            let id = self.video.add_media("a.mp4".into(), info);
            self.peaks.insert(id, outline(seconds, sound));
            id
        }

        fn of(sound: impl Fn(f64) -> f64) -> (Self, ClipId) {
            let mut timeline = Self::default();
            let media = timeline.media(TALK, sound);
            let clip = timeline.video.append(media).unwrap();
            (timeline, clip)
        }

        fn lane(&self, clip: ClipId) -> LaneId {
            self.video.lane_clip(clip).unwrap().0.id
        }

        fn find_with(&self, music: &[LaneId], options: PauseOptions) -> Result<Vec<(f64, f64)>, NoPauses> {
            find_pauses(&self.video, |id| self.peaks.get(&id).map(Vec::as_slice), music, options)
        }

        fn find(&self) -> Result<Vec<(f64, f64)>, NoPauses> {
            self.find_with(&[], PauseOptions::default())
        }
    }

    /// Checks the cuts leave `keep` beside each of these pauses, give or
    /// take three steps: a soft syllable is as good as none.
    #[track_caller]
    fn cuts(found: &[(f64, f64)], pauses: &[(f64, f64)], keep: f64) {
        assert_eq!(found.len(), pauses.len(), "{found:?}");
        for ((from, to), pause) in found.iter().zip(pauses) {
            assert!((from - pause.0 - keep).abs() < 0.061 && (pause.1 - keep - to).abs() < 0.061, "{found:?}");
        }
    }

    const LONG: [(f64, f64); 3] = [PAUSES[0], PAUSES[1], PAUSES[3]];

    #[test]
    fn finds_the_pauses_in_any_room() {
        // Up to 26 dB under the voice; and as quiet as a file can be.
        for room in [0.0, 0.0005, 0.005, 0.025] {
            let (timeline, _) = Timeline::of(|t| talk(t) + noise(t) * room);
            cuts(&timeline.find().unwrap(), &LONG, 0.15);
        }
        // The same recorded far too low.
        let (timeline, _) = Timeline::of(|t| (talk(t) + noise(t) * 0.01) * 0.05);
        cuts(&timeline.find().unwrap(), &LONG, 0.15);
        let short = PauseOptions { shortest: 0.4, keep: 0.05 };
        cuts(&timeline.find_with(&[], short).unwrap(), &PAUSES, 0.05);
    }

    #[test]
    fn the_room_may_change() {
        let mut timeline = Timeline::default();
        let media = timeline.media(2.0 * TALK, |t| talk(t % TALK) + noise(t) * if t < TALK { 0.012 } else { 0.001 });
        timeline.video.append(media).unwrap();
        let twice: Vec<_> = LONG.into_iter().chain(LONG.map(|(from, to)| (from + TALK, to + TALK))).collect();
        cuts(&timeline.find().unwrap(), &twice, 0.15);
    }

    #[test]
    fn a_quiet_voice_is_not_a_pause() {
        // Someone further away, 18 dB lower, answers in two of the pauses.
        let far = |t: f64| if t > 5.0 { voice(t) * 0.5 * 0.125 } else { 0.0 };
        let (timeline, _) = Timeline::of(|t| if talk(t) == 0.0 { far(t) } else { talk(t) } + noise(t) * 0.002);
        cuts(&timeline.find().unwrap(), &[(4.0, 5.0)], 0.15);
        // The same recorded far too low.
        let low = |t: f64| (if talk(t) == 0.0 { far(t) } else { talk(t) } + noise(t) * 0.002) * 0.06;
        cuts(&Timeline::of(low).0.find().unwrap(), &[(4.0, 5.0)], 0.15);
    }

    #[test]
    fn unclear_sound_is_left_alone() {
        // Music in the recording itself, a voice without a pause, a tone.
        for sound in [(|t| talk(t) + music(t) * 0.2) as fn(f64) -> f64, |t| voice(t) * 0.5, |t| (t * 900.0).sin()] {
            let (timeline, _) = Timeline::of(sound);
            assert_eq!(timeline.find(), Err(NoPauses::Unclear));
        }
    }

    #[test]
    fn music_on_its_own_track_doesnt_count() {
        let (mut timeline, _) = Timeline::of(talk);
        let media = timeline.media(TALK, |t| music(t) * 0.3);
        let song = timeline.video.add_to_lane(LaneKind::Audio, media, 0.0).unwrap();
        let lane = timeline.lane(song);
        assert_eq!(timeline.find(), Err(NoPauses::Unclear), "it could be anything");
        cuts(&timeline.find_with(&[lane], PauseOptions::default()).unwrap(), &LONG, 0.15);
        timeline.video.set_lane_duck(lane, true);
        cuts(&timeline.find().unwrap(), &LONG, 0.15);
        // Nor does what isn't heard.
        timeline.video.set_lane_duck(lane, false);
        timeline.video.set_muted(TrackId::Lane(lane), true);
        cuts(&timeline.find().unwrap(), &LONG, 0.15);
        timeline.video.set_muted(TrackId::Lane(lane), false);
        timeline.video.set_volume(song, 0.0);
        cuts(&timeline.find().unwrap(), &LONG, 0.15);
    }

    #[test]
    fn a_voice_over_is_never_cut() {
        let (mut timeline, _) = Timeline::of(talk);
        // It speaks from 18 to 20, and is done.
        let media = timeline.media(3.0, |t| if t < 2.0 { voice(t) * 0.4 } else { 0.0 });
        timeline.video.add_to_lane(LaneKind::Audio, media, 18.0).unwrap();
        cuts(&timeline.find().unwrap(), &[LONG[0], LONG[1], (20.0, 21.0)], 0.15);
    }

    /// One long take that is silent but for a sentence.
    #[test]
    fn a_voice_that_speaks_once_is_heard() {
        for room in [0.0, 0.0005] {
            let (mut timeline, _) = Timeline::of(talk);
            let media = timeline.media(300.0, |t| if within(t, &[(18.0, 20.0)]) { voice(t) * 0.4 } else { noise(t) * room });
            let clip = timeline.video.add_to_lane(LaneKind::Audio, media, 0.0).unwrap();
            timeline.video.trim_lane_clip(clip, Edge::End, TALK - 300.0);
            cuts(&timeline.find().unwrap(), &[LONG[0], LONG[1], (20.0, 21.0)], 0.15);
            // By itself, it is still something to hear.
            timeline.video.set_muted(TrackId::Main, true);
            cuts(&timeline.find().unwrap(), &[(-0.15, 18.0), (20.0, 25.15)], 0.15);
        }
    }

    /// Calls and cleaned-up sound go fully silent between words. What is
    /// soft in them isn't the room.
    #[test]
    fn a_quiet_voice_in_cleaned_up_sound_is_not_a_pause() {
        // Someone who mumbles, 16 dB lower, from 25 to 50.
        let mumble = |t: f64| (t * 140.0 * TAU).sin() * (0.06 + 0.02 * (t * 9.0).sin());
        let (mut timeline, clip) = (Timeline::default(), |t: f64| talk(t % TALK) > 0.0 || talk(t % TALK) < 0.0);
        let media = timeline.media(3.0 * TALK, |t| match clip(t) {
            false => 0.0,
            true if within(t, &[(TALK, 2.0 * TALK)]) => mumble(t),
            true => talk(t % TALK),
        });
        timeline.video.append(media).unwrap();
        let all: Vec<_> = [0.0, TALK, 2.0 * TALK].iter().flat_map(|at| LONG.map(|(from, to)| (from + at, to + at))).collect();
        cuts(&timeline.find().unwrap(), &all, 0.15);
        // Nor when it only stops for a breath.
        let mut timeline = Timeline::default();
        let media = timeline.media(2.0 * TALK, |t| match t < TALK {
            true => talk(t),
            false if t % 0.8 < 0.1 => 0.0,
            false => mumble(t),
        });
        timeline.video.append(media).unwrap();
        cuts(&timeline.find().unwrap(), &LONG, 0.15);
    }

    #[test]
    fn only_recordings_have_pauses() {
        let (mut timeline, _) = Timeline::of(talk);
        // Silent files, freezes and gaps between voice-overs are no pauses.
        let silent = timeline.media(10.0, |_| 0.0);
        timeline.video.append(silent).unwrap();
        let media = timeline.media(2.0, |t| voice(t) * 0.4);
        timeline.video.add_to_lane(LaneKind::Audio, media, 33.0).unwrap();
        cuts(&timeline.find().unwrap(), &LONG, 0.15);
        timeline.video.freeze_at(5.0, 4.0).unwrap();
        let found = timeline.find().unwrap();
        // What is on either side of the freeze still is one.
        assert!(found.iter().all(|(from, to)| *to <= 5.001 || *from >= 8.999) && found.len() == 4, "{found:?}");

        assert_eq!(Timeline::default().find(), Err(NoPauses::NoSound));
        assert_eq!(Timeline::of(|_| 0.0).0.find(), Err(NoPauses::NoSound));
        timeline.peaks.remove(&media);
        assert_eq!(timeline.find(), Err(NoPauses::NotReady(media)));
    }

    #[test]
    fn it_listens_through_trims_speeds_and_reverse() {
        let (mut timeline, clip) = Timeline::of(|t| talk(t) + noise(t) * 0.003);
        timeline.video.trim(clip, Edge::Start, 3.0);
        timeline.video.set_speed(clip, 2.0);
        // The one of a second is now too short.
        cuts(&timeline.find().unwrap(), &[(0.5, 1.5), (7.5, 9.0)], 0.15);
        timeline.video.set_reversed(clip, true);
        cuts(&timeline.find().unwrap(), &[(2.0, 3.5), (9.5, 10.5)], 0.15);
        // The picture alone is faster: the sound goes at its own pace.
        timeline.video.set_reversed(clip, false);
        timeline.video.set_speed(clip, 1.0);
        timeline.video.set_picture_speed_only(clip, true);
        timeline.video.set_speed(clip, 2.0);
        cuts(&timeline.find().unwrap(), &[(1.0, 3.0), (7.0, 8.0)], 0.15);
        // On another track, later.
        timeline.video.set_picture_speed_only(clip, false);
        timeline.video.set_speed(clip, 1.0);
        assert!(timeline.video.main_to_lane(clip, LaneTarget::New(0), 10.0));
        cuts(&timeline.find().unwrap(), &[(11.0, 13.0), (17.0, 18.0), (25.0, 28.0)], 0.15);
        timeline.video.add_keyframe(clip, Property::Volume, 0.0);
        assert_eq!(timeline.find().unwrap().len(), 3);
    }

    /// From a file to the cut timeline, by way of the outline the app makes.
    #[test]
    fn cutting_them_leaves_every_word() {
        let path = std::env::temp_dir().join(format!("opencut-pauses-{}.wav", std::process::id()));
        let samples: Vec<f32> = (0..TALK as usize * RATE)
            .map(|n| n as f64 / RATE as f64)
            .flat_map(|t| [(talk(t) + noise(t) * 0.005) as f32; 2])
            .collect();
        let mut wav = crate::record::WavWriter::create(&path, RATE as u32, 2).unwrap();
        wav.write(&samples).unwrap();
        wav.finish().unwrap();
        let peaks = media::peaks(&path, PEAKS_PER_SECOND).unwrap();
        std::fs::remove_file(&path).unwrap();

        let (mut timeline, _) = Timeline::of(|_| 0.0);
        let id = timeline.video.media()[0].id;
        timeline.peaks.insert(id, peaks);
        let found = timeline.find().unwrap();
        cuts(&found, &LONG, 0.15);
        let (captions, texts) = (CaptionTrack::default(), CaptionTrack::default());
        let mut state = EditState { captions, texts, video: timeline.video.clone() };
        let gone = state.remove_ranges(&found, &[]).unwrap();
        assert!((gone - found.iter().map(|(from, to)| to - from).sum::<f64>()).abs() < 1e-9);
        assert!((state.video.duration() - (TALK - gone)).abs() < 1e-9);
        timeline.video = state.video;
        // All that is said is still there, and there is nothing more to cut.
        let media = |clip: &crate::video_track::Clip| (clip.source_start, clip.source_start + clip.duration);
        let kept: Vec<_> = timeline.video.placed().map(|placed| media(placed.clip)).collect();
        let said = (0..(TALK * 100.0) as usize).map(|n| n as f64 / 100.0).filter(|t| !within(*t, &PAUSES));
        assert!(said.into_iter().all(|t| within(t, &kept)));
        assert_eq!(timeline.find(), Ok(Vec::new()));
    }
}
