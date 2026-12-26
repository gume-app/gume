//! Going backwards through a video. Files only decode forward from a
//! keyframe, which may be seconds back, so the frames leading up to the one
//! on screen are kept, scaled down, and the stretch before them is decoded
//! while nobody waits: see `VideoDecoder::prepare`.

use std::collections::VecDeque;
use std::time::Instant;

use ffmpeg_next as ffmpeg;

use super::{FORWARD_LIMIT, Scaler, Stream, frame_bytes};
use crate::{Error, seek};

/// Frames kept at least, however large.
const LEAST: usize = 6;
/// And at most, however small.
const MOST: usize = 180;
/// How far back the next stretch begins, at least: files where every frame is
/// a keyframe would take a trip for each.
const STRETCH: usize = 12;
/// Of those after the one on screen, how many stay for a change of mind.
const AFTER: usize = 8;
/// Two times this close are the same.
const SAME: f64 = 1e-3;
/// Asked for a frame so many seconds before the stretch under way, that is
/// given up: it was a jump, not a hand that moves fast.
const JUMP: f64 = 2.0;

type Frame = ffmpeg::frame::Video;
type Frames = VecDeque<(f64, Frame)>;
type Size<'a> = &'a dyn Fn(u32, u32) -> (u32, u32);

pub(super) struct Backward {
    /// Only for as long as it goes backwards, not for good.
    pub for_now: bool,
    /// How much to keep.
    pub bytes: usize,
    /// One after another, without a gap, and the second each begins at.
    kept: Frames,
    /// Whether they begin with the file's first, and end with its last.
    first: bool,
    last: bool,
    /// Whether the decoder gives the one after them next.
    follows: bool,
    work: Option<Work>,
    /// Shown while there is nothing nearer.
    stand_in: Option<(f64, Frame)>,
    /// What was asked for last, and whether that was a step back.
    now: f64,
    pub back: bool,
}

/// What the decoder is at.
enum Work {
    /// Frames up to those kept, or anew with none kept.
    Stretch(Stretch),
    /// The way from a keyframe to the frame after those kept.
    Later,
}

struct Stretch {
    /// Where the decoder was sent.
    start: f64,
    /// Those from before are too far back to fit: scaling them down would be
    /// for nothing.
    from: f64,
    /// Where it ends: at the first of those kept, or once past the time
    /// asked for.
    end: f64,
    anew: bool,
    frames: Frames,
    /// The latest from before `from`: on screen when the stretch begins.
    skipped: Option<(f64, Frame)>,
    /// Whether `frames` begin where the decoder did.
    whole: bool,
}

fn holds(frames: &Frames, time: f64, first: bool, last: bool) -> bool {
    let (Some((begin, _)), Some((end, _))) = (frames.front(), frames.back()) else { return false };
    (first || *begin <= time + SAME) && (last || time < *end)
}

/// The place of the one on screen at `time`, or of the first.
fn place(frames: &Frames, time: f64) -> usize {
    frames.partition_point(|(t, _)| *t <= time + SAME).saturating_sub(1)
}

impl Backward {
    /// `shown` stays on screen until there is something nearer.
    pub fn new(bytes: usize, for_now: bool, shown: Option<(f64, Frame)>) -> Self {
        Self {
            for_now,
            bytes,
            kept: VecDeque::new(),
            first: false,
            last: false,
            follows: false,
            work: None,
            stand_in: shown,
            now: f64::INFINITY,
            back: true,
        }
    }

    /// Lets go of every frame but the one on screen.
    pub fn forget(&mut self) {
        let shown = self.kept.remove(place(&self.kept, self.now)).or(self.stand_in.take());
        *self = Self { now: self.now, back: self.back, ..Self::new(self.bytes, self.for_now, shown) };
    }

    /// Whether `time` is later than all those kept, and there is more.
    pub fn is_past(&self, time: f64) -> bool {
        !self.last && self.kept.back().is_some_and(|(last, _)| time >= *last)
    }

    /// The last one kept, if the decoder can go on right after it.
    pub fn go_on(mut self) -> Option<(f64, Frame)> {
        self.kept.pop_back().filter(|_| self.follows)
    }

    /// Whether it has what was asked for last.
    pub fn is_ready(&self) -> bool {
        self.with(self.now).is_some() || self.now.is_infinite()
    }

    /// How many frames to keep.
    fn room(&self) -> usize {
        let any = self.kept.front().or(match &self.work {
            Some(Work::Stretch(stretch)) => stretch.frames.front(),
            _ => None,
        });
        let bytes = any.map_or(1, |(_, frame)| frame_bytes(frame).max(1));
        (self.bytes / bytes).clamp(LEAST, MOST)
    }

