//! Taking stretches of time out of the whole timeline at once: every track
//! is cut and closes up by the same amount, so what was together stays
//! together. Only music plays on.

use super::motion::{Settings, settings};
use super::*;
use crate::history::EditState;

/// Stretches of the timeline to take out: in order, apart from each other.
pub(crate) struct Cuts {
    ranges: Vec<(f64, f64)>,
    /// Seconds taken out before each of them.
    gone: Vec<f64>,
}

impl Cuts {
    fn new(mut ranges: Vec<(f64, f64)>) -> Self {
        ranges.retain(|(from, to)| from < to);
        ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut apart: Vec<(f64, f64)> = Vec::new();
        for (from, to) in ranges {
            match apart.last_mut() {
                Some(last) if from <= last.1 + 1e-9 => last.1 = last.1.max(to),
                _ => apart.push((from, to)),
            }
        }
        let gone = apart.iter().scan(0.0, |sum, (from, to)| {
            let before = *sum;
            *sum += to - from;
            Some(before)
        });
        Self { gone: gone.collect(), ranges: apart }
    }

    /// Seconds taken out before timeline `time`.
    pub fn before(&self, time: f64) -> f64 {
        let next = self.ranges.partition_point(|(from, _)| *from < time);
        next.checked_sub(1).map_or(0.0, |last| {
            let (from, to) = self.ranges[last];
            self.gone[last] + to.min(time) - from
        })
    }

    /// Where what was at `time` is afterwards.
    pub fn moved(&self, time: f64) -> f64 {
        time - self.before(time)
    }

    /// Whether `time` is taken out.
    pub fn has(&self, time: f64) -> bool {
        let next = self.ranges.partition_point(|(from, _)| *from <= time);
        next.checked_sub(1).is_some_and(|last| time < self.ranges[last].1)
    }

    /// What stays of `start..end`.
    fn kept(&self, start: f64, end: f64) -> Vec<(f64, f64)> {
        let first = self.ranges.partition_point(|(_, to)| *to <= start);
        let (mut kept, mut at) = (Vec::new(), start);
        for &(from, to) in self.ranges[first..].iter().take_while(|(from, _)| *from < end) {
            if from > at {
                kept.push((at, from));
            }
            at = to;
        }
        if at < end {
            kept.push((at, end));
        }
        kept
    }

    /// What stays of a clip, in seconds from its start, without leftovers
    /// too short to be clips. `None` if it isn't cut.
    fn parts(&self, start: f64, duration: f64) -> Option<Vec<Part>> {
        let end = start + duration;
        if self.before(start) == self.before(end) {
            return None;
        }
        let mut kept = self.kept(start, end);
        kept.retain(|(from, to)| to - from >= MIN_CLIP);
        let last = kept.len().saturating_sub(1);
        let part = |(index, (from, to)): (usize, (f64, f64))| Part {
            from: from - start,
            to: if to == end { duration } else { to - start },
            first: index == 0,
            last: index == last,
        };
        Some(kept.into_iter().enumerate().map(part).collect())
    }
}

/// A piece of a clip that stays, in seconds from the clip's start.
struct Part {
    from: f64,
    to: f64,
    /// Whether it is the clip's first and last: those keep what the clip
    /// does as it comes in and goes out, as if trimmed.
    first: bool,
    last: bool,
}

impl Part {
    fn length(&self) -> f64 {
        self.to - self.from
    }

    /// Makes a clip's settings those of this part. Returns where the part
    /// starts in the media, unless it is a freeze frame.
    fn shape(&self, clip: Settings) -> f64 {
        let (mut ahead, mut over) = (self.first, self.last);
        if !self.last {
            let sound = own_sound::cut(*clip.own_sound, clip.duration, clip.speed, self.to);
            (*clip.own_sound, over) = (sound.left, sound.over);
            clip.animations.exit = None;
        } else if let Some(sound) = clip.own_sound.as_mut().filter(|_| self.to < clip.duration) {
            sound.hold_end(clip.duration, clip.speed);
        }
        if !self.first {
            let sound = own_sound::cut(*clip.own_sound, self.to, clip.speed, self.from);
            (*clip.own_sound, ahead) = (sound.right, sound.ahead);
            clip.animations.enter = None;
        } else if let Some(sound) = clip.own_sound {
            sound.grow_start(-self.from, clip.speed);
        }
        *clip.fade_in = if ahead { clip.fade_in.min(self.length() / 2.0) } else { 0.0 };
        *clip.fade_out = if over { clip.fade_out.min(self.length() / 2.0) } else { 0.0 };
        clip.keyframes.retime(|time| time - self.from);
        settle_cut(clip.keyframes, self.length(), clip.look, clip.volume, clip.own_sound.is_some());
        let skipped = if *clip.reversed { clip.duration - self.to } else { self.from };
        clip.source_start + skipped * clip.speed
    }
}

