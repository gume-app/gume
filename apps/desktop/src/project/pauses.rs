//! Cutting the pauses out of what is said: finding them away from the UI
//! thread, showing them before anything is cut, and taking them out of every
//! track at once.

use super::*;
use editor::pauses::{NoPauses, PauseOptions, find_pauses};

/// The settings the engine and the assistant's tools take.
pub(crate) const SHORTEST_PAUSE: (f64, f64) = (0.3, 5.0);
pub(crate) const KEEP_OF_PAUSE: (f64, f64) = (0.0, 1.0);

/// All that pauses are looked for in, copied so it can be done elsewhere.
pub(super) struct Listening {
    pub video: VideoTrack,
    pub peaks: HashMap<MediaId, Arc<Vec<f32>>>,
    pub music: Vec<LaneId>,
    pub options: PauseOptions,
}

impl Listening {
    pub(super) fn find(&self) -> Result<Vec<(f64, f64)>, NoPauses> {
        let peaks = |id| self.peaks.get(&id).map(|peaks| peaks.as_slice());
        find_pauses(&self.video, peaks, &self.music, self.options)
    }

    /// Every clip where someone may speak: its media, when it starts and
    /// what is heard of it.
    fn voices(&self) -> Vec<(MediaId, f64, crate::video_track::Heard)> {
        let main = self.video.placed().map(|placed| (placed.clip.id, placed.clip.media, placed.start));
        let lanes = self.video.lanes().iter().filter(|lane| !lane.duck && !self.music.contains(&lane.id));
        let lanes = lanes.flat_map(|lane| lane.clips.iter().map(|clip| (clip.id, clip.media, clip.start)));
        main.chain(lanes).filter_map(|(id, media, start)| Some((media, start, self.video.heard(id)?))).collect()
    }

    /// When what is heard here at `time` is heard in `other`.
    fn times_in(&self, other: &Self, time: f64) -> Vec<f64> {
        if self.video.content_eq(&other.video) {
            return vec![time];
        }
        let here = self.voices().into_iter();
        let heard: Vec<_> = here.filter_map(|(id, start, heard)| Some((id, heard.media_time(time - start)?))).collect();
        let there = other.voices().into_iter();
        there
            .flat_map(|(id, start, now)| {
                let same = heard.iter().filter(move |(media, _)| *media == id);
                same.filter_map(move |(_, at)| now.clip_time(*at).map(|into| start + into)).collect::<Vec<_>>()
            })
            .collect()
    }
}

/// A pause found, in timeline seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pause {
    pub from: f64,
    pub to: f64,
    /// The person wants this one left in.
    pub kept: bool,
}

/// Cutting pauses, as far as the person got with it.
#[derive(Default)]
pub(crate) struct Pauses {
    open: bool,
    options: PauseOptions,
    /// Tracks the person said are music; ducked ones are without saying.
    music: Vec<LaneId>,
    /// One search at a time; the next begins when it is back.
    looking: bool,
    answer: Option<Answer>,
}

struct Answer {
    asked: Arc<Listening>,
    found: Result<Vec<Pause>, NoPauses>,
    /// A track that can't be cut along with the rest.
    locked: Option<TrackId>,
    /// It is about the timeline as it is now.
    fresh: bool,
}

/// What to say about the pauses, and whether they can be cut.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PauseReport {
    pub words: String,
    /// How many would go.
    pub cuts: usize,
    pub ready: bool,
}

/// "38.2 s", "2 min 5 s".
pub(super) fn spoken(seconds: f64) -> String {
    if seconds < 59.95 {
        return format!("{seconds:.1} s");
    }
    let whole = seconds.round() as u64;
    format!("{} min {} s", whole / 60, whole % 60)
}

