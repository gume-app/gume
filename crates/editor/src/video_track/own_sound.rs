//! Speeding up only the picture: the clip's sound keeps its own pace, and
//! so needs its own place in the media. What is heard of any clip, and
//! when, is worked out here alone: the mix, captions, waveforms, beats and
//! measurements all go by it.

use super::*;

/// Less than this is nothing to hear, only rounding.
const NOTHING: f64 = 1e-6;

/// The sound of a clip whose speed is only the picture's: it plays forwards
/// at normal pace, whatever the picture does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnSound {
    /// The media time heard as the clip starts. Outside the sound (even
    /// under 0) where the clip's edge was moved into silence.
    start: f64,
    /// The media time where it goes silent, so that a slower picture never
    /// lets it run into what the next clip plays.
    end: f64,
    /// Seconds of media the picture had when `end` was set: lengthening the
    /// clip past that lengthens the sound too.
    picture: f64,
    /// The clip was cut before its sound starts, or after it is over: the
    /// fade there is the sound's, and the cut itself has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cut_ahead: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cut_over: bool,
}

impl OwnSound {
    /// In step with a picture that plays `length` seconds of media.
    fn new(source_start: f64, length: f64) -> Self {
        Self { start: source_start, end: source_start + length, picture: length, cut_ahead: false, cut_over: false }
    }

    /// The clip starts `grown` timeline seconds earlier (later if negative);
    /// what was heard stays where it was.
    pub(super) fn grow_start(&mut self, grown: f64, speed: f64) {
        self.start -= grown;
        self.picture += grown * speed;
    }

    /// The end of the clip, `duration` long, is about to be cut off: what is
    /// heard before that stays, also where only a longer clip let it play.
    pub(super) fn hold_end(&mut self, duration: f64, speed: f64) {
        self.end = self.end_in(duration, speed);
        self.picture = self.picture.max(duration * speed);
    }

    /// Where it goes silent in a clip `duration` long.
    fn end_in(&self, duration: f64, speed: f64) -> f64 {
        self.end + (duration * speed - self.picture).max(0.0)
    }

    /// The clip got other media, too short for what it played: the sound
    /// starts over in step with the picture.
    pub(super) fn restarted(self, source_start: f64, length: f64) -> Self {
        Self { cut_ahead: self.cut_ahead, cut_over: self.cut_over, ..Self::new(source_start, length) }
    }
}

/// The two sides of a cut through a clip.
pub(super) struct SoundCut {
    pub left: Option<OwnSound>,
    pub right: Option<OwnSound>,
    /// The sound is over by the cut, or only starts after it: its fade
    /// belongs to the side that has it.
    pub over: bool,
    pub ahead: bool,
}

/// Cuts a clip's sound `offset` seconds after the clip starts.
pub(super) fn cut(own: Option<OwnSound>, duration: f64, speed: f64, offset: f64) -> SoundCut {
    let Some(own) = own else {
        return SoundCut { left: None, right: None, over: false, ahead: false };
    };
    let (at, end) = (own.start + offset, own.end_in(duration, speed));
    let mut right = own;
    right.grow_start(-offset, speed);
    let (over, ahead) = (end <= at, at <= 0.0);
    right.cut_ahead = ahead;
    let left = OwnSound { end: end.min(at), picture: offset * speed, cut_over: over, ..own };
    SoundCut { left: Some(left), right: Some(right), over, ahead }
}

/// What is heard of a clip: which stretch of its media, and when.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// Seconds into the clip when it starts, and how long it lasts on the
    /// timeline. The rest of the clip is silent.
    pub offset: f64,
    pub duration: f64,
    /// The earliest media time heard: where it starts, or ends if reversed.
    pub source_start: f64,
    /// Media seconds per timeline second.
    pub speed: f64,
    pub reversed: bool,
}

impl Heard {
    /// Works it out for a clip of media `length` seconds long.
    pub(super) fn new(piece: &Piece, length: f64) -> Option<Self> {
        let Some(own) = piece.own_sound else {
            return Some(Self {
                offset: 0.0,
                duration: piece.duration,
                source_start: piece.source_start,
                speed: piece.speed,
                reversed: piece.reversed,
            });
        };
        let from = own.start.max(0.0);
        let end = own.end_in(piece.duration, piece.speed).min(length);
        let duration = end.min(own.start + piece.duration) - from;
        (duration > NOTHING).then_some(Self {
            offset: from - own.start,
            duration,
            source_start: from,
            speed: 1.0,
            reversed: false,
        })
    }

    /// Seconds into the clip when it is over.
    pub fn end(&self) -> f64 {
        self.offset + self.duration
    }

    /// How long a fade set to `seconds` really is: at most half of what is
    /// heard, however long the clip.
    pub fn fade(&self, seconds: f64) -> f64 {
        seconds.min(self.duration / 2.0)
    }

    /// Whether the rest of a clip `duration` long is silent.
    pub(super) fn ends_before(&self, duration: f64) -> bool {
        self.end() < duration - NOTHING
    }

    /// The media time heard `into` seconds after the clip starts; `None`
    /// where it is silent.
    pub fn media_time(&self, into: f64) -> Option<f64> {
        let at = into - self.offset;
        let at = if self.reversed { self.duration - at } else { at };
        (0.0..=self.duration).contains(&at).then_some(self.source_start + at * self.speed)
    }