/// Whether the picture of a clip moves, by its keyframes, in what is cut.
/// Then it has to be cut as well to stay with what it moves along with.
fn moves_in(keyframes: &Keyframes, cuts: &Cuts, start: f64, duration: f64) -> bool {
    let gone = |time: f64| cuts.before(start + time.clamp(0.0, duration));
    keyframes.any_move(|from, to| gone(to) > gone(from))
}

/// A held picture has nothing to skip. Unless it moves in the cuts, it only
/// gets shorter, in one piece, and its keyframes close up with the rest.
/// Returns its new length.
fn shorten(keyframes: &mut Keyframes, cuts: &Cuts, start: f64, duration: f64) -> f64 {
    let gone = |time: f64| cuts.before(start + time.clamp(0.0, duration)) - cuts.before(start);
    keyframes.retime(|time| time - gone(time));
    duration - gone(duration)
}

impl Lane {
    /// Music goes on under the cuts: sound that is ducked, or on one of the
    /// tracks said to be `music`. Pictures always go with the rest.
    pub(crate) fn is_music(&self, music: &[LaneId]) -> bool {
        self.kind == LaneKind::Audio && (self.duck || music.contains(&self.id))
    }

    fn end(&self) -> f64 {
        self.clips.last().map_or(0.0, LaneClip::end)
    }
}

impl EditState {
    /// Takes stretches of the timeline out of every track, and closes it
    /// up. Music plays on: tracks that are ducked and those in `music` only
    /// end with the rest. Returns how many seconds went, which can be a bit
    /// more than asked: leftovers too short to be clips go too. Nothing
    /// changes if a locked track would be left behind; that one is the
    /// error.
    pub fn remove_ranges(&mut self, ranges: &[(f64, f64)], music: &[LaneId]) -> Result<f64, TrackId> {
        let end = self.video.end_without(music).max(self.captions.duration()).max(self.texts.duration());
        let cuts = self.video.cuts(ranges, end);
        if let Some(locked) = self.video.held_back(&cuts, music) {
            return Err(locked);
        }
        self.video.remove_ranges(&cuts, music);
        self.captions.remove_ranges(&cuts, true);
        self.texts.remove_ranges(&cuts, false);
        Ok(cuts.before(end))
    }
}

impl VideoTrack {
    /// Where everything but the music ends.
    fn end_without(&self, music: &[LaneId]) -> f64 {
        let lanes = self.lanes.iter().filter(|lane| !lane.is_music(music));
        lanes.map(Lane::end).fold(self.main_duration(), f64::max)
    }

    /// The cuts for `ranges`, with what they would leave of main-track clips
    /// that is too short. It has to go from every track, or they would no
    /// longer be together.
    fn cuts(&self, ranges: &[(f64, f64)], end: f64) -> Cuts {
        // Before they are limited: that would make a number out of a NaN.
        let ranges = ranges.iter().filter(|(from, to)| from < to);
        let asked = Cuts::new(ranges.map(|(from, to)| (from.max(0.0), to.min(end))).collect());
        let mut ranges = asked.ranges.clone();
        for placed in self.placed() {
            let kept = asked.kept(placed.start, placed.end());
            if kept != [(placed.start, placed.end())] {
                ranges.extend(kept.iter().filter(|(from, to)| to - from < MIN_CLIP));
            }
        }
        Cuts::new(ranges)
    }

    /// Where a music track has to end: with the rest, or as long after it
    /// as before.
    fn music_end(&self, lane: &Lane, cuts: &Cuts, music: &[LaneId]) -> f64 {
        cuts.moved(lane.end().max(self.end_without(music)))
    }

    /// What goes from a music track. What plays without a break plays on, and
    /// each stretch of it begins at the moment it did: an ending song stays at
    /// the end. For that the silence before it gets shorter, and then the
    /// stretch that comes before.
    fn music_cuts(&self, lane: &Lane, cuts: &Cuts, music: &[LaneId]) -> Cuts {
        let (mut gone, mut before, mut until) = (Vec::new(), 0.0, f64::NEG_INFINITY);
        for clip in &lane.clips {
            if clip.start > until + 1e-3 {
                let now = cuts.before(clip.start);
                gone.push((clip.start - (now - before), clip.start));
                before = now;
            }
            until = clip.end();
        }
        gone.push((self.music_end(lane, cuts, music) + before, lane.end()));
        Cuts::new(gone)
    }