/// The name of a media item's file, short enough for a sentence.
fn short_name(video: &VideoTrack, media: MediaId) -> String {
    let name = video.asset(media).map_or("a file", |asset| asset.name.as_str());
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    if name.chars().count() <= 40 {
        return name.to_string();
    }
    let end: Vec<char> = name.chars().rev().take(12).collect();
    format!("{}…{}", name.chars().take(26).collect::<String>(), end.iter().rev().collect::<String>())
}

/// Why there are no pauses to cut. `lost` are the files that aren't found,
/// `unheard` those whose sound can't be read: waiting won't bring those.
pub(super) fn why_none(video: &VideoTrack, why: NoPauses, lost: &[MediaId], unheard: &HashSet<MediaId>) -> String {
    match why {
        NoPauses::NotReady(media) => {
            let name = short_name(video, media);
            if lost.contains(&media) {
                format!("“{name}” wasn't found. Locate it in Media, or turn its volume down to 0 to leave it out.")
            } else if unheard.contains(&media) {
                format!("The sound of “{name}” can't be read. Turn its volume down to 0 to leave it out.")
            } else {
                format!("Reading the sound of “{name}”…")
            }
        }
        NoPauses::NoSound => "Nobody is heard speaking here: only music, or nothing at all.".into(),
        NoPauses::Unclear => "The voice can't be told from the sound behind it.".into(),
    }
}

pub(super) fn why_locked(video: &VideoTrack, track: TrackId) -> String {
    let name = clips::track_name(video, track);
    format!("The track “{name}” is locked, and has to be cut along with the rest. Unlock it first.")
}

/// Where what was at `time` is once `ranges` are gone.
pub(super) fn moved(time: f64, ranges: &[(f64, f64)]) -> f64 {
    let mut ranges = ranges.to_vec();
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut gone, mut past) = (0.0, 0.0f64);
    for (from, to) in ranges {
        let (from, to) = (from.max(past), to.min(time));
        if from < to {
            gone += to - from;
            past = to;
        }
    }
    time - gone
}

impl Pauses {
    fn ranges(&self) -> Vec<(f64, f64)> {
        let found = self.answer.iter().filter_map(|answer| answer.found.as_ref().ok()).flatten();
        found.filter(|pause| !pause.kept).map(|pause| (pause.from, pause.to)).collect()
    }

    /// Takes the answer to `asked` in. Those the person kept stay so, also
    /// when the timeline changed meanwhile.
    fn settle(&mut self, asked: Arc<Listening>, found: Result<Vec<(f64, f64)>, NoPauses>) {
        let before = self.answer.take();
        let kept: Vec<f64> = before
            .iter()
            .filter_map(|before| Some((before, before.found.as_ref().ok()?)))
            .flat_map(|(before, found)| found.iter().filter(|pause| pause.kept).map(move |pause| (before, pause)))
            .flat_map(|(before, pause)| before.asked.times_in(&asked, (pause.from + pause.to) / 2.0))
            .collect();
        let pause = |(from, to): (f64, f64)| Pause { from, to, kept: kept.iter().any(|at| (from..=to).contains(at)) };
        let found = found.map(|found| found.into_iter().map(pause).collect());
        self.answer = Some(Answer { asked, found, locked: None, fresh: true });
        self.find_locked();
    }

    fn find_locked(&mut self) {
        let ranges = self.ranges();
        if let Some(answer) = &mut self.answer {
            let (captions, texts) = (CaptionTrack::default(), CaptionTrack::default());
            let mut state = EditState { captions, texts, video: answer.asked.video.clone() };
            answer.locked = state.remove_ranges(&ranges, &answer.asked.music).err();
        }
    }
}

impl Project {
    pub(crate) fn pauses_open(&self) -> bool {
        self.pauses.open
    }

    /// Opens or closes the pauses, over the timeline.
    pub(crate) fn toggle_pauses(&mut self, cx: &mut Context<Self>) {
        self.pauses.open = !self.pauses.open;
        self.pauses.answer = None;
        self.refresh_pauses(cx);
        cx.notify();
    }

    pub(crate) fn pause_options(&self) -> PauseOptions {
        self.pauses.options
    }

