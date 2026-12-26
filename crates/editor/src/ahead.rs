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
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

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

    /// Whether nothing changed what was shown at `time`, or it is too long
    /// ago to tell: that is how slow a device can be.
    pub(crate) fn still_has(&self, time: f64, moment: &Arc<Moment>) -> bool {
        time < self.moments[0].0 || self.get(time) == Some(moment)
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
    fate: Arc<Fate>,
}

/// What becomes of one asked for: `ASKED`, then `BEGUN`, or `LEFT_OUT` when
/// nobody waits for it any more.
struct Fate(AtomicU8);

const ASKED: u8 = 0;
const BEGUN: u8 = 1;
const LEFT_OUT: u8 = 2;

impl Fate {
    fn wanted(&self) -> bool {
        self.0.load(Ordering::Relaxed) != LEFT_OUT
    }

    /// Whether it is still wanted, now that its turn has come.
    fn begin(&self) -> bool {
        self.0.compare_exchange(ASKED, BEGUN, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }

    /// Only if nothing was done for it yet: once decoded, the people are
    /// found in it for those after it anyway, which is most of the work.
    fn leave_out_unless_begun(&self) {
        let _ = self.0.compare_exchange(ASKED, LEFT_OUT, Ordering::Relaxed, Ordering::Relaxed);
    }

    fn leave_out(&self) {
        self.0.store(LEFT_OUT, Ordering::Relaxed);
    }
}

/// One not taken yet, by the timeline second it begins at.
struct UnderWay {
    time: f64,
    moment: Arc<Moment>,
    fate: Arc<Fate>,
}

impl UnderWay {
    fn wanted(&self) -> bool {
        self.fate.wanted()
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
    /// How long a picture takes each step.
    took: Arc<[Took; STEPS]>,
    /// The same for a whole one, until every step has done some.
    guess: f64,
    /// What each picture is said to take, however quick this computer is.
    #[cfg(test)]
    pub said: Option<f64>,
    asks: Option<flume::Sender<Asked>>,
    ready: Option<flume::Receiver<Step<Option<Picture>>>>,
    threads: Option<(JoinHandle<Files<IdleDecoder>>, JoinHandle<Mattes>, JoinHandle<Cutter>)>,
}

/// How long a step works on a picture, on the average of the last few and
/// without what it waits for the others. Measured there, not by when
/// pictures are shown: that follows from how many were left out for it.
#[derive(Default)]
struct Took(AtomicU64);

impl Took {
    fn note(&self, since: Instant) {
        let (now, before) = (since.elapsed().as_nanos() as u64, self.0.load(Ordering::Relaxed));
        self.0.store(if before == 0 { now } else { (before * 3 + now) / 4 }.max(1), Ordering::Relaxed);
    }