    /// The first locked track the cuts would have to change.
    fn held_back(&self, cuts: &Cuts, music: &[LaneId]) -> Option<TrackId> {
        if self.main.locked && cuts.before(self.main_duration()) > 0.0 {
            return Some(TrackId::Main);
        }
        let changes = |lane: &&Lane| {
            if lane.is_music(music) {
                self.music_cuts(lane, cuts, music).before(lane.end()) > 1e-9
            } else {
                cuts.before(lane.end()) > 0.0
            }
        };
        self.lanes.iter().filter(|lane| lane.locked).find(changes).map(|lane| TrackId::Lane(lane.id))
    }

    fn remove_ranges(&mut self, cuts: &Cuts, music: &[LaneId]) {
        let lanes = self.lanes.iter();
        let own: Vec<_> = lanes.map(|lane| lane.is_music(music).then(|| self.music_cuts(lane, cuts, music))).collect();
        self.cut_main(cuts);
        for (index, own) in own.iter().enumerate() {
            self.cut_lane(index, own.as_ref().unwrap_or(cuts));
        }
        self.drop_empty_lanes();
        let mut selection = std::mem::take(&mut self.selection);
        selection.retain(|id| self.track_of(*id).is_some());
        self.selection = selection;
    }

    fn cut_main(&mut self, cuts: &Cuts) {
        let mut start = 0.0;
        for clip in std::mem::take(&mut self.clips) {
            let from = start;
            start += clip.duration;
            let Some(parts) = cuts.parts(from, clip.duration) else {
                self.clips.push(clip);
                continue;
            };
            // It goes with the end of the clip.
            let transition = self.transitions.remove(&clip.id);
            let mut last = None;
            let held = clip.frozen || self.is_still(clip.media);
            if held && !moves_in(&clip.keyframes, cuts, from, clip.duration) {
                let mut clip = clip;
                clip.duration = shorten(&mut clip.keyframes, cuts, from, clip.duration);
                if !parts.is_empty() {
                    last = Some(clip.id);
                    self.clips.push(clip);
                }
            } else {
                for part in parts {
                    let mut piece = clip.clone();
                    let source_start = part.shape(settings!(&mut piece));
                    piece.source_start = if clip.frozen { clip.source_start } else { source_start };
                    piece.duration = part.length();
                    piece.phase += part.from;
                    if !part.first {
                        piece.id = self.next_id();
                    }
                    last = Some(piece.id);
                    self.clips.push(piece);
                }
            }
            if let (Some(last), Some(transition)) = (last, transition) {
                self.transitions.insert(last, transition);
            }
        }
    }

    fn cut_lane(&mut self, lane: usize, cuts: &Cuts) {
        let mut clips = Vec::new();
        for mut clip in std::mem::take(&mut self.lanes[lane].clips) {
            let Some(parts) = cuts.parts(clip.start, clip.duration) else {
                clip.start = cuts.moved(clip.start);
                clips.push(clip);
                continue;
            };
            let held = clip.frozen || self.is_still(clip.media);
            if held && !moves_in(&clip.keyframes, cuts, clip.start, clip.duration) {
                clip.duration = shorten(&mut clip.keyframes, cuts, clip.start, clip.duration);
                clip.start = cuts.moved(clip.start);
                if clip.duration >= MIN_CLIP {
                    clips.push(clip);
                }
                continue;
            }
            for part in parts {
                let mut piece = clip.clone();
                piece.start = cuts.moved(clip.start + part.from);
                let source_start = part.shape(settings!(&mut piece));
                piece.source_start = if clip.frozen { clip.source_start } else { source_start };
                piece.duration = part.length();
                piece.phase += part.from;
                if !part.first {
                    piece.id = self.next_id();
                }
                clips.push(piece);
            }
        }
        self.lanes[lane].clips = clips;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tracks::tests::{info, track};
    use super::*;
    use crate::animation::{Animation, AnimationKind, LoopKind};
    use crate::captions::{CaptionStyle, CaptionTrack, CueText, Highlight, SelectMode, StyleChange, WordTiming};
    use crate::keyframes::Property;

    fn state(video: &VideoTrack) -> EditState {
        EditState { captions: CaptionTrack::default(), texts: CaptionTrack::default(), video: video.clone() }
    }

    fn cut(video: &VideoTrack, ranges: &[(f64, f64)]) -> VideoTrack {
        let mut state = state(video);
        let gone = state.remove_ranges(ranges, &[]).unwrap();
        assert!((video.duration() - state.video.duration() - gone).abs() < 1e-9);
        state.video
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// The timeline time before `ranges` were cut of a `time` after it.
    fn origin(time: f64, ranges: &[(f64, f64)]) -> f64 {
        ranges.iter().fold(time, |time, (from, to)| if time >= from - 1e-9 { time + to - from } else { time })
    }

    /// Checks every picture, on every track, and what is heard are what they
    /// were at the same moment before.
    #[track_caller]
    fn same(before: &VideoTrack, after: &VideoTrack, ranges: &[(f64, f64)]) {
        let sounds = |track: &VideoTrack, time: f64| {
            let voices = track.voices(&[]).into_iter();
            let mut heard: Vec<f64> = voices.filter_map(|(_, start, heard)| heard.media_time(time - start)).collect();
            heard.sort_by(f64::total_cmp);
            heard
        };
        let alike = |a: &FrameSource, b: &FrameSource| {
            near(a.time, b.time)
                && a.path == b.path
                && near(a.clip_time, b.clip_time)
                && near(a.look.zoom.into(), b.look.zoom.into())
                && (a.look.rotation - b.look.rotation).abs() < 1e-3
                && near(a.look.opacity.into(), b.look.opacity.into())
        };
        for step in 0..(after.duration() * 20.0) as usize {
            let time = step as f64 / 20.0 + 0.013;
            let was = origin(time, ranges);
            match (before.frame_plan(was), after.frame_plan(time)) {
                (FramePlan::Single(a), FramePlan::Single(b)) => assert!(alike(&a, &b), "{time}: {a:?} {b:?}"),
                (a, b) => assert_eq!(a, b, "{time}"),
            }
            let (a, b) = (before.overlays(was), after.overlays(time));
            assert!(a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| alike(&a.source, &b.source)), "{time}");
            let (a, b) = (sounds(before, was), sounds(after, time));
            assert!(a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| near(*a, *b)), "{time}: {a:?} {b:?}");
        }
    }