    /// When a media time is heard, in seconds from the clip's start; `None`
    /// if it isn't.
    pub fn clip_time(&self, media_time: f64) -> Option<f64> {
        let at = (media_time - self.source_start) / self.speed;
        let at = if self.reversed { self.duration - at } else { at };
        (0.0..self.duration).contains(&at).then_some(self.offset + at)
    }

    /// Seconds of media heard, from `source_start`.
    pub fn media_length(&self) -> f64 {
        self.duration * self.speed
    }
}

impl VideoTrack {
    /// A clip's sound, before its track's settings.
    pub(super) fn piece(&self, id: ClipId) -> Option<Piece> {
        match self.lane_clip(id) {
            Some((lane, clip)) => Some(Piece::lane(clip, lane)),
            None => self.placed().find(|placed| placed.clip.id == id).map(|placed| Piece::main(&placed)),
        }
    }

    /// Which part of its media a clip is heard playing, and when, muted or
    /// not. `None` for what has no sound: photos, freeze frames, silent
    /// files, and a clip cut down to where its own sound is over.
    pub fn heard(&self, id: ClipId) -> Option<Heard> {
        let piece = self.piece(id).filter(|piece| !piece.silent)?;
        let asset = self.asset(piece.media).filter(|asset| asset.info.has_audio)?;
        Heard::new(&piece, asset.info.duration)
    }

    /// Every sound that plays, music aside (see `Lane::is_music`): its media,
    /// where its clip starts on the timeline, and what is heard of it.
    pub(crate) fn voices(&self, music: &[LaneId]) -> Vec<(MediaId, f64, Heard)> {
        let main = Some(&self.main).filter(|main| !main.hidden && !main.muted && main.volume > 0.0);
        let lanes = self.lanes.iter().filter(|lane| {
            !lane.hidden && !lane.muted && lane.volume > 0.0 && !lane.is_music(music)
        });
        let main = main.into_iter().flat_map(|_| self.placed()).map(|placed| Piece::main(&placed));
        let lanes = lanes.flat_map(|lane| lane.clips.iter().map(move |clip| Piece::lane(clip, lane)));
        main.chain(lanes)
            .filter(|piece| match piece.volume_keys.keys() {
                [] => piece.volume > 0.0,
                keys => keys.iter().any(|key| key.value > 0.0),
            })
            .filter_map(|piece| {
                let asset = self.asset(piece.media).filter(|asset| asset.info.has_audio && !piece.silent)?;
                Some((piece.media, piece.start, Heard::new(&piece, asset.info.duration)?))
            })
            .collect()
    }

    /// Whether a clip has both a moving picture and a sound of its own, so
    /// its speed can be the picture's alone.
    pub fn can_speed_picture_only(&self, id: ClipId) -> bool {
        let sound_lane = self.lane_clip(id).is_some_and(|(lane, _)| lane.kind == LaneKind::Audio);
        let both = |asset: &MediaAsset| asset.info.has_audio && asset.info.video.is_some();
        !sound_lane
            && !self.is_held(id)
            && self.piece(id).and_then(|piece| self.asset(piece.media)).is_some_and(both)
    }

    /// Whether a clip's speed is only the picture's.
    pub fn is_picture_speed_only(&self, id: ClipId) -> bool {
        self.piece(id).is_some_and(|piece| piece.own_sound.is_some())
    }

    /// Lets the sound of a clip play at its normal pace, forwards, while the
    /// picture goes at the clip's speed; or gives it the clip's speed back.
    /// The clip's length stays, so nothing after it moves. Volume keyframes
    /// stay on the sound they were put on.
    pub fn set_picture_speed_only(&mut self, id: ClipId, on: bool) {
        if on == self.is_picture_speed_only(id) || (on && !self.can_speed_picture_only(id)) {
            return;
        }
        let Some(clip) = self.settings(id) else { return };
        let (from, duration, speed, reversed) = (clip.source_start, clip.duration, clip.speed, *clip.reversed);
        let turned = |at: f64| if reversed { duration - at } else { at };
        let before = std::mem::replace(clip.own_sound, on.then(|| OwnSound::new(from, duration * speed)));
        let start = before.map_or(from, |own| own.start);
        let change = |at: f64| if on { turned(at) * speed } else { turned((start + at - from) / speed) };
        let keys = &mut clip.keyframes.volume;
        if reversed { keys.retime_backwards(change) } else { keys.retime(change) }
        if before.is_some_and(|own| own.cut_ahead) {
            *clip.fade_in = 0.0;
        }
        if before.is_some_and(|own| own.cut_over) {
            *clip.fade_out = 0.0;
        }
    }

    /// Whether what is heard goes with what is seen. Splits and trims can
    /// leave the sound elsewhere even once the speed is normal again.
    pub fn is_sound_in_step(&self, id: ClipId) -> bool {
        let Some(piece) = self.piece(id).filter(|piece| piece.own_sound.is_some()) else {
            return true;
        };
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        let whole = |heard: Heard| {
            near(heard.offset, 0.0) && near(heard.source_start, piece.source_start) && near(heard.duration, piece.duration)
        };
        near(piece.speed, 1.0) && !piece.reversed && self.heard(id).is_some_and(whole)
    }