    /// Those with the one on screen at `time`.
    fn with(&self, time: f64) -> Option<&Frames> {
        if holds(&self.kept, time, self.first, self.last) {
            return Some(&self.kept);
        }
        match &self.work {
            Some(Work::Stretch(stretch)) if holds(&stretch.frames, time, false, false) => Some(&stretch.frames),
            _ => None,
        }
    }

    /// The one on screen at `time`, or the nearest there is. While it goes
    /// back that is never one later than the one before.
    pub fn at(&self, time: f64) -> Option<(f64, &Frame)> {
        let found = if let Some(frames) = self.with(time) {
            frames.get(place(frames, time))
        } else {
            let begun = match &self.work {
                Some(Work::Stretch(stretch)) if stretch.whole => stretch.frames.front(),
                _ => None,
            };
            let kept = self.kept.get(place(&self.kept, time));
            let all = [kept, self.stand_in.as_ref(), begun].into_iter().flatten();
            all.min_by(|a, b| (a.0 - time).abs().total_cmp(&(b.0 - time).abs()))
        };
        found.map(|(time, frame)| (*time, frame))
    }
}

impl Stream {
    /// `frame_at` from the frames kept, decoding what is missing. Past
    /// `until` it gives the nearest there is instead, and false.
    pub(super) fn frame_backward(
        &mut self,
        time: f64,
        until: Option<Instant>,
        size: Size,
        shrinker: &mut Scaler,
    ) -> Result<(Option<(f64, &Frame)>, bool), Error> {
        let time = time.max(0.0);
        let Some(mut way) = self.backward.take() else { return Ok((None, true)) };
        let reached = self.reach(&mut way, time, until, size, shrinker);
        if reached.is_err() {
            // To go on after it.
            way.forget();
        }
        let way = self.backward.insert(way);
        reached.map(|exact| (way.at(time), exact))
    }

    /// Decodes one frame, at most, of what comes next. False when there is
    /// nothing to do.
    pub(super) fn prepare_backward(&mut self, size: Size, shrinker: &mut Scaler) -> bool {
        let Some(mut way) = self.backward.take() else { return false };
        let more = self.prepare_way(&mut way, size, shrinker).unwrap_or_else(|_| {
            way.forget();
            false
        });
        self.backward = Some(way);
        more
    }

    fn prepare_way(&mut self, way: &mut Backward, size: Size, shrinker: &mut Scaler) -> Result<bool, Error> {
        if way.back && matches!(way.work, Some(Work::Later)) {
            way.work = None;
        }
        if way.work.is_some() {
            self.work_on(way, size, shrinker)?;
            return Ok(true);
        }
        if way.kept.is_empty() {
            return Ok(false);
        }
        let (room, place) = (way.room(), place(&way.kept, way.now));
        if way.back && !way.first && place < room / 2 {
            self.begin_earlier(way, f64::INFINITY, AFTER.min(room / 4))?;
            return Ok(true);
        }
        let later = !way.back && way.for_now && !way.follows && !way.last;
        if later && way.kept.len() - place <= room / 2 {
            let (last, _) = way.kept.back().expect("not empty");
            self.jump(*last)?;
            way.work = Some(Work::Later);
            return Ok(true);
        }
        Ok(false)
    }

    /// Makes `way` hold what is on screen at `time`; false if that would
    /// take longer than `until`.
    fn reach(
        &mut self,
        way: &mut Backward,
        time: f64,
        until: Option<Instant>,
        size: Size,
        shrinker: &mut Scaler,
    ) -> Result<bool, Error> {
        if (time - way.now).abs() > 1e-6 {
            way.back = time < way.now;
        }
        way.now = time;
        loop {
            // Without a single frame there is no use in looking on.
            if way.with(time).is_some() || way.last && way.kept.is_empty() {
                way.stand_in = None;
                return Ok(true);
            }
            let leads_there = match &way.work {
                // Even if the hand is past it by now: giving up again and
                // again, nothing would ever be done.
                Some(Work::Stretch(stretch)) => (stretch.start - JUMP..stretch.end + FORWARD_LIMIT).contains(&time),
                _ => false,
            };
            if !leads_there {
                way.work = None;
                let (first, last) = (way.kept.front().map(|kept| kept.0), way.kept.back().map(|kept| kept.0));
                if first.is_some_and(|first| (first - JUMP..first).contains(&time)) {
                    self.begin_earlier(way, time, 0)?;
                } else if way.follows && last.is_some_and(|last| (last..last + FORWARD_LIMIT).contains(&time)) {
                    self.append(way, size, shrinker)?;
                    continue;
                } else {
                    self.begin_at(way, time)?;
                }
            }
            if until.is_some_and(|until| Instant::now() >= until) {
                return Ok(false);
            }
            self.work_on(way, size, shrinker)?;
        }
    }