    const RANGES: [(f64, f64); 3] = [(1.0, 1.5), (2.75, 5.5), (10.0, 11.0)];

    #[test]
    fn every_track_closes_up_together() {
        let (mut video, media, [a, _, c]) = track();
        let long = video.add_media("long.mp4".into(), info(60.0, 640, 640));
        video.add_to_lane(LaneKind::Video, media, 0.5).unwrap();
        video.add_to_lane(LaneKind::Audio, media, 7.0).unwrap();
        video.add_to_lane(LaneKind::Audio, long, 0.0).unwrap();
        for id in [a, c] {
            video.set_effects(id, vec![Effect::new(crate::effects::EffectKind::Grain)]);
            let repeat = Some(Animation { kind: LoopKind::Swing, duration: 1.7 });
            video.set_animations(id, Animations { repeat, ..Default::default() });
        }
        let after = cut(&video, &RANGES);
        same(&video, &after, &RANGES);
        assert_eq!((after.main_duration(), after.duration()), (7.75, 55.75));
        // In any order and overlapping, it is the same.
        let nonsense = [(3.0, 3.0), (9.0, 8.0), (f64::NAN, 5.0), (3.0, f64::NAN)];
        let mixed = [&[(10.0, 11.0), (4.0, 5.5), (1.0, 1.5), (2.75, 4.5)][..], &nonsense].concat();
        same(&video, &cut(&video, &mixed), &RANGES);
        for nothing in [&[][..], &[(-5.0, 0.0), (60.0, 90.0), (2.0, 2.0)]] {
            assert!(cut(&video, nothing).content_eq(&video));
        }
        let gone = cut(&video, &[(-1.0, f64::INFINITY)]);
        assert_eq!((gone.duration(), gone.lanes().len()), (0.0, 0));
    }

    #[test]
    fn speeds_reverse_and_freezes_stay_in_step() {
        for speed in [0.5, 1.0, 3.0] {
            for reversed in [false, true] {
                for own_sound in [false, true] {
                    let (mut video, media, [a, b, _]) = track();
                    let over = video.add_to_lane(LaneKind::Video, media, 0.5).unwrap();
                    for id in [a, b, over] {
                        video.set_reversed(id, reversed);
                        video.set_picture_speed_only(id, own_sound);
                        video.set_speed(id, speed);
                    }
                    same(&video, &cut(&video, &RANGES), &RANGES);
                }
            }
        }
        // Made longer after it got slower, a clip is heard for longer too.
        let (mut video, _, [_, _, c]) = track();
        video.trim(c, Edge::End, -2.0);
        video.set_picture_speed_only(c, true);
        video.set_speed(c, 0.5);
        video.trim(c, Edge::End, 3.0);
        video.set_fades(c, 0.0, 1.0);
        let end = video.main_duration();
        for ranges in [&[(end - 2.0, end)][..], &[(end - 5.0, end - 4.0), (end - 1.0, end)], &[(7.5, 8.5), (end - 2.0, end)]] {
            let after = cut(&video, ranges);
            same(&video, &after, ranges);
            assert_eq!(after.clips.last().unwrap().fade_out, 1.0);
        }
        let (mut video, _, _) = track();
        let frozen = video.freeze_at(2.0, 3.0).unwrap();
        let after = cut(&video, &[(2.5, 3.0), (3.5, 4.0)]);
        same(&video, &after, &[(2.5, 3.0), (3.5, 4.0)]);
        assert_eq!(after.clip_span(frozen), Some((2.0, 4.0)), "held, it stays in one piece");
        assert_eq!(after.placed().count(), video.placed().count());
    }