    /// Asked for normal speed, a clip has no more use for a sound of its own
    /// pace: back in step with the picture. Backwards it still has, to be
    /// heard forwards.
    pub fn rejoin_sound(&mut self, id: ClipId) {
        if self.piece(id).is_some_and(|piece| piece.speed == 1.0 && !piece.reversed) {
            self.set_picture_speed_only(id, false);
        }
    }

    /// The longest a clip's sound can fade: half of what is heard.
    pub fn longest_fade(&self, id: ClipId) -> f64 {
        let length = self.heard(id).map(|heard| heard.duration).or(self.piece(id).map(|piece| piece.duration));
        (length.unwrap_or(0.0) / 2.0).min(MAX_FADE)
    }

    /// Sets a clip's sound fades, each at most half of what is heard.
    pub fn set_fades(&mut self, id: ClipId, fade_in: f64, fade_out: f64) {
        let (Some((_, now_in, now_out, _)), longest) = (self.timing(id), self.longest_fade(id)) else {
            return;
        };
        let Some(clip) = self.settings(id) else { return };
        let mut own = clip.own_sound.as_mut();
        let (fade_in, fade_out) = (fade_in.clamp(0.0, longest), fade_out.clamp(0.0, longest));
        // One left alone keeps its full length, for when more is heard.
        if fade_in != now_in {
            *clip.fade_in = fade_in;
            if let Some(own) = &mut own {
                own.cut_ahead = false;
            }
        }
        if fade_out != now_out {
            *clip.fade_out = fade_out;
            if let Some(own) = &mut own {
                own.cut_over = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyframes::Property;
    use crate::mixer::TrackAudio;
    use std::f64::consts::TAU;

    const RATE: usize = 48_000;
    /// Seconds in the file.
    const LENGTH: f64 = 10.0;

    /// The file's sound at a media time: a tone that keeps rising, so a
    /// piece of it tells where in the file it is, and at what pace it plays.
    fn sweep(time: f64) -> f32 {
        if (0.0..LENGTH).contains(&time) { ((300.0 + 100.0 * time) * time * TAU).sin() as f32 * 0.4 } else { 0.0 }
    }

    /// A folder with the sweep in a file, gone when dropped.
    struct Sweep(PathBuf);

    impl Sweep {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("opencut-own-sound-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let samples: Vec<f32> =
                (0..RATE * LENGTH as usize).flat_map(|n| [sweep(n as f64 / RATE as f64); 2]).collect();
            let mut wav = crate::record::WavWriter::create(&dir.join("sweep.wav"), RATE as u32, 2).unwrap();
            wav.write(&samples).unwrap();
            wav.finish().unwrap();
            Self(dir)
        }

        fn media(&self, track: &mut VideoTrack) -> MediaId {
            let video = Some(media::VideoInfo { width: 640, height: 360, frame_rate: 30.0 });
            let info = media::MediaInfo { duration: LENGTH, video, has_audio: true, still: false };
            track.add_media(self.0.join("sweep.wav"), info)
        }

        /// Media 2 to 8 at `speed`, only the picture; a whole clip follows.
        fn track(&self, speed: f64) -> (VideoTrack, ClipId) {
            let mut track = VideoTrack::default();
            let media = self.media(&mut track);
            let clip = track.append(media).unwrap();
            track.append(media);
            track.trim(clip, Edge::Start, 2.0);
            track.trim(clip, Edge::End, -2.0);
            track.set_picture_speed_only(clip, true);
            track.set_speed(clip, speed);
            (track, clip)
        }
    }

    impl Drop for Sweep {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mix_of(plan: Vec<AudioSource>) -> Vec<f32> {
        let mut audio = TrackAudio::new(plan, RATE as u32);
        std::iter::from_fn(|| audio.next_chunk()).flatten().step_by(2).collect()
    }

    fn mix(track: &VideoTrack) -> Vec<f32> {
        mix_of(track.audio_plan(0.0))
    }

    /// Checks that `at` seconds into the mix, media time `media` is heard,
    /// at normal pace and pitch; or nothing, for `None`.
    #[track_caller]
    fn hears(mix: &[f32], at: f64, media: Option<f64>) {
        let first = (at * RATE as f64).round() as usize;
        let part = &mix[first..first + RATE / 50];
        let off = part.iter().enumerate().fold(0f32, |most, (n, sample)| {
            let wanted = media.map_or(0.0, |media| sweep(media + n as f64 / RATE as f64));
            most.max((sample - wanted).abs())
        });
        assert!(off < 0.06, "at {at}: not {media:?}, off by {off}");
    }

    /// Checks that `after`, from `to` on, sounds as `before` did from `from`
    /// on, for `long` seconds.
    #[track_caller]
    fn same(before: &[f32], from: f64, after: &[f32], to: f64, long: f64) {
        let part = |mix: &[f32], at: f64| {
            let first = (at * RATE as f64).round() as usize;
            mix[first..first + (long * RATE as f64) as usize].to_vec()
        };
        let off = part(before, from).iter().zip(part(after, to)).map(|(a, b)| (a - b).abs()).collect::<Vec<_>>();
        let worst = (0..off.len()).max_by(|a, b| off[*a].total_cmp(&off[*b])).unwrap();
        assert!(off[worst] < 0.03, "off by {} at {}", off[worst], worst as f64 / RATE as f64);
    }

    fn seconds(mix: &[f32]) -> f64 {
        mix.len() as f64 / RATE as f64
    }

    #[test]
    fn only_the_picture_gets_faster_or_slower() {
        let sweep = Sweep::new("speeds");
        let (fast, clip) = sweep.track(2.0);
        let out = mix(&fast);
        assert_eq!(fast.clip_span(clip), Some((0.0, 3.0)));
        for at in [0.0, 1.0, 2.9] {
            hears(&out, at, Some(2.0 + at));
        }
        hears(&out, 3.1, Some(0.1));
        // The picture still goes twice as fast.
        assert_eq!(fast.clip_at(1.0).unwrap().source_time(1.0), 4.0);

        let (slow, clip) = sweep.track(0.5);
        let out = mix(&slow);
        assert_eq!(slow.clip_span(clip), Some((0.0, 12.0)));
        for (at, media) in [(0.0, Some(2.0)), (5.9, Some(7.9)), (6.0, None), (11.9, None), (12.0, Some(0.0))] {
            hears(&out, at, media);
        }
        // Joined midway, before and after the sound is over.
        let joined = mix_of(slow.audio_plan(4.0));
        hears(&joined, 0.0, Some(6.0));
        hears(&joined, 2.1, None);
        hears(&joined, 8.1, Some(0.1));
        let joined = mix_of(slow.audio_plan(7.0));
        hears(&joined, 0.0, None);
        hears(&joined, 5.1, Some(0.1));
    }

    #[test]
    fn a_silent_end_still_takes_its_time() {
        let sweep = Sweep::new("last");
        let (mut slow, clip) = sweep.track(0.5);
        let last = slow.placed().last().unwrap().clip.id;
        slow.select(Some(last));
        slow.delete_selected();
        assert!((seconds(&mix(&slow)) - 12.0).abs() < 1e-3);
        assert_eq!(slow.heard(clip).unwrap().duration, 6.0);
    }

    #[test]
    fn turning_it_off_gives_back_what_was_there() {
        let sweep = Sweep::new("off");
        for speed in [0.5, 2.0] {
            let (mut track, clip) = sweep.track(speed);
            let right = track.split_at(1.0).unwrap();
            for id in [clip, right] {
                track.set_picture_speed_only(id, false);
            }
            let mut plain = VideoTrack::default();
            let media = sweep.media(&mut plain);
            let first = plain.append(media).unwrap();
            plain.append(media);
            plain.trim(first, Edge::Start, 2.0);
            plain.trim(first, Edge::End, -2.0);
            plain.set_speed(first, speed);
            plain.split_at(1.0);
            assert!(track.content_eq(&plain));
        }
    }

    /// Volume keyframes and fades too, whatever was cut meanwhile.
    #[test]
    fn turning_it_off_gives_back_volume_and_fades() {
        let sweep = Sweep::new("off-volume");
        // What each part plays, and its volume at a hundred moments.
        let heard = |track: &VideoTrack| -> Vec<f64> {
            let parts = track.audio_plan(0.0).into_iter().flat_map(|part| {
                let volume = move |step: usize| {
                    part.volume_keys.value_at(part.duration * step as f64 / 100.0).unwrap_or(part.volume)
                };
                let volumes: Vec<_> = (0..100).map(|step| f64::from(volume(step))).collect();
                [part.start, part.source_start, part.duration, part.fade_in, part.fade_out].into_iter().chain(volumes)
            });
            parts.collect()
        };
        let cuts = [None, Some(0.3), Some(0.7)];
        let ways = [(0.5, false), (0.5, true), (2.0, false), (2.0, true)];
        let cases = ways.iter().flat_map(|way| cuts.map(|cut| (*way, cut)));
        for (((speed, reversed), cut), lane) in cases.flat_map(|case| [(case, false), (case, true)]) {
            // The same edits, with the switch on for a while or never.
            let edited = |own: bool| {
                let mut track = VideoTrack::default();
                let media = sweep.media(&mut track);
                let clip = track.append(media).unwrap();
                if lane {
                    assert!(track.main_to_lane(clip, LaneTarget::New(0), 0.0));
                }
                track.set_reversed(clip, reversed);
                track.set_fades(clip, 0.4, 0.8);
                for (at, volume) in [(4.0, 1.0), (6.0, 0.0), (8.0, 0.5)] {
                    track.add_keyframe(clip, Property::Volume, at);
                    track.set_volume_at(clip, volume, at);
                }
                track.set_keyframe_easing(clip, Property::Volume, 4.0, crate::keyframes::Easing::EaseIn);
                if own {
                    track.set_picture_speed_only(clip, true);
                }
                track.set_speed(clip, speed);
                let right = cut.map(|part| {
                    let at = LENGTH / speed * part;
                    if lane { track.split_lane_clip(clip, at) } else { track.split_at(at) }.unwrap()
                });
                for id in [Some(clip), right].into_iter().flatten() {
                    track.set_picture_speed_only(id, false);
                }
                track
            };
            let (plain, back) = (heard(&edited(false)), heard(&edited(true)));
            let near = plain.iter().zip(&back).all(|(a, b)| (a - b).abs() < 1e-4);
            assert!(plain.len() == back.len() && near, "{speed} {reversed} {cut:?} {lane}");
        }
    }

    /// Turned on late, the part that was turned down stays the same part.
    #[test]
    fn volume_keyframes_follow_the_sound_both_ways() {
        let sweep = Sweep::new("volume-ways");
        for reversed in [false, true] {
            let (mut track, clip) = sweep.track(2.0);
            track.set_picture_speed_only(clip, false);
            track.set_reversed(clip, reversed);
            for (at, volume) in [(1.0, 1.0), (1.5, 0.0), (2.5, 0.5)] {
                track.add_keyframe(clip, Property::Volume, at);
                track.set_volume_at(clip, volume, at);
            }
            track.set_keyframe_easing(clip, Property::Volume, 1.0, crate::keyframes::Easing::EaseIn);
            let before = track.keyframes(clip).unwrap().volume.clone();
            track.set_picture_speed_only(clip, true);
            let times: Vec<_> = track.keyframes(clip).unwrap().volume.keys().iter().map(|key| key.time).collect();
            assert_eq!(times, if reversed { [1.0, 3.0, 4.0] } else { [2.0, 3.0, 5.0] });
            track.set_picture_speed_only(clip, false);
            assert_eq!(track.keyframes(clip).unwrap().volume, before);
        }
    }

    #[test]
    fn other_media_is_heard_even_if_shorter() {
        let sweep = Sweep::new("shorter");
        let mut track = VideoTrack::default();
        let media = sweep.media(&mut track);
        let clip = track.append(media).unwrap();
        track.set_picture_speed_only(clip, true);
        track.set_speed(clip, 2.0);
        let right = track.split_at(2.5).unwrap();
        let info = media::MediaInfo { duration: 4.0, ..track.media()[0].info.clone() };
        let short = track.add_media("short".into(), info);
        let kept = track.heard(right).unwrap();
        assert!(track.replace_media(right, media) && track.heard(right) == Some(kept));
        assert!(track.replace_media(right, short));
        let heard = track.heard(right).unwrap();
        assert_eq!((heard.offset, heard.source_start, heard.duration), (0.0, 0.0, 2.0));
    }

    #[test]
    fn normal_speed_puts_the_sound_back_in_step() {
        let sweep = Sweep::new("step");
        let (mut track, clip) = sweep.track(2.0);
        assert!(!track.is_sound_in_step(clip));
        let right = track.split_at(1.0).unwrap();
        for id in [clip, right] {
            track.rejoin_sound(id);
            assert!(track.is_picture_speed_only(id), "not at another speed");
            track.set_speed(id, 1.0);
            assert!(!track.is_sound_in_step(id));
            track.rejoin_sound(id);
            assert!(track.is_sound_in_step(id) && !track.is_picture_speed_only(id));
        }
        let out = mix(&track);
        for at in [0.5, 1.5, 3.0, 5.5] {
            hears(&out, at, Some(2.0 + at));
        }
        // Backwards, only the switch has it heard forwards.
        track.set_picture_speed_only(clip, true);
        assert!(track.is_sound_in_step(clip));
        track.set_reversed(clip, true);
        track.rejoin_sound(clip);
        assert!(track.is_picture_speed_only(clip) && !track.is_sound_in_step(clip));
    }

    /// A long fade is half of the sound, not of the clip: cutting off only
    /// silence changes nothing.
    #[test]
    fn cutting_silence_leaves_long_fades() {
        let sweep = Sweep::new("long-fades");
        let (mut track, clip) = sweep.track(0.5);
        track.set_picture_speed_only(clip, false);
        track.set_fades(clip, 0.0, 5.0);
        track.set_picture_speed_only(clip, true);
        assert_eq!((track.timing(clip).unwrap().2, track.longest_fade(clip)), (3.0, 3.0));
        let before = mix(&track);
        let mut split = track.clone();
        split.split_at(6.5).unwrap();
        same(&before, 0.0, &mix(&split), 0.0, seconds(&before) - 0.001);
        let mut trimmed = track.clone();
        trimmed.trim(clip, Edge::End, -5.0);
        same(&before, 0.0, &mix(&trimmed), 0.0, 6.99);
        // The other one changed, it comes back whole.
        track.set_fades(clip, 1.0, 3.0);
        track.set_picture_speed_only(clip, false);
        assert_eq!(track.timing(clip).unwrap().2, 5.0);
    }

    #[test]
    fn a_split_is_not_heard() {
        let sweep = Sweep::new("split");
        for speed in [0.5, 2.0, 3.0] {
            for lane in [false, true] {
                let (mut track, clip) = sweep.track(speed);
                track.set_fades(clip, 0.2, 0.2);
                if lane {
                    assert!(track.main_to_lane(clip, LaneTarget::New(0), 11.0));
                }
                let (start, end) = track.clip_span(clip).unwrap();
                let before = mix(&track);
                // In the sound, in the silence after it, and again in halves.
                for part in [0.45, 0.7, 0.2] {
                    let at = start + (end - start) * part;
                    if lane {
                        let ids: Vec<_> = track.lanes()[0].clips.iter().map(|clip| (clip.id, clip.start, clip.end())).collect();
                        let under = ids.iter().find(|(_, from, to)| *from < at && at < *to).unwrap().0;
                        track.split_lane_clip(under, at).unwrap();
                    } else {
                        track.split_at(at).unwrap();
                    }
                    let after = mix(&track);
                    assert_eq!(after.len(), before.len());
                    same(&before, 0.0, &after, 0.0, seconds(&before) - 0.001);
                }
            }
        }
    }

    #[test]
    fn trimming_leaves_what_stays_where_it_was() {
        let sweep = Sweep::new("trim");
        for speed in [0.5, 2.0] {
            for reversed in [false, true] {
                let (mut track, clip) = sweep.track(speed);
                track.set_reversed(clip, reversed);
                let before = mix(&track);
                let long = track.clip_span(clip).unwrap().1;
                // On the main track the clip still starts at 0.
                track.trim(clip, Edge::Start, 1.0);
                same(&before, 1.0, &mix(&track), 0.0, long - 1.0);
                track.trim(clip, Edge::End, -0.5);
                same(&before, 1.0, &mix(&track), 0.0, long - 1.5);
                // Dragged back, all of it returns.
                track.trim(clip, Edge::End, 0.5);
                track.trim(clip, Edge::Start, -1.0);
                same(&before, 0.0, &mix(&track), 0.0, seconds(&before) - 0.001);
                // Further out than it was, and back in steps.
                track.trim(clip, Edge::Start, -0.5);
                same(&before, 0.0, &mix(&track), 0.5, long - 0.001);
                track.trim(clip, Edge::Start, 0.5);
                track.trim(clip, Edge::End, 0.4);
                same(&before, 0.0, &mix(&track), 0.0, if speed < 1.0 { 6.0 } else { long } - 0.001);
                track.trim(clip, Edge::End, -0.4);
                same(&before, 0.0, &mix(&track), 0.0, seconds(&before) - 0.001);
                // To the playhead.
                assert!(track.trim_to(clip, Edge::Start, 0.7) && track.trim_to(clip, Edge::End, 1.0));
                same(&before, 0.7, &mix(&track), 0.0, 0.999);
            }
        }
    }

    #[test]
    fn overlays_trim_in_place() {
        let sweep = Sweep::new("overlay");
        for speed in [0.5, 2.0] {
            let (mut track, clip) = sweep.track(speed);
            assert!(track.main_to_lane(clip, LaneTarget::New(0), 11.0));
            let before = mix(&track);
            hears(&before, 12.0, Some(3.0));
            track.trim_lane_clip(clip, Edge::Start, 0.8);
            track.trim_lane_clip(clip, Edge::End, -0.8);
            let after = mix(&track);
            let long = track.lane_clip(clip).unwrap().1.duration;
            hears(&after, 11.4, None);
            same(&before, 11.8, &after, 11.8, long - 0.001);
            track.trim_lane_clip(clip, Edge::Start, -0.8);
            track.trim_lane_clip(clip, Edge::End, 0.8);
            same(&before, 0.0, &mix(&track), 0.0, seconds(&before) - 0.001);
            // Moved to the main track, it takes its sound along.
            assert!(track.lane_to_main(clip, 0.0));
            let start = track.clip_span(clip).unwrap().0;
            hears(&mix(&track), start + 1.0, Some(3.0));
        }
    }

    /// Dragged out to before the file starts, the picture has more to show
    /// than the sound to play.
    #[test]
    fn an_edge_past_the_file_is_silent() {
        let sweep = Sweep::new("past");
        let (mut track, clip) = sweep.track(0.5);
        track.set_fades(clip, 0.5, 0.0);
        track.trim(clip, Edge::Start, -4.0);
        let heard = track.heard(clip).unwrap();
        assert_eq!((heard.offset, heard.source_start, heard.duration), (2.0, 0.0, 8.0));
        let out = mix(&track);
        hears(&out, 1.9, None);
        hears(&out, 2.0, None); // It fades in where the sound starts.
        hears(&out, 3.0, Some(1.0));
        hears(&out, 5.0, Some(3.0));
        // Cut off, that silence takes no fade with it.
        track.split_at(1.0).unwrap();
        same(&out, 0.0, &mix(&track), 0.0, 15.9);
    }

    #[test]
    fn slowing_half_of_a_clip_repeats_nothing() {
        let sweep = Sweep::new("repeat");
        let (mut track, left) = sweep.track(2.0);
        let right = track.split_at(1.0).unwrap();
        track.set_speed(left, 0.5);
        let out = mix(&track);
        let cut = track.clip_span(right).unwrap().0;
        assert_eq!(cut, 4.0);
        hears(&out, 0.9, Some(2.9));
        hears(&out, 1.1, None);
        hears(&out, 3.9, None);
        hears(&out, cut, Some(3.0));
        // The rest of it changes speed without its sound moving.
        track.set_speed(right, 1.0);
        hears(&mix(&track), cut + 1.0, Some(4.0));
    }

    #[test]
    fn a_reversed_picture_is_heard_forwards() {
        let sweep = Sweep::new("reversed");
        let (mut track, clip) = sweep.track(2.0);
        let before = mix(&track);
        track.set_reversed(clip, true);
        same(&before, 0.0, &mix(&track), 0.0, seconds(&before) - 0.001);
        assert!(track.clip_at(0.0).unwrap().source_time(0.0) > 7.9);
        track.split_at(1.2).unwrap();
        same(&before, 0.0, &mix(&track), 0.0, seconds(&before) - 0.001);
        // Turned on for a clip already reversed, it is the same.
        let (mut late, clip) = sweep.track(2.0);
        late.set_picture_speed_only(clip, false);
        late.set_reversed(clip, true);
        late.set_picture_speed_only(clip, true);
        same(&before, 0.0, &mix(&late), 0.0, seconds(&before) - 0.001);
    }

    #[test]
    fn detached_it_sounds_the_same_and_has_the_rest_to_give() {
        let sweep = Sweep::new("detach");
        for (speed, reversed) in [(0.5, false), (2.0, false), (2.0, true)] {
            let (mut track, clip) = sweep.track(speed);
            track.set_reversed(clip, reversed);
            track.set_fades(clip, 0.3, 0.3);
            track.add_keyframe(clip, Property::Volume, 0.5);
            track.set_volume_at(clip, 0.3, 1.5);
            track.trim(clip, Edge::Start, 0.2);
            let before = mix(&track);
            let sound = track.detach_audio(clip).unwrap();
            same(&before, 0.0, &mix(&track), 0.0, seconds(&before) - 0.001);
            let (_, placed) = track.lane_clip(sound).unwrap();
            assert_eq!((placed.speed, placed.reversed, placed.own_sound), (1.0, false, None));
            assert!((placed.source_start - 2.2).abs() < 1e-9);
            assert!(!track.can_speed_picture_only(sound) && !track.can_detach_audio(clip));
            track.trim_lane_clip(sound, Edge::End, 99.0);
            let (_, placed) = track.lane_clip(sound).unwrap();
            assert!((placed.source_start + placed.duration - LENGTH).abs() < 1e-9);
        }
        // Cut down to its silence, there is nothing to take.
        let (mut track, clip) = sweep.track(0.5);
        track.trim(clip, Edge::Start, 7.0);
        assert!(track.heard(clip).is_none() && track.detach_audio(clip).is_none());
    }

    #[test]
    fn a_transition_changes_no_sound() {
        let sweep = Sweep::new("transition");
        let (mut track, clip) = sweep.track(2.0);
        let before = mix(&track);
        track.set_transition(clip, Some(Transition { kind: TransitionKind::Dissolve, duration: 1.0 }));
        track.split_at(1.0).unwrap();
        assert!(matches!(track.frame_plan(3.1), FramePlan::Blend { .. }));
        same(&before, 0.0, &mix(&track), 0.0, seconds(&before) - 0.001);
    }

    #[test]
    fn copies_and_other_places_sound_the_same() {
        let sweep = Sweep::new("copies");
        let (mut track, clip) = sweep.track(2.0);
        track.trim(clip, Edge::Start, 1.0);
        let one = mix(&track);
        track.select(Some(clip));
        let copy = track.duplicate_selected().unwrap();
        let out = mix(&track);
        same(&one, 0.0, &out, 0.0, 1.999);
        same(&one, 0.0, &out, 2.0, 1.999);
        // Frozen in the middle: the rest goes on where it was.
        let frozen = track.freeze_at(3.0, 1.0).unwrap();
        assert!(!track.is_picture_speed_only(frozen) && !track.can_speed_picture_only(frozen));
        let out = mix(&track);
        same(&one, 0.0, &out, 2.0, 0.999);
        hears(&out, 3.5, None);
        same(&one, 1.0, &out, 4.0, 0.999);
        assert!(track.main_to_lane(copy, LaneTarget::New(0), 20.0));
        same(&one, 0.0, &mix(&track), 20.0, 0.999);
    }

    #[test]
    fn fades_keyframes_and_voices_shape_what_is_heard() {
        let sweep = Sweep::new("shape");
        let (mut track, clip) = sweep.track(0.5);
        let plain = mix(&track);
        track.set_fades(clip, 0.0, 1.0);
        let faded = mix(&track);
        same(&plain, 0.0, &faded, 0.0, 4.99);
        let loud = |mix: &[f32], from: f64, to: f64| {
            let part = &mix[(from * RATE as f64) as usize..(to * RATE as f64) as usize];
            part.iter().fold(0f32, |most, sample| most.max(sample.abs()))
        };
        assert!(loud(&faded, 5.45, 5.55) < 0.15 && loud(&faded, 5.95, 6.0) < 0.01, "it ends with the sound");
        track.set_fades(clip, 0.0, 0.0);
        track.add_keyframe(clip, Property::Volume, 1.0);
        track.set_volume_at(clip, 0.0, 3.0);
        let keyed = mix(&track);
        assert!((loud(&keyed, 1.98, 2.02) - 0.2).abs() < 0.01 && loud(&keyed, 3.0, 6.0) < 0.001);
        // The sound stays put as the speed changes, and so does its volume.
        track.add_keyframe(clip, Property::Zoom, 2.0);
        track.set_speed(clip, 1.0);
        same(&keyed, 0.0, &mix(&track), 0.0, 5.99);
        assert_eq!(track.keyframes(clip).unwrap().zoom.keys()[0].time, 1.0);
        // Up an octave from the voice effect alone, not from the speed.
        let (mut track, clip) = sweep.track(2.0);
        let voice = crate::sound::VoiceEffect::Chipmunk;
        track.set_sound(clip, Sound { voice, ..Sound::default() });
        let out = mix(&track);
        let part = &out[RATE..RATE + RATE / 5];
        let pitch = part.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f64 * 5.0;
        // Media 3 to 3.2: 300 + 200 t.
        assert!((pitch / (920.0 * voice.pitch()) - 1.0).abs() < 0.05, "{pitch}");
    }

    #[test]
    fn captions_hear_and_time_it_as_it_plays() {
        let sweep = Sweep::new("captions");
        let (mut track, clip) = sweep.track(0.5);
        track.set_reversed(clip, true);
        track.set_volume(clip, 0.0);
        for source in [CaptionSource::Clip(clip), CaptionSource::Main] {
            let plan = track.transcription_plan(source).unwrap();
            assert_eq!(plan.start, 0.0);
            assert!(plan.sources.iter().all(|source| !source.reversed), "read as forward speech");
            let out = mix_of(plan.sources);
            hears(&out, 1.0, Some(3.0));
            hears(&out, 7.0, None);
        }
        // From an overlay, times count from where the clip starts.
        assert!(track.main_to_lane(clip, LaneTarget::New(0), 5.0));
        track.trim_lane_clip(clip, Edge::Start, 1.0);
        let plan = track.transcription_plan(CaptionSource::Clip(clip)).unwrap();
        assert_eq!((plan.start, plan.end), (6.0, 17.0));
        hears(&mix_of(plan.sources), 0.5, Some(3.5));
    }

    /// Beats, waveforms and measurements ask `heard`.
    #[test]
    fn media_times_and_clip_times_agree_with_the_mix() {
        let sweep = Sweep::new("times");
        let (mut track, clip) = sweep.track(2.0);
        track.trim(clip, Edge::Start, 0.5);
        let heard = track.heard(clip).unwrap();
        assert_eq!((heard.source_start, heard.media_length()), (2.5, 2.5));
        let out = mix(&track);
        hears(&out, heard.clip_time(4.0).unwrap(), Some(4.0));
        assert_eq!((heard.media_time(1.0), heard.clip_time(5.5), heard.media_time(3.0)), (Some(3.5), None, None));
        // The same questions for a clip that plays whole, backwards.
        track.set_picture_speed_only(clip, false);
        track.set_reversed(clip, true);
        let heard = track.heard(clip).unwrap();
        assert_eq!((heard.clip_time(7.0), heard.media_time(0.5)), (Some(0.5), Some(7.0)));
        assert_eq!((heard.source_start, heard.media_length()), (3.0, 5.0));
    }

    #[test]
    fn only_clips_with_picture_and_sound_have_the_switch() {
        let sweep = Sweep::new("switch");
        let (mut track, clip) = sweep.track(2.0);
        let media = track.media()[0].id;
        let photo = media::MediaInfo { still: true, has_audio: false, ..track.media()[0].info.clone() };
        let silent = media::MediaInfo { has_audio: false, ..track.media()[0].info.clone() };
        let song = media::MediaInfo { video: None, ..track.media()[0].info.clone() };
        let others = [photo, silent.clone(), song].map(|info| track.add_media("other".into(), info));
        let mut ids = others.map(|other| track.append(other).unwrap()).to_vec();
        ids.push(track.add_to_lane(LaneKind::Audio, media, 0.0).unwrap());
        for id in ids {
            track.set_picture_speed_only(id, true);
            assert!(!track.can_speed_picture_only(id) && !track.is_picture_speed_only(id));
        }
        // Asked for again (one of several selected), it stays in place.
        track.split_at(1.0).unwrap();
        let right = track.selected().unwrap();
        let before = track.clone();
        track.set_picture_speed_only(right, true);
        assert!(track.content_eq(&before));
        // Other media under the clip: the same stretch, or no sound.
        let again = sweep.media(&mut track);
        assert!(track.replace_media(right, again));
        track.toggle_lane_mute(track.lanes()[0].id);
        hears(&mix(&track), 1.5, Some(3.5));
        assert!(track.replace_media(clip, others[1]) && !track.is_picture_speed_only(clip));
    }

    #[test]
    fn it_is_saved_only_when_on() {
        use crate::{captions::CaptionTrack, history::EditState, project_file};
        let sweep = Sweep::new("save");
        let (mut track, clip) = sweep.track(2.0);
        track.split_at(1.0).unwrap();
        track.add_to_lane(LaneKind::Video, track.media()[0].id, 14.0).unwrap();
        let path = sweep.0.join("edit.opencut");
        let reopened = |video: &VideoTrack| {
            let state = EditState { captions: CaptionTrack::default(), texts: CaptionTrack::default(), video: video.clone() };
            project_file::save(&path, &state, None).unwrap();
            (project_file::load(&path).unwrap().state.video, std::fs::read_to_string(&path).unwrap())
        };
        let (back, json) = reopened(&track);
        assert!(back.content_eq(&track) && json.matches("own_sound").count() == 2);
        let before = mix(&track);
        same(&before, 0.0, &mix(&back), 0.0, seconds(&before) - 0.001);
        let right = track.placed().nth(1).unwrap().clip.id;
        for id in [clip, right] {
            track.set_picture_speed_only(id, false);
        }
        let (back, json) = reopened(&track);
        assert!(back.content_eq(&track) && !json.contains("own_sound"));
    }
}
