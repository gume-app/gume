//! Pictures worked out before they are asked for: while one is decoded, the
//! people are found in the one before it, and the one before that is cut
//! out. Each step has its own thread and does its pictures in order, so the
//! outcome is the same as one after another, only sooner. Used where
//! backgrounds are removed: the rest is quick enough without.
//!
//! A step hands a picture on only when the next one is free, so there is
//! never more than one per step: at 1080p, 8 MB each for every video that
//! shows. While playing, a few finished ones wait besides, a seventh to
//! half as large.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use media::IdleDecoder;

use crate::cutout::{Found, Mattes};
use crate::render::{Cutter, Files, Parts, Picture, Taken};
use crate::video_track::{FramePlan, FrameSource, Overlay, VideoTrack};

/// How many steps there are, each with a picture under way.
pub(crate) const STEPS: usize = 3;
/// Finished ones that may wait for their turn while playing. Finding the
/// people takes long in some pictures and no time in others.
const WAITING: usize = 2;
/// Pictures under way at once while playing.
pub(crate) const AHEAD: usize = STEPS + WAITING;
/// How late a picture may come out before some are left out to catch up, in
/// seconds: about as long as working one out takes a phone.
const LATE: f64 = 0.035;
/// Later than this, one isn't shown if another is on its way: lips would be
/// seen to move after their sound.
const TOO_LATE: f64 = 0.08;
/// How far a `Stretch` goes back and on, in seconds: more than what is under
/// way on a device that shows only eight pictures a second.
const REACH: f64 = 0.6;
/// Pictures a second for what moves by itself: photos and slowed down videos
/// can be moved by keyframes and animations.
const SMOOTH: f64 = 30.0;
/// The most pictures a second worth drawing, as many as most screens show.
const MOST: f64 = 60.0;
/// From one picture of a clip to the next, in seconds of its file, at most.
const GOES_ON: f64 = 1.0;
/// A picture waited for so long was not there in time.
const WAITED: Duration = Duration::from_millis(2);
/// The share of a frame's time drawing it may take before work goes ahead:
/// threads and memory are for devices that need them.
pub(crate) const QUICK: f64 = 0.75;

/// All there is to see at one moment of the timeline, but for the texts.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub plan: FramePlan,
    pub overlays: Vec<Overlay>,
}

impl Moment {
    pub fn of(video: &VideoTrack, time: f64) -> Self {
        Self { plan: video.frame_plan(time), overlays: video.overlays(time) }
    }

    /// What is drawn, in that order, each with the side its decoder is for.
    pub(crate) fn sources(&self) -> impl Iterator<Item = (&FrameSource, u8)> {
        let (from, to) = match &self.plan {
            FramePlan::Black => (None, None),
            FramePlan::Single(source) => (Some(source), None),
            FramePlan::Blend { from, to, .. } => (from.as_ref(), to.as_ref()),
        };
        let main = from.map(|source| (source, 0)).into_iter().chain(to.map(|source| (source, 1)));
        main.chain(self.overlays.iter().enumerate().map(|(index, overlay)| (&overlay.source, overlay_side(index))))
    }

    fn cuts_out(&self) -> bool {
        self.sources().any(|(source, _)| source.look.cutout.is_some())
    }
}

pub(crate) fn overlay_side(index: usize) -> u8 {
    2 + index.min(200) as u8
}

/// What plays around a moment: enough to work pictures out before their
/// turn, and to tell when an edit changed them.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    /// Each picture and the timeline second it begins at. They are as many
    /// as what shows there has, whichever clip comes first.
    moments: Vec<(f64, Arc<Moment>)>,
    /// Which of them to show.
    now: usize,
    /// How long that is on screen, in seconds.
    pub(crate) frame: f64,
}

/// Pictures a second for a video with `rate` of its own at some speed.
fn worth_drawing(rate: f64) -> f64 {
    if rate < 20.0 { SMOOTH } else { rate.min(MOST) }
}