    /// The same as two splits and a delete, when that is all there is to it.
    #[test]
    fn a_cut_is_two_splits_and_a_delete() {
        let (mut video, _, [a, b, _]) = track();
        video.set_reversed(b, true);
        video.set_picture_speed_only(a, true);
        video.set_fades(a, 0.5, 0.5);
        for (from, to) in [(1.0, 2.5), (5.0, 6.5)] {
            let after = cut(&video, &[(from, to)]);
            let mut split = video.clone();
            split.split_at(from).unwrap();
            split.split_at(to).unwrap();
            let middle = split.clip_at(from).unwrap().clip.id;
            split.select(Some(middle));
            assert!(split.delete_selected());
            let clips = |track: &VideoTrack| track.clips.iter().map(|clip| Clip { id: 0, ..clip.clone() }).collect::<Vec<_>>();
            assert_eq!(clips(&after), clips(&split));
        }
    }

    #[test]
    fn a_clip_comes_in_and_goes_out_as_before() {
        let (mut video, _, [a, b, _]) = track();
        let fade = Some(Animation { kind: AnimationKind::Fade, duration: 0.5 });
        let out = Transition { kind: TransitionKind::Dissolve, duration: 0.5 };
        video.set_animations(a, Animations { enter: fade, exit: fade, repeat: None });
        video.set_fades(a, 0.5, 0.5);
        video.set_transition(a, Some(out));
        video.set_transition(b, Some(out));
        // Its edges and its middle.
        let after = cut(&video, &[(0.0, 0.5), (1.5, 2.0), (3.5, 5.0)]);
        let clips: Vec<Clip> = after.placed().take(3).map(|placed| placed.clip.clone()).collect();
        assert_eq!([clips[0].id, clips[2].id], [a, b]);
        let edges = |clip: &Clip| (clip.fade_in, clip.fade_out, clip.animations.enter, clip.animations.exit);
        assert_eq!(edges(&clips[0]), (0.5, 0.0, fade, None));
        assert_eq!(edges(&clips[1]), (0.0, 0.5, None, fade));
        assert_eq!((after.transition_after(a), after.transition_after(clips[1].id)), (None, Some(out)));
        assert_eq!(after.transition_after(b), Some(out));
        // Gone, a clip takes its own along and leaves those of others.
        let after = cut(&video, &[(4.0, 8.0)]);
        assert_eq!((after.transitions.len(), after.transition_after(a)), (1, Some(out)));
    }

    #[test]
    fn keyframes_stay_on_their_moments() {
        let (mut video, media, [a, ..]) = track();
        let over = video.add_to_lane(LaneKind::Video, media, 0.5).unwrap();
        for id in [a, over] {
            for (at, zoom) in [(0.5, 1.0), (3.5, 3.0)] {
                video.add_keyframe(id, Property::Zoom, at);
                video.set_look_at(id, Look { zoom, ..Look::default() }, at);
            }
        }
        same(&video, &cut(&video, &RANGES), &RANGES);
        // A photo closes up in one piece, its keyframes too.
        let still = video.add_media("p.png".into(), media::MediaInfo { still: true, has_audio: false, ..info(20.0, 640, 640) });
        let photo = video.add_to_lane(LaneKind::Video, still, 0.0).unwrap();
        for at in [1.0, 4.0, 12.0] {
            video.add_keyframe(photo, Property::Opacity, at);
        }
        let after = cut(&video, &[(2.0, 5.0), (6.0, 7.0)]);
        assert_eq!(after.clip_span(photo), Some((0.0, 16.0)));
        assert_eq!(after.keyframe_times(photo, None), [1.0, 2.0, 8.0]);
    }