    /// In seconds, if it did any.
    fn get(&self) -> Option<f64> {
        let nanos = self.0.load(Ordering::Relaxed);
        (nanos > 0).then(|| nanos as f64 / 1e9)
    }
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
    /// For playing on after `shown`, given the seconds a picture took to
    /// draw so far.
    pub fn playing(parts: Parts, taking: f64, shown: Arc<Moment>) -> Self {
        let mut ahead = Self::start(parts, WAITING, Some(shown));
        ahead.guess = taking;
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

        let took = Arc::new([const { Took(AtomicU64::new(0)) }; STEPS]);

        let (halt, times) = (halted(), took.clone());
        let decoding = start("picture-decode", move || {
            let mut files = files.wake();
            for asked in asked {
                let wanted = asked.fate.begin();
                let sources = asked.moment.sources().take_while(|_| !halt());
                let since = Instant::now();
                let made: Option<Vec<_>> = wanted.then(|| {
                    let last = shown.as_deref();
                    let take = |(source, side)| files.take(source, side, last.is_some_and(|last| goes_on(last, source)));
                    sources.map(take).collect()
                });
                if wanted {
                    times[0].note(since);
                    if let Some(shown) = &mut shown {
                        *shown = asked.moment.clone();
                    }
                }
                if halt() || taken.send(Step { asked, made, trouble: None }).is_err() {
                    break;
                }
            }
            files.rest()
        });
        let (halt, times) = (halted(), took.clone());
        let finding = start("picture-people", move || {
            for Step { asked, made, mut trouble } in to_find {
                // Even if nobody wants it any more: those after it are
                // steadied against it.
                let sources = asked.moment.sources().take_while(|_| !halt());
                let since = Instant::now();
                let made = made.map(|taken| {
                    let find = |((source, _), taken)| mattes.find(source, taken, &mut trouble);
                    let made = sources.zip(taken).map(find).collect();
                    times[1].note(since);
                    made
                });
                if halt() || found.send(Step { asked, made, trouble }).is_err() {
                    break;
                }
            }
            mattes
        });
        let (halt, times) = (halted(), took.clone());
        let cutting = start("picture-cut", move || {
            for Step { asked, made, trouble } in to_cut {
                let since = Instant::now();
                let made = made.filter(|_| asked.fate.wanted()).map(|found| {
                    let sources = asked.moment.sources().take_while(|_| !halt());
                    let picture = |((source, side), found)| cutter.picture(source, side, found);
                    let made = sources.zip(found).map(picture).collect();
                    times[2].note(since);
                    made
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
            took,
            guess: 0.0,
            #[cfg(test)]
            said: None,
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
        let fate = Arc::new(Fate(AtomicU8::new(ASKED)));
        self.under_way.push_back(UnderWay { time, moment: moment.clone(), fate: fate.clone() });
        if let Some(asks) = &self.asks {
            // Fails only if a step crashed, which `take` finds out.
            let _ = asks.send(Asked { moment, fate });
        }
    }

    /// Seconds until a picture asked for now is done: those before it go
    /// through the slowest step first.
    fn until_done(&self) -> f64 {
        let took = self.took.each_ref().map(Took::get);
        #[cfg(test)]
        let took = self.said.map_or(took, |said| [Some(said), Some(0.0), Some(0.0)]);
        let (slowest, all) = if let [Some(a), Some(b), Some(c)] = took {
            (a.max(b).max(c), a + b + c)
        } else {
            (self.guess, self.guess)
        };
        let done = self.ready.as_ref().map_or(0, |ready| ready.len());
        let before = self.under_way.iter().skip(done).filter(|one| one.wanted()).count();
        all + slowest * before as f64
    }

    /// Asks for what comes after those under way, or after the one shown, as
    /// long as there is room: every picture, or as many as the device
    /// manages. `since` is when `stretch` was now: drawing or waiting may
    /// have taken a while.
    pub fn ask_on(&mut self, stretch: &Stretch, shown: f64, since: Instant) {
        let now = stretch.shows().0 + since.elapsed().as_secs_f64();
        #[cfg(test)]
        let now = if self.said.is_some() { stretch.shows().0 } else { now };
        // Those not wanted any more take no room of their own: there is only
        // so much between the steps.
        while self.under_way.iter().filter(|one| one.wanted()).count() < AHEAD {
            let last = self.under_way.back().map_or(shown, |last| last.time);
            let done = now + self.until_done();
            let Some(mut next) = stretch.after(last) else { return };
            if done - next.0 > LATE.max(stretch.frame * 1.01) {
                next = match stretch.after(last.max(done - stretch.frame / 2.0)) {
                    Some(later) => later,
                    // The last one there is, rather than none at the end.
                    None if self.under_way.is_empty() => stretch.moments.last().expect("one shows"),
                    None => return,
                };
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
        let (ready, over) = self.ready.as_ref().map_or((0, true), |ready| (ready.len(), ready.is_disconnected()));
        if ready == 0 && over {
            return Next::Take(0);
        }
        // Nothing was worth asking for at the time: now there is.
        if self.under_way.is_empty() {
            return Next::Wait;
        }
        let now = stretch.shows().0;
        let good = |one: &UnderWay| one.wanted() && stretch.get(one.time) == Some(&one.moment);
        let due = |one: &UnderWay| one.time <= now && good(one);
        // The next one, though a little late: leaving it out would be seen.
        let next = self.under_way.iter().position(|one| due(one) && now - one.time <= TOO_LATE);
        if let Some(skip) = next.filter(|next| *next < ready) {
            return Next::Take(skip);
        }
        // However late, it is newer than what shows now.
        if let Some(late) = self.under_way.iter().take(ready).rposition(due) {
            return Next::Take(late);
        }
        let Some(first) = self.under_way.iter().position(due) else {
            return if self.under_way.iter().any(good) { Next::Wait } else { Next::None };
        };
        let comes = self.under_way.iter().any(|one| one.time > now && good(one));
        if next == Some(first) || !comes {
            return Next::Take(first);
        }
        // Too late, but it is the first to be done: it shows then. Those
        // after it that are too late as well would only hold up the rest.
        let rest = next.unwrap_or(self.under_way.len());
        for one in self.under_way.iter().take(rest).skip(first + 1).filter(|one| due(one)) {
            one.fate.leave_out_unless_begun();
        }
        Next::Wait
    }

    /// Waits for the one `skip` after the next, and its place. `None` when a
    /// step crashed.
    pub fn take(&mut self, skip: usize) -> Option<(f64, Ready)> {
        for one in self.under_way.iter().take(skip) {
            one.fate.leave_out();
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

    /// How long the slowest step takes, in seconds.
    #[cfg(test)]
    pub fn takes(&self) -> f64 {
        self.took.iter().filter_map(Took::get).fold(0.0, f64::max)
    }

    /// Waits until as many are done as there is room for.
    #[cfg(test)]
    pub fn let_it_finish(&self) {
        let Some(ready) = &self.ready else { return };
        let since = Instant::now();
        while ready.len() < self.under_way.len().min(WAITING) {
            assert!(since.elapsed().as_secs() < 60, "stuck");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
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
    use std::time::Duration;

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
        // Quick enough for every one of them.
        let (mut ahead, mut serial) = (Decoders::new(SIZE, true).said_to_take(0.0), Decoders::new(SIZE, true));
        // Past the end of the clips, where only the photo goes on.
        let (mut time, mut shown) = (0.0, 0);
        while time < track.duration().min(2.0) {
            let stretch = Stretch { frame: 0.0, ..Stretch::around(&track, time, track.duration()).unwrap() };
            assert!(ahead.play(&stretch) == alone(&mut serial, stretch.now()), "at {time}");
            // Asked for again, as a screen quicker than the video does.
            assert!(ahead.play(&stretch) == alone(&mut serial, stretch.now()), "at {time} again");
            assert_eq!(ahead.pulse().is_some(), shown > 0, "at {time}");
            let Some(next) = stretch.after(stretch.shows().0) else { break };
            (time, shown) = (next.0, shown + 1);
        }
        assert!(shown > 45, "{shown}");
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
            decoders.just_asked();
            decoders.play(&around(&track, frame - 1));
            decoders.just_asked();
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
        // Each takes one and a half frames' time.
        let mut decoders = Decoders::new(SIZE, true).said_to_take(1.5 / track.frame_rate());
        let (mut last, mut different) = (-1, 0);
        for frame in (0..13).map(|n| n * 3 / 2) {
            let stretch = around(&track, frame);
            decoders.play(&stretch);
            // It is only said to be slow: how quick this computer is, or how
            // busy, must not matter.
            decoders.let_it_finish();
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
        let path = std::env::temp_dir().join(format!("gume-ahead-{}-{name}.mp4", std::process::id()));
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
    fn by_the_clock(track: &VideoTrack, pause: Duration) -> (Vec<f64>, usize, f64) {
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
        (late, begun, decoders.takes())
    }

    /// At the edge of what can be kept up with, so other tests beside it would
    /// be measured too: `cargo test -p gume-editor a_very_slow -- --ignored`.
    #[test]
    #[ignore = "goes by the clock: needs the computer to itself"]
    fn a_very_slow_device_does_not_start_over() {
        let video = flat("very-slow", 30, 120);
        let (track, _) = one(&video);
        // Finding the people alone takes two, four and eight frames' time,
        // and what this computer needs besides.
        for pause in [60, 130, 260] {
            let (mut late, begun, each) = by_the_clock(&track, Duration::from_millis(pause));
            assert_eq!(begun, 1, "{pause} ms");
            let shown = late.len();
            assert!(shown as f64 > track.duration() / each * 0.6, "{shown} of {each} s each: {late:.2?}");
            // The first few are drawn one by one, until the work goes ahead.
            let late = &mut late[3..];
            late.sort_by(f64::total_cmp);
            assert!(late[late.len() * 9 / 10] < 2.0 * each + LATE, "{late:.2?} at {each} s each");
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