impl Stretch {
    /// For playing forward at normal speed through a timeline `duration`
    /// long. `None` where no background is removed: then it isn't worth it.
    pub fn around(video: &VideoTrack, time: f64, duration: f64) -> Option<Self> {
        if !video.cuts_out() {
            return None;
        }
        let shown = video.video_rates(time - REACH, time + REACH);
        let rate_at = |time: f64| {
            let there = shown.iter().filter(|(from, to, _)| (*from..*to).contains(&time));
            there.map(|(.., rate)| worth_drawing(*rate)).reduce(f64::max).unwrap_or(SMOOTH)
        };
        let mut rates: Vec<f64> = shown.iter().map(|(.., rate)| worth_drawing(*rate)).chain([SMOOTH]).collect();
        rates.sort_by(f64::total_cmp);
        rates.dedup();
        // Counted from the start of the timeline, so that they are the same
        // ones from wherever they are looked at.
        let mut times: Vec<f64> = Vec::new();
        for rate in rates {
            let first = ((time - REACH) * rate).ceil().max(0.0) as u64;
            let all = (first..).map(|n| n as f64 / rate).take_while(|at| *at <= time + REACH && *at < duration - 1e-6);
            times.extend(all.filter(|at| rate_at(*at) == rate));
        }
        times.sort_by(f64::total_cmp);
        let now = times.partition_point(|at| *at <= time + 1e-6).checked_sub(1)?;
        let shows = Moment::of(video, times[now]);
        if !shows.cuts_out() {
            return None;
        }
        let frame = 1.0 / rate_at(times[now]);
        let moments = times.into_iter().map(|at| (at, Arc::new(Moment::of(video, at)))).collect();
        Some(Self { moments, now, frame })
    }

    /// The one that begins right at `time`.
    pub(crate) fn get(&self, time: f64) -> Option<&Arc<Moment>> {
        let at = self.moments.binary_search_by(|(at, _)| at.total_cmp(&time)).ok()?;
        Some(&self.moments[at].1)
    }

    /// The first one later than `time`.
    fn after(&self, time: f64) -> Option<&(f64, Arc<Moment>)> {
        self.moments.get(self.moments.partition_point(|(at, _)| *at <= time))
    }

    /// The moment to show, and the timeline second it begins at.
    pub(crate) fn shows(&self) -> &(f64, Arc<Moment>) {
        &self.moments[self.now]
    }

    /// The moment to show.
    pub fn now(&self) -> &Moment {
        &self.shows().1
    }
}

/// A picture to work out.
struct Asked {
    moment: Arc<Moment>,
    /// Nobody waits for it any more.
    unwanted: Arc<AtomicBool>,
}

/// One not taken yet, by the timeline second it begins at.
struct UnderWay {
    time: f64,
    moment: Arc<Moment>,
    unwanted: Arc<AtomicBool>,
}

impl UnderWay {
    fn wanted(&self) -> bool {
        !self.unwanted.load(Ordering::Relaxed)
    }
}

/// One after a step: what the step made for each source, or nothing if
/// nobody wanted it.
struct Step<T> {
    asked: Asked,
    made: Option<Vec<T>>,
    trouble: Option<String>,
}

/// One with everything done but putting it together.
pub(crate) struct Ready {
    pub moment: Arc<Moment>,
    pub pictures: Vec<Option<Picture>>,
    /// Why a background is still there.
    pub trouble: Option<String>,
}

/// What `Ahead` has for a moment.
pub(crate) enum Next {
    /// The one so many after the next.
    Take(usize),
    /// The next one's turn is yet to come: what is shown stays.
    Wait,
    /// After a jump or an edit.
    None,
}

/// The parts of `Decoders` at work on their own threads, until `end`.
pub(crate) struct Ahead {
    stop: Arc<AtomicBool>,
    under_way: VecDeque<UnderWay>,
    /// Seconds from one picture to the next while playing: more than a frame
    /// on a device that can't keep up.
    pace: f64,
    /// Some came too late since the last one taken.
    fell_behind: bool,
    asks: Option<flume::Sender<Asked>>,
    ready: Option<flume::Receiver<Step<Option<Picture>>>>,
    threads: Option<(JoinHandle<Files<IdleDecoder>>, JoinHandle<Mattes>, JoinHandle<Cutter>)>,
}

fn start<T: Send + 'static>(name: &str, work: impl FnOnce() -> T + Send + 'static) -> JoinHandle<T> {
    std::thread::Builder::new().name(name.into()).spawn(work).expect("failed to start a picture thread")
}