    /// An arrow that follows something in the video goes on following it.
    #[test]
    fn a_photo_that_moves_stays_on_its_moments() {
        let (mut video, ..) = track();
        let still = video.add_media("p.png".into(), media::MediaInfo { still: true, has_audio: false, ..info(12.0, 640, 640) });
        let over = video.add_to_lane(LaneKind::Video, still, 0.0).unwrap();
        let main = video.append(still).unwrap();
        let frozen = video.freeze_at(2.0, 3.0).unwrap();
        for id in [over, main, frozen] {
            for (at, zoom) in [(0.5, 1.0), (2.5, 3.0)] {
                video.add_keyframe(id, Property::Zoom, at);
                video.set_look_at(id, Look { zoom, ..Look::default() }, at);
            }
        }
        let ranges = [(1.0, 1.5), (2.75, 3.5), (16.0, 17.0)];
        let after = cut(&video, &ranges);
        same(&video, &after, &ranges);
        // Its edges too, and where it holds still it stays in one piece.
        same(&video, &cut(&video, &[(0.0, 1.0)]), &[(0.0, 1.0)]);
        assert_eq!(cut(&video, &[(5.0, 6.0)]).clip_span(over), Some((0.0, video.clip_span(over).unwrap().1 - 1.0)));
    }

    #[test]
    fn leftovers_too_short_go_from_every_track() {
        let (mut video, media, _) = track();
        let over = video.add_to_lane(LaneKind::Audio, media, 4.0).unwrap();
        let mut state = state(&video);
        // 0.03 s of the first clip and 0.02 s inside the second.
        let gone = state.remove_ranges(&[(3.0, 3.97), (5.0, 5.5), (5.52, 6.0)], &[]).unwrap();
        assert!(near(gone, 2.0));
        assert_eq!(state.video.placed().map(|placed| placed.clip.duration).collect::<Vec<_>>(), [3.0, 1.0, 2.0, 4.0]);
        same(&video, &state.video, &[(3.0, 4.0), (5.0, 6.0)]);
        assert_eq!(state.video.clip_span(over), Some((3.0, 4.0)));
        // A clip that short to begin with is someone's: it stays.
        let (mut video, ..) = track();
        video.clips[1].duration = 0.02;
        assert_eq!(cut(&video, &[(3.0, 4.0), (4.02, 5.0)]).placed().count(), 3);
    }

    #[test]
    fn music_plays_on_and_ends_with_the_rest() {
        let (mut video, media, _) = track();
        let song = video.add_media("song.mp3".into(), media::MediaInfo { video: None, ..info(60.0, 1, 1) });
        let music = video.add_to_lane(LaneKind::Audio, song, 0.0).unwrap();
        video.trim_lane_clip(music, Edge::End, -48.0);
        video.set_fades(music, 0.0, 2.0);
        let voice = video.add_to_lane(LaneKind::Audio, media, 6.0).unwrap();
        let lane = |video: &VideoTrack, id| video.lane_clip(id).unwrap().0.id;
        let songs = lane(&video, music);
        // Named in the call, or ducked.
        let mut named = state(&video);
        assert_eq!(named.remove_ranges(&[(2.0, 7.0)], &[songs]), Ok(5.0));
        video.set_lane_duck(songs, true);
        let after = cut(&video, &[(2.0, 7.0)]);
        assert_eq!(after.lanes()[0].clips, named.video.lanes()[0].clips);
        let (_, clip) = after.lane_clip(music).unwrap();
        assert_eq!((clip.start, clip.duration, clip.source_start, clip.fade_out), (0.0, 7.0, 0.0, 2.0));
        assert_eq!((after.lanes()[0].clips.len(), after.clip_span(voice)), (1, Some((2.0, 5.0))));
        // Longer than the rest on purpose, it stays longer by as much.
        let mut longer = video.clone();
        longer.trim_lane_clip(music, Edge::End, 3.0);
        assert_eq!(cut(&longer, &[(2.0, 7.0)]).clip_span(music), Some((0.0, 10.0)));
        // Over well before the end, it isn't touched.
        let mut short = video.clone();
        short.trim_lane_clip(music, Edge::End, -6.0);
        assert_eq!(cut(&short, &[(2.0, 7.0)]).lanes()[0], short.lanes()[0]);
        // A song after a break begins and ends with the same pictures as before.
        let mut two = short.clone();
        let outro = two.add_to_lane(LaneKind::Audio, song, 8.0).unwrap();
        two.trim_lane_clip(outro, Edge::End, 12.0 - two.clip_span(outro).unwrap().1);
        assert_eq!(lane(&two, outro), songs);
        let after = cut(&two, &[(1.0, 2.0)]);
        assert_eq!((after.clip_span(music), after.clip_span(outro)), (Some((0.0, 6.0)), Some((7.0, 11.0))));
        // Without a break left, the first ends where the second begins.
        let after = cut(&two, &[(1.0, 5.0)]);
        assert_eq!((after.clip_span(music), after.clip_span(outro)), (Some((0.0, 4.0)), Some((4.0, 8.0))));
        // A picture is never music: it would show the wrong moment.
        let over = video.add_to_lane(LaneKind::Video, media, 6.0).unwrap();
        video.set_lane_duck(lane(&video, over), true);
        assert_eq!(cut(&video, &[(2.0, 7.0)]).clip_span(over), Some((2.0, 5.0)));
    }