    pub(crate) fn set_pause_options(&mut self, options: PauseOptions, cx: &mut Context<Self>) {
        self.pauses.options = PauseOptions {
            shortest: options.shortest.clamp(SHORTEST_PAUSE.0, SHORTEST_PAUSE.1),
            keep: options.keep.clamp(KEEP_OF_PAUSE.0, KEEP_OF_PAUSE.1),
        };
        self.refresh_pauses(cx);
        cx.notify();
    }

    /// The sound tracks: whether each counts as music, and whether that is
    /// because it is quieter under the others, whatever the person says here.
    pub(crate) fn music_choices(&self) -> Vec<(LaneId, String, bool, bool)> {
        let lanes = self.video.lanes().iter().filter(|lane| lane.kind == LaneKind::Audio);
        lanes
            .map(|lane| {
                let name = self.track_name(TrackId::Lane(lane.id));
                (lane.id, name, lane.duck || self.pauses.music.contains(&lane.id), lane.duck)
            })
            .collect()
    }

    pub(crate) fn toggle_music(&mut self, lane: LaneId, cx: &mut Context<Self>) {
        let music = &mut self.pauses.music;
        match music.iter().position(|id| *id == lane) {
            Some(at) => drop(music.remove(at)),
            None => music.push(lane),
        }
        self.refresh_pauses(cx);
        cx.notify();
    }

    /// The pauses to show on the timeline; none while it differs from the
    /// one they were found in.
    pub(crate) fn pauses_shown(&self) -> &[Pause] {
        let answer = self.pauses.answer.as_ref().filter(|answer| self.pauses.open && answer.fresh);
        answer.and_then(|answer| answer.found.as_deref().ok()).unwrap_or(&[])
    }

    /// Leaves a pause in, or cuts it after all.
    pub(crate) fn toggle_pause(&mut self, index: usize, cx: &mut Context<Self>) {
        let found = self.pauses.answer.as_mut().and_then(|answer| answer.found.as_mut().ok());
        if let Some(pause) = found.and_then(|found| found.get_mut(index)) {
            pause.kept = !pause.kept;
            self.pauses.find_locked();
            cx.notify();
        }
    }

    pub(super) fn listening(&self, music: Vec<LaneId>, options: PauseOptions) -> Listening {
        Listening { video: self.video.clone(), peaks: self.waveforms.clone(), music, options }
    }

    /// Whether what was found is still what would be found now.
    fn pauses_current(&self) -> bool {
        let Pauses { answer, options, music, .. } = &self.pauses;
        answer.as_ref().is_some_and(|Answer { asked, found, .. }| {
            let waited = matches!(found, Err(NoPauses::NotReady(media)) if self.waveforms.contains_key(media));
            !waited && asked.options == *options && asked.music == *music && asked.video.content_eq(&self.video)
        })
    }