/// Whether `source` plays on from the picture before, even if some between
/// them were left out.
fn goes_on(before: &Moment, source: &FrameSource) -> bool {
    let way = if source.reversed { -1.0 } else { 1.0 };
    before.sources().any(|(last, _)| {
        let same = last.path == source.path && last.reversed == source.reversed && last.look.cutout.is_some();
        same && (0.0..GOES_ON).contains(&((source.time - last.time) * way))
    })
}

impl Ahead {
    /// For playing on after `shown`, given the seconds from one picture to
    /// the next so far.
    pub fn playing(parts: Parts, pace: f64, shown: Arc<Moment>) -> Self {
        let mut ahead = Self::start(parts, WAITING, Some(shown));
        ahead.pace = pace;
        ahead
    }

    /// For any moments, all of them wanted.
    pub fn new(parts: Parts) -> Self {
        Self::start(parts, 0, None)
    }

    /// With room for so many finished pictures. `shown` is the one before,
    /// when playing.
    fn start(parts: Parts, waiting: usize, mut shown: Option<Arc<Moment>>) -> Self {
        let Parts { files, mut mattes, mut cutter } = parts;
        let files = files.rest();
        let stop = Arc::new(AtomicBool::new(false));
        let (asks, asked) = flume::unbounded::<Asked>();
        // Without room in between: a picture waits where it was made.
        let (taken, to_find) = flume::bounded::<Step<Taken>>(0);
        let (found, to_cut) = flume::bounded::<Step<Found>>(0);
        let (cut, ready) = flume::bounded(waiting);
        let halted = || {
            let stop = stop.clone();
            move || stop.load(Ordering::Relaxed)
        };

        let halt = halted();
        let decoding = start("picture-decode", move || {
            let mut files = files.wake();
            for asked in asked {
                let wanted = !asked.unwanted.load(Ordering::Relaxed);
                let sources = asked.moment.sources().take_while(|_| !halt());
                let made = wanted.then(|| {
                    let last = shown.as_deref();
                    let take = |(source, side)| files.take(source, side, last.is_some_and(|last| goes_on(last, source)));
                    sources.map(take).collect()
                });
                if let (true, Some(shown)) = (wanted, &mut shown) {
                    *shown = asked.moment.clone();
                }
                if halt() || taken.send(Step { asked, made, trouble: None }).is_err() {
                    break;
                }
            }
            files.rest()
        });
        let halt = halted();
        let finding = start("picture-people", move || {
            for Step { asked, made, mut trouble } in to_find {
                // Even if nobody wants it any more: those after it are
                // steadied against it.
                let sources = asked.moment.sources().take_while(|_| !halt());
                let made = made.map(|taken| {
                    let find = |((source, _), taken)| mattes.find(source, taken, &mut trouble);
                    sources.zip(taken).map(find).collect()
                });
                if halt() || found.send(Step { asked, made, trouble }).is_err() {
                    break;
                }
            }
            mattes
        });
        let halt = halted();
        let cutting = start("picture-cut", move || {
            for Step { asked, made, trouble } in to_cut {
                let made = made.filter(|_| !asked.unwanted.load(Ordering::Relaxed)).map(|found| {
                    let sources = asked.moment.sources().take_while(|_| !halt());
                    let picture = |((source, side), found)| cutter.picture(source, side, found);
                    sources.zip(found).map(picture).collect()
                });
                if halt() || cut.send(Step { asked, made, trouble }).is_err() {
                    break;
                }
            }
            cutter
        });
        Self {
            stop,
            under_way: VecDeque::new(),
            pace: 0.0,
            fell_behind: false,
            asks: Some(asks),
            ready: Some(ready),
            threads: Some((decoding, finding, cutting)),
        }
    }

    pub fn under_way(&self) -> usize {
        self.under_way.len()
    }

    /// Asks for one more, after all those under way.
    pub fn ask(&mut self, time: f64, moment: Arc<Moment>) {
        let unwanted = Arc::new(AtomicBool::new(false));
        self.under_way.push_back(UnderWay { time, moment: moment.clone(), unwanted: unwanted.clone() });
        if let Some(asks) = &self.asks {
            // Fails only if a step crashed, which `take` finds out.
            let _ = asks.send(Asked { moment, unwanted });
        }
    }