    #[test]
    fn a_locked_track_is_never_left_behind() {
        let (mut video, media, _) = track();
        let over = video.add_to_lane(LaneKind::Video, media, 5.0).unwrap();
        let sound = video.add_to_lane(LaneKind::Audio, media, 0.0).unwrap();
        let lane = |video: &VideoTrack, id| TrackId::Lane(video.lane_clip(id).unwrap().0.id);
        for (track, until) in [(TrackId::Main, 12.0), (lane(&video, over), 9.0), (lane(&video, sound), 4.0)] {
            let mut locked = video.clone();
            locked.set_locked(track, true);
            let mut state = state(&locked);
            state.captions.add_caption(1.0);
            let before = state.clone();
            for range in [(0.5, 1.0), (until - 0.5, until + 1.0)] {
                assert_eq!(state.remove_ranges(&[range], &[]), Err(track));
                assert!(state.same_content(&before));
            }
            // After its end nothing of it has to move.
            if until < 12.0 {
                assert!(near(state.remove_ranges(&[(until, until + 1.0)], &[]).unwrap(), 1.0));
            }
        }
        // Locked music stops only what would make it shorter.
        let TrackId::Lane(songs) = lane(&video, sound) else { unreachable!() };
        video.set_lane_duck(songs, true);
        video.set_locked(TrackId::Lane(songs), true);
        assert_eq!(state(&video).remove_ranges(&[(1.0, 3.0)], &[]), Ok(2.0));
        assert_eq!(state(&video).remove_ranges(&[(1.0, 10.0)], &[]), Err(TrackId::Lane(songs)));
    }

    #[test]
    fn what_stays_stays_selected() {
        let (mut video, _, [a, b, c]) = track();
        video.select(Some(b));
        video.toggle_selected(c);
        video.toggle_selected(a);
        assert_eq!(cut(&video, &[(1.0, 2.0), (3.5, 9.0)]).selection(), [c, a]);
    }

    fn timed(words: &[(f64, f64)]) -> Vec<WordTiming> {
        words.iter().map(|&(start, end)| WordTiming { start, end }).collect()
    }

    #[test]
    fn captions_lose_the_words_cut_and_move_back() {
        let (video, ..) = track();
        let mut state = state(&video);
        let words = timed(&[(0.0, 0.5), (0.5, 1.0), (1.0, 1.5), (1.5, 2.0)]);
        let cue = |text: &str| CueText { text: text.into(), words: words.clone() };
        state.captions.replace_all(vec![
            (0.0, 0.8, cue("before")),
            (1.0, 3.0, cue("one two\nthree four")),
            (4.0, 6.0, cue("five six seven eight")),
            (8.0, 10.0, cue("later on it goes")),
        ]);
        let before = state.captions.clone();
        state.captions.select_all();
        state.remove_ranges(&[(1.5, 2.0), (3.9, 6.0)], &[]).unwrap();
        let items = state.captions.captions();
        assert_eq!(items[0], before.captions()[0]);
        assert_eq!((items[1].text.as_str(), items[1].start, items[1].end), ("one three four", 1.0, 2.5));
        assert_eq!(items[1].words, timed(&[(0.0, 0.5), (0.5, 1.0), (1.0, 1.5)]));
        assert!(near(items[2].start, 5.4) && near(items[2].end, 7.4));
        assert_eq!((items[2].text.as_str(), &items[2].words), ("later on it goes", &words));
        assert_eq!((items.len(), state.captions.selection_len()), (3, 3));
    }

    /// Whisper stretches words into the silence beside them. They are heard
    /// all the same.
    #[test]
    fn a_word_that_is_still_heard_stays() {
        let (video, ..) = track();
        let mut state = state(&video);
        let words = timed(&[(0.0, 0.4), (0.4, 3.0), (3.0, 5.2), (5.2, 5.6)]);
        state.captions.replace_all(vec![(1.0, 6.6, CueText { text: "so here we go".into(), words })]);
        state.remove_ranges(&[(2.0, 5.9)], &[]).unwrap();
        let item = &state.captions.captions()[0];
        assert_eq!(item.text, "so here we go");
        assert!(item.words.iter().zip([0.0, 0.4, 1.0, 1.3]).all(|(word, start)| near(word.start, start)), "{item:?}");
        // Without times nobody knows which words went: all stay until the
        // whole caption goes.
        state.captions.replace_all(vec![(1.0, 5.0, "a guess loses words".to_string()), (6.0, 7.0, "gone".to_string())]);
        state.remove_ranges(&[(1.0, 4.0), (5.95, 7.0)], &[]).unwrap();
        let items = state.captions.captions();
        assert_eq!((items.len(), items[0].text.as_str(), items[0].start, items[0].end), (1, "a guess loses words", 1.0, 2.0));
    }