    /// Everything anew, with the frames on the way from the keyframe before
    /// `time`.
    fn begin_at(&mut self, way: &mut Backward, time: f64) -> Result<(), Error> {
        way.forget();
        let start = time - LEAST as f64 * self.frame_time;
        let from = time - (MOST / 2) as f64 * self.frame_time;
        self.begin(way, Stretch { start, from, end: time, anew: true, frames: VecDeque::new(), skipped: None, whole: true })
    }

    /// Starts on the stretch before those kept, from `time` on or earlier,
    /// letting go of all but so many after the one on screen. It begins at a
    /// keyframe, so that no frame is decoded twice, and no sooner than it
    /// has to: the ones needed first come last.
    fn begin_earlier(&mut self, way: &mut Backward, time: f64, after: usize) -> Result<(), Error> {
        let Some(&(end, _)) = way.kept.front() else { return Ok(()) };
        let stay = place(&way.kept, way.now) + 1 + after;
        if stay < way.kept.len() {
            way.kept.truncate(stay);
            way.last = false;
        }
        way.follows = false;
        let count = way.room().saturating_sub(way.kept.len()).max(LEAST);
        let from = end - count as f64 * self.frame_time;
        let start = time.min(end - STRETCH as f64 * self.frame_time);
        self.begin(way, Stretch { start, from, end, anew: false, frames: VecDeque::new(), skipped: None, whole: true })
    }

    fn begin(&mut self, way: &mut Backward, stretch: Stretch) -> Result<(), Error> {
        self.jump(stretch.start)?;
        way.work = Some(Work::Stretch(stretch));
        Ok(())
    }

    /// Adds the next frame after those kept.
    fn append(&mut self, way: &mut Backward, size: Size, shrinker: &mut Scaler) -> Result<(), Error> {
        match self.decode_next()? {
            Some((t, frame)) => way.kept.push_back((t, self.shrunk(frame, size, shrinker))),
            None => way.last = true,
        }
        while way.kept.len() > way.room() {
            way.kept.pop_front();
            way.first = false;
        }
        Ok(())
    }

    /// Decodes one frame of the work under way.
    fn work_on(&mut self, way: &mut Backward, size: Size, shrinker: &mut Scaler) -> Result<(), Error> {
        let next = self.decode_next()?;
        let room = way.room().saturating_sub(way.kept.len()).max(LEAST);
        match &mut way.work {
            Some(Work::Stretch(stretch)) => {
                let ended = next.is_none();
                let next = next.filter(|(t, _)| stretch.anew || *t < stretch.end - SAME);
                // Anew it takes one more, to know how long the last lasts.
                let done = next.as_ref().is_none_or(|(t, _)| *t > stretch.end + SAME);
                if next.as_ref().is_some_and(|(t, _)| *t < stretch.from) {
                    stretch.whole = false;
                    stretch.skipped = next;
                    return Ok(());
                }
                for (t, frame) in stretch.skipped.take().into_iter().chain(next) {
                    stretch.frames.push_back((t, self.shrunk(frame, size, shrinker)));
                }
                while stretch.frames.len() > room {
                    stretch.frames.pop_front();
                    stretch.whole = false;
                }
                if done {
                    way.join(ended);
                }
            }
            Some(Work::Later) => {
                let ends = way.kept.back().map_or(0.0, |(last, _)| *last);
                match next {
                    Some((t, _)) if t <= ends + SAME => return Ok(()),
                    Some((t, frame)) => way.kept.push_back((t, self.shrunk(frame, size, shrinker))),
                    None => way.last = true,
                }
                (way.work, way.follows) = (None, true);
            }
            None => {}
        }
        Ok(())
    }

    /// Goes to the keyframe at or before `time`.
    fn jump(&mut self, time: f64) -> Result<(), Error> {
        seek(&mut self.input, time.max(0.0) + self.start)?;
        self.decoder.flush();
        (self.at_end, self.drained) = (false, false);
        Ok(())
    }
}

impl Backward {
    /// The stretch under way is done: its frames go before those kept.
    /// `ended` if the file did.
    fn join(&mut self, ended: bool) {
        let Some(Work::Stretch(mut stretch)) = self.work.take() else { return };
        // With nothing there, there is nothing to look for again.
        self.first = stretch.whole && stretch.start <= 0.0 || stretch.frames.is_empty();
        if stretch.anew {
            (self.last, self.follows) = (ended, true);
        }
        stretch.frames.append(&mut self.kept);
        self.kept = stretch.frames;
    }
}