    /// Asks for what comes after those under way, or after the one shown, as
    /// long as there is room: every picture, or as many as the device
    /// manages.
    pub fn ask_on(&mut self, stretch: &Stretch, shown: f64) {
        // Those not wanted any more take no room of their own: there is only
        // so much between the steps.
        while self.under_way.iter().filter(|one| one.wanted()).count() < AHEAD {
            let last = self.under_way.back().map_or(shown, |last| last.time);
            // When it will be done, if each takes as long as those before.
            let done = stretch.shows().0 + self.pace * (self.under_way.len() + 1) as f64;
            let Some(mut next) = stretch.after(last) else { return };
            if done - next.0 > LATE.max(stretch.frame * 1.01) {
                let Some(later) = stretch.after(last.max(done - stretch.frame / 2.0)) else { return };
                next = later;
            }
            self.ask(next.0, next.1.clone());
        }
    }

    /// Which one to show now.
    pub fn next(&mut self, stretch: &Stretch) -> Next {
        while self.under_way.front().is_some_and(|front| !front.wanted()) {
            match self.ready.as_ref().map(|ready| ready.try_recv()) {
                Some(Ok(_)) => self.under_way.pop_front(),
                Some(Err(flume::TryRecvError::Empty)) => break,
                // A step crashed: `take` finds out.
                _ => return Next::Take(0),
            };
        }
        let now = stretch.shows().0;
        let good = |one: &UnderWay| one.wanted() && stretch.get(one.time) == Some(&one.moment);
        let due = |one: &UnderWay| one.time <= now && good(one);
        // The next one, though a little late: leaving it out would be seen.
        if let Some(skip) = self.under_way.iter().position(|one| due(one) && now - one.time <= TOO_LATE) {
            return Next::Take(skip);
        }
        let comes = self.under_way.iter().any(|one| one.time > now && good(one));
        match self.under_way.iter().rposition(due) {
            Some(last) if comes => {
                for one in self.under_way.iter().take(last + 1) {
                    one.unwanted.store(true, Ordering::Relaxed);
                }
                self.fell_behind = true;
                Next::Wait
            }
            // However late: drawing another instead would take still longer,
            // with the files already read beyond it.
            Some(last) => Next::Take(last),
            None if comes => Next::Wait,
            None => Next::None,
        }
    }

    /// `take` while playing, `step` seconds after the one before. Learns how
    /// many go by from one picture to the next.
    pub fn take_in_time(&mut self, skip: usize, step: f64, frame: f64) -> Option<(f64, Ready)> {
        let start = Instant::now();
        let taken = self.take(skip);
        // One that was there already tells nothing, but that it may be
        // quicker.
        let waited = start.elapsed() > WAITED || std::mem::take(&mut self.fell_behind);
        let step = if waited { step.max(frame) } else { frame };
        self.pace += (step - self.pace) / 4.0;
        eprintln!("T {:.3} skip {skip} wait {:.3} step {step:.3} pace {:.3} left {:?}", taken.as_ref().map_or(0.0, |t| t.0), start.elapsed().as_secs_f64(), self.pace, self.under_way.iter().map(|o| ((o.time*30.0).round(), o.wanted())).collect::<Vec<_>>());
        taken
    }

    /// Waits for the one `skip` after the next, and its place. `None` when a
    /// step crashed.
    pub fn take(&mut self, skip: usize) -> Option<(f64, Ready)> {
        for one in self.under_way.iter().take(skip) {
            one.unwanted.store(true, Ordering::Relaxed);
        }
        for _ in 0..skip {
            self.ready.as_ref()?.recv().ok()?;
            self.under_way.pop_front();
        }
        let done = self.ready.as_ref()?.recv().ok()?;
        let UnderWay { time, moment, .. } = self.under_way.pop_front()?;
        Some((time, Ready { moment, pictures: done.made?, trouble: done.trouble }))
    }

    /// Stops after the picture each step is at, at most, and gives the parts
    /// back as they are then. An error is a step's panic.
    pub fn end(mut self) -> std::thread::Result<Parts> {
        self.join().expect("only here")
    }

    fn join(&mut self) -> Option<std::thread::Result<Parts>> {
        let (decoding, finding, cutting) = self.threads.take()?;
        self.stop.store(true, Ordering::Relaxed);
        // Whoever waits for another step stops waiting.
        (self.asks, self.ready) = (None, None);
        // All of them, before looking at what became of any.
        let (files, mattes, cutter) = (decoding.join(), finding.join(), cutting.join());
        let parts = || {
            let (mut files, mattes) = (files?.wake(), mattes?);
            // Some of what was decoded was never looked at.
            files.looks = mattes.looks();
            Ok(Parts { files, mattes, cutter: cutter? })
        };
        Some(parts())
    }