    /// Times read off a list are never exact: a cut that only brushes a
    /// short word doesn't take it along.
    #[test]
    fn a_short_word_isnt_lost_to_a_touch() {
        let (video, ..) = track();
        let cut = |ranges: &[(f64, f64)]| {
            let mut state = state(&video);
            let words = timed(&[(0.0, 0.25), (0.25, 0.5), (0.5, 0.58), (0.7, 1.2)]);
            let short = CueText { text: "I".into(), words: timed(&[(0.0, 0.08)]) };
            state.captions.replace_all(vec![(1.0, 2.2, CueText { text: "this is a test".into(), words }), (4.0, 4.08, short)]);
            state.remove_ranges(ranges, &[]).unwrap();
            state.captions.captions().iter().map(|item| item.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(cut(&[(1.575, 1.7), (4.075, 5.0)]), ["this is a test", "I"]);
        assert_eq!(cut(&[(1.495, 1.505), (3.0, 4.005)]), ["this is a test", "I"]);
        // Most of it gone, it goes.
        assert_eq!(cut(&[(1.52, 1.7), (4.02, 5.0)]), ["this is test"]);
    }

    #[test]
    fn captions_placed_by_hand_and_titles() {
        let (video, ..) = track();
        let mut state = state(&video);
        let words = timed(&[(0.0, 1.0), (1.0, 2.0)]);
        state.captions.replace_all(vec![(1.0, 3.0, CueText { text: "one two".into(), words })]);
        let id = state.captions.captions()[0].id;
        state.captions.set_anchor(id, (0.3, 0.3));
        // Split by hand, both halves have all the words.
        let title = state.texts.add_text(1.0, 4.0, "My title".into(), CaptionStyle::default(), (0.5, 0.2));
        state.texts.select(title, SelectMode::Replace);
        state.texts.apply_style(StyleChange::Highlight(Highlight::Word));
        state.texts.split(title, 3.0).unwrap();
        state.texts.add_text(6.0, 1.0, "Gone".into(), CaptionStyle::default(), (0.5, 0.5));
        state.texts.add_text(9.0, 9.0, "After the video".into(), CaptionStyle::default(), (0.5, 0.5));
        state.remove_ranges(&[(2.0, 4.0), (5.5, 7.5), (13.0, 14.0)], &[]).unwrap();
        let item = &state.captions.captions()[0];
        assert_eq!((item.text.as_str(), item.anchor, item.start, item.end), ("one", Some((0.3, 0.3)), 1.0, 2.0));
        let titles: Vec<_> = state.texts.captions().iter().map(|t| (t.text.as_str(), t.start, t.end)).collect();
        assert_eq!(titles, [("My title", 1.0, 2.0), ("My title", 2.0, 3.0), ("After the video", 5.0, 13.0)]);
    }

    /// An hour in 500 clips with 1,000 captions and as many cuts.
    #[test]
    fn a_long_project_stays_together() {
        let mut video = VideoTrack::default();
        let media = video.add_media("a.mp4".into(), info(7.2, 1280, 720));
        for index in 0..500 {
            video.append(media).unwrap();
            video.add_to_lane(LaneKind::Audio, media, f64::from(index) * 7.2).unwrap();
        }
        let mut state = state(&video);
        let words = timed(&[(0.0, 1.0), (1.0, 2.0), (2.0, 3.0)]);
        let cue = |n: usize| (n as f64 * 3.6, n as f64 * 3.6 + 3.0, CueText { text: "one two three".into(), words: words.clone() });
        state.captions.replace_all((0..1000).map(cue).collect());
        let ranges: Vec<_> = (0..1000).map(|n| f64::from(n) * 3.6).map(|at| (at + 1.0, at + 2.0)).collect();
        assert!(near(state.remove_ranges(&ranges, &[]).unwrap(), 1000.0));
        assert!(near(state.video.duration(), 2600.0) && near(state.video.main_duration(), 2600.0));
        // Main clips and what was detached from them, and the captions.
        let starts: Vec<f64> = state.video.placed().map(|placed| placed.start).collect();
        assert_eq!(starts.len(), state.video.lanes()[0].clips.len());
        assert!(starts.iter().zip(&state.video.lanes()[0].clips).all(|(a, b)| near(*a, b.start)));
        let items = state.captions.captions();
        assert!(items.len() == 1000 && items.iter().all(|item| item.text == "one three"));
        assert!(near(items[999].start, 999.0 * 2.6));
    }
}