    /// Looks for the pauses again if anything they depend on changed. The
    /// timeline calls it on every change; closed, it costs nothing.
    pub(crate) fn refresh_pauses(&mut self, cx: &mut Context<Self>) {
        if !self.pauses.open {
            return;
        }
        let current = self.pauses_current();
        if let Some(answer) = &mut self.pauses.answer {
            answer.fresh = current || answer.asked.video.content_eq(&self.video);
        }
        if current || std::mem::replace(&mut self.pauses.looking, true) {
            return;
        }
        let asked = Arc::new(self.listening(self.pauses.music.clone(), self.pauses.options));
        let finding = cx.background_spawn({
            let asked = asked.clone();
            async move { asked.find() }
        });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let found = finding.await;
            let _ = this.update(cx, |project, cx| {
                if project.generation != generation {
                    return;
                }
                project.pauses.looking = false;
                if project.pauses.open {
                    project.pauses.settle(asked, found);
                    project.refresh_pauses(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn pause_report(&self) -> PauseReport {
        let say = |words: String| PauseReport { words, cuts: 0, ready: false };
        let Some(answer) = self.pauses.answer.as_ref().filter(|answer| answer.fresh) else {
            return say("Looking for pauses…".into());
        };
        let found = match &answer.found {
            Ok(found) => found,
            Err(why) => {
                let mut words = why_none(&self.video, *why, &self.missing, &self.unheard);
                if *why == NoPauses::Unclear && self.music_choices().iter().any(|(.., music, _)| !music) {
                    words.push_str(" If a track is music, mark it.");
                }
                return say(words);
            }
        };
        let ranges = self.pauses.ranges();
        if found.is_empty() {
            return say(format!("No pauses of {} or longer.", spoken(answer.asked.options.shortest)));
        }
        if ranges.is_empty() {
            return say("All the pauses stay. Click one to cut it.".into());
        }
        if let Some(track) = answer.locked {
            return say(why_locked(&self.video, track));
        }
        let seconds = ranges.iter().map(|(from, to)| to - from).sum();
        let words = format!("{}, {} to cut", counted(ranges.len(), "pause"), spoken(seconds));
        PauseReport { words, cuts: ranges.len(), ready: self.pauses_current() }
    }

    /// Takes the pauses out of every track, in one undo step.
    pub(crate) fn cut_pauses(&mut self, cx: &mut Context<Self>) {
        match self.take_pauses_out() {
            Ok(done) => {
                self.edited(cx);
                self.say(done, cx);
            }
            Err(why) => self.say(why, cx),
        }
    }

    fn take_pauses_out(&mut self) -> Result<String, String> {
        if let Some(why) = self.cuts_must_wait() {
            return Err(why.into());
        }
        let ranges = self.pauses.ranges();
        if !self.pauses_current() || ranges.is_empty() {
            return Err("The timeline just changed: look at the pauses again".into());
        }
        let mut state = self.snapshot();
        let gone = state.remove_ranges(&ranges, &self.pauses.music).map_err(|track| why_locked(&self.video, track))?;
        self.checkpoint();
        EditState { captions: self.captions, texts: self.texts, video: self.video } = state;
        self.follow_cuts(&ranges);
        (self.pauses.open, self.pauses.answer) = (false, None);
        Ok(format!("Cut {}, {} shorter (Cmd/Ctrl+Z to undo)", counted(ranges.len(), "pause"), spoken(gone)))
    }

    /// Why time can't be taken out right now: what is being recorded or
    /// written down would land in the wrong place.
    pub(super) fn cuts_must_wait(&self) -> Option<&'static str> {
        if self.recording.is_some() {
            Some("Finish the voice-over first")
        } else if self.autocaption.is_some() {
            Some("Captions are being written for the timeline as it is: wait for them, or cancel them")
        } else {
            None
        }
    }

    /// Keeps the playhead and the marks for export on the same picture.
    pub(super) fn follow_cuts(&mut self, ranges: &[(f64, f64)]) {
        self.playhead = moved(self.playhead, ranges);
        for mark in [&mut self.mark_in, &mut self.mark_out] {
            *mark = mark.map(|at| moved(at, ranges));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::with_clip;

    /// A minute of talk with two pauses, 10 to 12 s and 30 to 33 s.
    fn talk() -> Project {
        let mut project = with_clip("talk.mp4");
        let quiet = |time: f64| (10.0..12.0).contains(&time) || (30.0..33.0).contains(&time);
        let loud = |n: usize| 0.1 + 0.4 * (n as f32 * 0.7).sin().abs();
        let peaks = (0..3000).map(|n| if quiet(n as f64 / 50.0) { 0.0005 } else { loud(n) }).collect();
        project.waveforms.insert(project.video.media()[0].id, Arc::new(peaks));
        project.pauses.open = true;
        project
    }

    /// What the search away from the UI thread does.
    fn look(project: &mut Project) {
        let asked = Arc::new(project.listening(project.pauses.music.clone(), project.pauses.options));
        let found = asked.find();
        project.pauses.settle(asked, found);
    }

    #[test]
    fn pauses_are_shown_then_cut_in_one_step() {
        let mut project = talk();
        assert!(!project.pause_report().ready, "still looking");
        look(&mut project);
        let report = project.pause_report();
        assert!(report.ready && report.cuts == 2 && report.words.starts_with("2 pauses, 4."), "{report:?}");
        let before = project.snapshot();
        (project.playhead, project.mark_out) = (40.0, Some(20.0));
        let said = project.take_pauses_out().unwrap();
        assert!(said.starts_with("Cut 2 pauses"), "{said}");
        let gone = 60.0 - project.duration();
        assert!((4.0..5.0).contains(&gone), "{gone}");
        assert!((project.playhead - (40.0 - gone)).abs() < 0.1, "on the same picture");
        assert!((18.0..18.6).contains(&project.mark_out.unwrap()));
        assert!(!project.pauses_open());
        let back = project.history.undo(project.snapshot()).unwrap();
        assert!(back.same_content(&before));
    }

    #[test]
    fn one_left_in_stays_in() {
        let mut project = talk();
        look(&mut project);
        project.pauses.answer.as_mut().unwrap().found.as_mut().unwrap()[0].kept = true;
        assert_eq!(project.pause_report().cuts, 1);
        // Also when the search is made anew, and the clip was moved on.
        project.pauses.options.keep = 0.1;
        look(&mut project);
        let kept = |project: &Project| project.pauses_shown().iter().map(|pause| pause.kept).collect::<Vec<_>>();
        assert_eq!(kept(&project), [true, false]);
        let mut state = project.snapshot();
        state.remove_ranges(&[(0.0, 5.0)], &[]).unwrap();
        project.video = state.video;
        look(&mut project);
        assert_eq!(kept(&project), [true, false]);
        project.take_pauses_out().unwrap();
        assert!((55.0 - project.duration() - 2.8).abs() < 0.2, "{}", project.duration());
    }

    #[test]
    fn a_timeline_that_changed_is_not_cut() {
        let mut project = talk();
        look(&mut project);
        let clip = project.video.selected().unwrap();
        project.video.set_speed(clip, 2.0);
        let now = project.snapshot();
        assert!(!project.pause_report().ready);
        assert!(project.take_pauses_out().is_err());
        assert!(now.same_content(&project.snapshot()));
        // Nor with other settings than those it was found with.
        look(&mut project);
        assert!(project.pause_report().ready);
        project.pauses.options.shortest = 2.0;
        assert!(!project.pause_report().ready);
    }

    #[test]
    fn why_not_is_said() {
        let mut project = talk();
        let media = project.video.media()[0].id;
        let peaks = project.waveforms.remove(&media).unwrap();
        look(&mut project);
        assert!(project.pause_report().words.starts_with("Reading the sound of “talk.mp4”"));
        project.unheard.insert(media);
        assert!(project.pause_report().words.contains("can't be read"));
        project.missing.push(media);
        assert!(project.pause_report().words.contains("wasn't found"));
        project.waveforms.insert(media, peaks);
        project.video.set_locked(TrackId::Main, true);
        look(&mut project);
        let report = project.pause_report();
        assert!(!report.ready && report.words.contains("“Main track” is locked"), "{report:?}");
    }

    #[test]
    fn times_move_with_what_was_cut() {
        let ranges = [(30.0, 33.0), (10.0, 12.0), (11.0, 13.0)];
        let times = [5.0, 10.0, 11.5, 13.0, 20.0, 31.0, 40.0].map(|time| moved(time, &ranges));
        assert_eq!(times, [5.0, 10.0, 10.0, 10.0, 17.0, 27.0, 34.0]);
        assert_eq!((spoken(38.24), spoken(59.97), spoken(125.0)), ("38.2 s".into(), "1 min 0 s".into(), "2 min 5 s".into()));
    }
}