    /// Gone once every thread is.
    #[cfg(test)]
    pub fn pulse(&self) -> std::sync::Weak<AtomicBool> {
        Arc::downgrade(&self.stop)
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        let _ = self.join();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::cutout::tests::{moving, person};
    use crate::cutout::{Cutout, FINE_MODEL_MISSING, Quality};
    use crate::look::Look;
    use crate::render::Decoders;
    use crate::video_track::{Background, ClipId, LaneKind, Transition, TransitionKind};

    const SIZE: (u32, u32) = (320, 180);

    fn cut() -> Look {
        Look { cutout: Some(Cutout::default()), ..Look::default() }
    }

    /// The video twice with a transition in between, the second backwards,
    /// and a photo over them: all cut out, on every kind of background.
    pub(crate) fn everything(video: &Path) -> VideoTrack {
        let mut track = VideoTrack::default();
        let media = track.add_media(video.into(), media::probe(video).unwrap());
        let photo = track.add_media(person(), media::probe(&person()).unwrap());
        let clips = [track.append(media).unwrap(), track.append(media).unwrap()];
        for (clip, background) in clips.into_iter().zip([Background::Blur(0.5), Background::Color(0x00_C8_50)]) {
            track.set_look(clip, cut());
            track.set_background(clip, background);
        }
        track.set_reversed(clips[1], true);
        track.set_transition(clips[0], Some(Transition { kind: TransitionKind::Dissolve, duration: 0.3 }));
        let over = track.add_to_lane(LaneKind::Video, photo, 0.2).unwrap();
        track.set_look(over, cut());
        track.set_overlay_layout(over, 0.4, (0.8, 0.3));
        track
    }

    fn one(video: &Path) -> (VideoTrack, ClipId) {
        let mut track = VideoTrack::default();
        let media = track.add_media(video.into(), media::probe(video).unwrap());
        let clip = track.append(media).unwrap();
        track.set_look(clip, cut());
        track.set_background(clip, Background::Color(0xFF_00_00));
        (track, clip)
    }

    /// On a device that is never quick enough alone.
    fn around(track: &VideoTrack, frame: i64) -> Stretch {
        let stretch = Stretch::around(track, (frame as f64 + 0.5) / track.frame_rate(), track.duration());
        Stretch { frame: 0.0, ..stretch.unwrap() }
    }

    fn alone(decoders: &mut Decoders, moment: &Moment) -> Vec<u8> {
        decoders.render_with(&moment.plan, &moment.overlays)
    }

    #[test]
    fn at_once_is_the_same_as_one_by_one() {
        let video = moving("at-once");
        let track = everything(&video);
        let count = (track.duration() * 25.0) as usize;
        assert!(count > 30, "{count}");
        // Uneven steps too, as in an export at another frame rate.
        for rate in [25.0, 14.0] {
            let moments = || (0..(track.duration() * rate) as usize).map(|n| Moment::of(&track, n as f64 / rate));
            let mut decoders = Decoders::new(SIZE, true).with_chosen_cutouts();
            let mut serial = moments().map(|moment| alone(&mut decoders, &moment));
            let mut together = Decoders::new(SIZE, true).with_chosen_cutouts();
            let mut done = 0;
            together.render_all(moments(), |canvas, trouble| {
                assert_eq!(trouble, None);
                assert!(serial.next().unwrap() == canvas, "frame {done} at {rate}");
                done += 1;
                true
            });
            assert_eq!(done, moments().count());
        }
        let _ = std::fs::remove_file(video);
    }

    #[test]
    fn playing_shows_every_picture_in_order() {
        let video = moving("in-order");
        let track = everything(&video);
        let (mut ahead, mut serial) = (Decoders::new(SIZE, true), Decoders::new(SIZE, true));
        for frame in 0..(track.duration() * 25.0) as i64 {
            let stretch = around(&track, frame);
            assert!(ahead.play(&stretch) == alone(&mut serial, stretch.now()), "frame {frame}");
            // Asked for again, as a screen quicker than the video does.
            assert!(ahead.play(&stretch) == alone(&mut serial, stretch.now()), "frame {frame} again");
            assert_eq!(ahead.pulse().is_some(), frame > 0, "frame {frame}");
        }
        let _ = std::fs::remove_file(video);
    }

    /// The color behind the person, in a corner.
    fn behind(canvas: &[u8]) -> [u8; 3] {
        [canvas[2], canvas[1], canvas[0]]
    }

    #[test]
    fn an_edit_or_a_jump_shows_at_once() {
        let video = moving("edits");
        let (mut track, clip) = one(&video);
        let mut decoders = Decoders::new(SIZE, true);
        for frame in 0..5 {
            assert_eq!(behind(decoders.play(&around(&track, frame))), [255, 0, 0]);
        }
        let working = decoders.pulse().expect("working ahead");
        track.set_background(clip, Background::Color(0x00_00_FF));
        assert_eq!(behind(decoders.play(&around(&track, 5))), [0, 0, 255]);
        assert_eq!(working.strong_count(), 0, "what was begun before the edit is over");
        assert!(decoders.pulse().is_none(), "another edit may follow");
        assert_eq!(behind(decoders.play(&around(&track, 6))), [0, 0, 255]);
        assert!(decoders.pulse().is_some());

        // Forward and back: the very picture asked for, as if jumped to.
        for frame in [16, 3] {
            decoders.play(&around(&track, frame - 1));
            decoders.play(&around(&track, frame));
            let stretch = around(&track, frame);
            let source = |moment: &Moment| moment.sources().next().unwrap().0.time;
            let shown = decoders.shown().unwrap();
            assert_eq!(source(shown), source(stretch.now()), "frame {frame}");
        }
        // Stopped on a picture, and drawn at another size.
        let moment = Moment::of(&track, 0.3);
        let mut fresh = Decoders::new((160, 90), true);
        decoders.resize((160, 90));
        assert!(decoders.pulse().is_none());
        let (stopped, jumped) = (alone(&mut decoders, &moment), alone(&mut fresh, &moment));
        assert_eq!(stopped.len(), jumped.len());
        let _ = std::fs::remove_file(video);
    }

    #[test]
    fn a_slow_device_leaves_pictures_out_but_never_goes_back() {
        let video = moving("slow");
        let (track, _) = one(&video);
        let mut decoders = Decoders::new(SIZE, true);
        let (mut last, mut different) = (-1, 0);
        // Each takes one and a half frames' time.
        for frame in (0..13).map(|n| n * 3 / 2) {
            let stretch = around(&track, frame);
            decoders.play(&stretch);
            let shown = (decoders.shown_at().unwrap() * track.frame_rate()).round() as i64;
            assert!(shown >= last && (frame - 4..=frame).contains(&shown), "{shown} at {frame}, after {last}");
            different += (shown > last) as usize;
            last = shown;
        }
        assert!(different > 8, "{different} of 13");
        let _ = std::fs::remove_file(video);
    }

    #[test]
    fn nothing_is_left_behind() {
        let video = moving("left");
        let (track, _) = one(&video);
        let mut moment = Moment::of(&track, 0.0);
        // Dropped, stopped and drawn otherwise, at all sorts of times.
        for round in 0..24 {
            let mut decoders = Decoders::new(SIZE, true);
            for frame in 0..2 + round / 8 {
                decoders.play(&around(&track, frame));
            }
            let working = decoders.pulse().expect("working ahead");
            std::thread::sleep(std::time::Duration::from_millis(round as u64 % 8 * 4));
            match round % 3 {
                0 => drop(decoders),
                1 => decoders.resize((160, 90)),
                _ => drop(alone(&mut decoders, &moment)),
            }
            assert_eq!(working.strong_count(), 0, "round {round}");
        }
        // Nobody wants the rest.
        let mut decoders = Decoders::new(SIZE, true);
        let mut taken = 0;
        decoders.render_all((0..20).map(|n| Moment::of(&track, n as f64 / 25.0)), |_, _| {
            taken += 1;
            taken < 3
        });
        assert_eq!((taken, decoders.pulse().is_none()), (3, true));
        moment.overlays.clear();
        assert_eq!(behind(&alone(&mut decoders, &moment)), [255, 0, 0], "and it goes on");
        let _ = std::fs::remove_file(video);
    }

    #[test]
    fn trouble_on_the_way_is_told() {
        let video = moving("trouble");
        let (mut track, clip) = one(&video);
        // A step that panics does so for whoever waits, and only once.
        let with = |path: &str, frame: i64| {
            let mut moment = Moment::of(&track, frame as f64 / 25.0);
            if let FramePlan::Single(source) = &mut moment.plan {
                source.path = if path.is_empty() { source.path.clone() } else { PathBuf::from(path) };
            }
            moment
        };
        let mut decoders = Decoders::new(SIZE, true);
        let run = std::panic::AssertUnwindSafe(|| {
            let moments = (0..9).map(|n| with(if n == 4 { "crash" } else { "" }, n));
            decoders.render_all(moments, |_, _| true);
        });
        assert!(std::panic::catch_unwind(run).is_err());
        assert_eq!(behind(&alone(&mut decoders, &with("", 2))), [255, 0, 0]);
        // A file that is gone is a picture less, as ever.
        let mut black = 0;
        decoders.render_all((0..4).map(|n| with(if n == 2 { "gone.mp4" } else { "" }, n)), |canvas, trouble| {
            assert_eq!(trouble, None);
            black += (behind(&canvas) == [0, 0, 0]) as usize;
            true
        });
        assert_eq!(black, 1);

        if !Quality::Fine.is_ready() {
            let fine = Cutout { quality: Quality::Fine, ..Cutout::default() };
            track.set_look(clip, Look { cutout: Some(fine), ..Look::default() });
            let mut decoders = Decoders::new(SIZE, true).with_chosen_cutouts();
            let mut told = Vec::new();
            decoders.render_all((0..9).map(|n| Moment::of(&track, n as f64 / 25.0)), |_, trouble| {
                told.push(trouble);
                false
            });
            assert_eq!(told, [Some(FINE_MODEL_MISSING.to_string())]);
        }
        let _ = std::fs::remove_file(video);
    }

    #[test]
    fn only_backgrounds_that_go_are_worth_it() {
        let video = moving("worth");
        let (mut track, clip) = one(&video);
        let at = |track: &VideoTrack, time: f64| Stretch::around(track, time, track.duration());
        let stretch = at(&track, 0.41).unwrap();
        let shown = stretch.now().sources().next().unwrap().0.time;
        assert!((0.41 - 1.0 / 25.0..=0.41).contains(&shown), "{shown}");
        assert_eq!(stretch.after(stretch.shows().0).map(|next| next.0), Some((0.41 * track.frame_rate()).floor() + 1.0).map(|n| n / track.frame_rate()));
        let end = at(&track, 0.79).unwrap();
        assert!(end.after(end.shows().0).is_none_or(|last| last.0 < track.duration()), "nothing after the end");
        track.set_look(clip, Look::default());
        assert!(at(&track, 0.4).is_none());
        let _ = std::fs::remove_file(video);
    }

    /// A video of flat pictures, each a little brighter.
    fn flat(name: &str, frame_rate: u32, count: usize) -> PathBuf {
        let path = std::env::temp_dir().join(format!("opencut-ahead-{}-{name}.mp4", std::process::id()));
        let settings = media::EncodeSettings { width: 160, height: 90, frame_rate, sample_rate: 48_000, bits_per_pixel: 0.3 };
        let mut encoder = media::Encoder::create(&path, settings).unwrap();
        for n in 0..count {
            encoder.write_video(&[(n * 5 % 256) as u8; 160 * 90 * 4]).unwrap();
        }
        encoder.finish().unwrap();
        path
    }

    #[test]
    fn each_clip_plays_with_all_its_own_pictures() {
        let (slow, fast) = (flat("slow", 10, 10), flat("fast", 30, 30));
        let mut track = VideoTrack::default();
        let clips = [&slow, &fast].map(|path| {
            let media = track.add_media(path.clone(), media::probe(path).unwrap());
            let clip = track.append(media).unwrap();
            track.set_look(clip, cut());
            clip
        });
        // How many different pictures there are to see from one moment on.
        let pictures = |track: &VideoTrack, from: f64, to: f64| {
            let ticks = ((from * 240.0) as i64..(to * 240.0) as i64).map(|tick| tick as f64 / 240.0);
            let mut times: Vec<f64> = ticks
                .filter_map(|time| Stretch::around(track, time, track.duration()))
                .map(|stretch| stretch.now().sources().next().unwrap().0.time)
                .collect();
            times.dedup();
            times.len()
        };
        let cut = track.placed().nth(1).unwrap().start;
        assert!((29..=31).contains(&pictures(&track, cut, cut + 0.99)), "{}", pictures(&track, cut, cut + 0.99));
        // From whichever side it is looked at, a picture is the same one.
        let around = |time: f64| Stretch::around(&track, time, track.duration()).unwrap();
        let (before, after) = (around(cut - 0.3), around(cut + 0.2));
        let seen = before.moments.iter().filter(|(time, _)| *time > cut - 0.3 && *time < cut + 0.2);
        let mut both = 0;
        for (time, moment) in seen {
            assert_eq!(after.get(*time), Some(moment), "at {time}");
            both += 1;
        }
        assert!(both >= 14, "{both}");
        // Twice as fast it has twice as many.
        track.set_speed(clips[1], 2.0);
        let fast_forward = pictures(&track, cut, cut + 0.49);
        assert!((28..=31).contains(&fast_forward), "{fast_forward}");
        for path in [slow, fast] {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Plays by the clock, finding the people taking `pause` more, and gives how
    /// late each new one came, and how often the work began anew.
    fn by_the_clock(track: &VideoTrack, pause: Duration) -> (Vec<f64>, usize) {
        let mut decoders = Decoders::new(SIZE, true).slowed(pause);
        let start = Instant::now();
        let (mut late, mut begun, mut last) = (Vec::new(), 0, -1.0);
        let mut working = std::sync::Weak::new();
        loop {
            let time = start.elapsed().as_secs_f64();
            if time >= track.duration() {
                break;
            }
            decoders.play(&Stretch::around(track, time, track.duration()).unwrap());
            let shown = decoders.shown_at().unwrap();
            assert!(shown >= last, "{shown} after {last}");
            if shown > last {
                late.push(start.elapsed().as_secs_f64() - shown);
                last = shown;
            }
            if let Some(pulse) = decoders.pulse().filter(|pulse| !pulse.ptr_eq(&working)) {
                (working, begun) = (pulse, begun + 1);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        (late, begun)
    }

    #[test]
    fn a_very_slow_device_does_not_start_over() {
        let video = flat("very-slow", 30, 120);
        let (track, _) = one(&video);
        // Finding the people alone takes two, four and eight frames' time.
        for (pause, most) in [(60, 0.35), (130, 0.6), (260, 1.2)] {
            let (mut late, begun) = by_the_clock(&track, Duration::from_millis(pause));
            eprintln!("{pause} {begun} {late:.2?}");
            assert_eq!(begun, 1, "{pause} ms");
            let shown = late.len();
            assert!(shown as f64 > 4000.0 / pause as f64 * 0.5, "{shown} at {pause} ms");
            late.sort_by(f64::total_cmp);
            assert!(late[shown * 9 / 10] < most, "{late:?} at {pause} ms");
        }
        let _ = std::fs::remove_file(video);
    }

    #[test]
    fn playing_on_never_looks_back() {
        let video = moving("looks-back");
        let (mut track, clip) = one(&video);
        track.set_speed(clip, 0.5);
        let at = |time: f64| Moment::of(&track, time);
        let source = |moment: &Moment| moment.sources().next().unwrap().0.clone();
        assert!(goes_on(&at(0.1), &source(&at(0.3))) && goes_on(&at(0.1), &source(&at(0.1))));
        assert!(!goes_on(&at(0.3), &source(&at(0.1))), "back");
        // Uneven steps, as when pictures are left out.
        let mut files = Decoders::new(SIZE, true).into_files();
        let mut last = at(0.0);
        let mut before = Vec::new();
        for time in [0.0, 0.5, 0.6, 0.9, 1.4] {
            let now = at(time);
            before.push(files.take(&source(&now), 0, time > 0.0 && goes_on(&last, &source(&now))).before.len());
            last = now;
        }
        assert_eq!(before, [0; 5]);
        let taken = files.take(&source(&at(0.7)), 0, false);
        assert_eq!(taken.before.len(), 0, "seen just before");
        track.set_look(clip, Look::default());
        assert!(!goes_on(&Moment::of(&track, 0.1), &source(&last)), "it was whole");
        let _ = std::fs::remove_file(video);
    }
}
