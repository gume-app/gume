//! Undo and redo, by snapshots of the edit. A snapshot is the tracks
//! (clips, transitions, captions, texts); a project is small, so copying
//! it before each change is cheap and can't miss a field.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::captions::CaptionTrack;
use crate::video_track::VideoTrack;

const LIMIT: usize = 200;
/// Edits with the same key this close together undo as one step (typing).
const COALESCE: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug)]
pub struct EditState {
    pub captions: CaptionTrack,
    pub texts: CaptionTrack,
    pub video: VideoTrack,
}

impl EditState {
    /// Same edit, ignoring what is selected.
    pub fn same_content(&self, other: &Self) -> bool {
        self.captions.content_eq(&other.captions)
            && self.texts.content_eq(&other.texts)
            && self.video.content_eq(&other.video)
    }
}

/// One step back, or forward again.
struct Step {
    state: EditState,
    /// The group whose step it is, if any.
    group: Option<String>,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    last: Option<(String, Instant)>,
    /// Groups that were undone and can't be redone anymore.
    taken_back: HashSet<String>,
}

impl History {
    /// Remembers the state from before an edit.
    pub fn record(&mut self, before: EditState) {
        self.last = None;
        self.push(before, None);
    }

    /// Like `record`, but repeated edits with the same key in quick
    /// succession (keystrokes in one field) become one step.
    pub fn record_coalesced(&mut self, key: String, before: EditState) {
        let now = Instant::now();
        let same = self
            .last
            .as_ref()
            .is_some_and(|(last, at)| *last == key && now.duration_since(*at) < COALESCE);
        if !same {
            self.push(before, None);
        }
        self.last = Some((key, now));
    }

    /// Like `record`, but all edits of a group (one request to an assistant)
    /// are one step, however long they take, until someone else's edit comes
    /// between them. False if the group was undone: it was taken back, so
    /// the edit must not be made.
    #[must_use]
    pub fn record_group(&mut self, key: &str, before: EditState) -> bool {
        let is_ours = |step: &Step| step.group.as_deref() == Some(key);
        if self.taken_back.contains(key) || self.redo.iter().any(is_ours) {
            return false;
        }
        self.last = None;
        self.drop_redo();
        // Steps that changed nothing, like clicks, don't come between.
        while self.undo.last().is_some_and(|last| !is_ours(last) && last.state.same_content(&before)) {
            self.undo.pop();
        }
        if !self.undo.last().is_some_and(is_ours) {
            self.push(before, Some(key.to_string()));
        }
        true
    }

    fn push(&mut self, before: EditState, group: Option<String>) {
        self.drop_redo();
        // Nothing changed since the last snapshot: keep one, for this edit.
        if let Some(last) = self.undo.last_mut().filter(|last| last.state.same_content(&before)) {
            last.group = group;
            return;
        }
        self.undo.push(Step { state: before, group });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }

    /// What was undone stays undone.
    fn drop_redo(&mut self) {
        self.taken_back.extend(self.redo.drain(..).filter_map(|step| step.group));
    }

    /// The state to go back to, skipping snapshots that match `current`
    /// (an edit that started but changed nothing, like a click on a clip).
    pub fn undo(&mut self, current: EditState) -> Option<EditState> {
        self.last = None;
        while let Some(previous) = self.undo.pop() {
            if !previous.state.same_content(&current) {
                self.redo.push(Step { state: current, group: previous.group });
                return Some(previous.state);
            }
        }
        None
    }

    pub fn redo(&mut self, current: EditState) -> Option<EditState> {
        self.last = None;
        let next = self.redo.pop()?;
        self.undo.push(Step { state: current, group: next.group });
        Some(next.state)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::SelectMode;

    fn state(captions: &CaptionTrack) -> EditState {
        EditState {
            captions: captions.clone(),
            texts: CaptionTrack::default(),
            video: VideoTrack::default(),
        }
    }

    #[test]
    fn undo_and_redo_walk_the_edits() {
        let mut history = History::default();
        let mut captions = CaptionTrack::demo();
        let original = captions.clone();

        history.record(state(&captions));
        captions.select(0, SelectMode::Replace);
        captions.delete_selected();
        let after_delete = captions.clone();

        history.record(state(&captions));
        captions.add_caption(30.0);

        let back = history.undo(state(&captions)).unwrap();
        assert!(back.captions.content_eq(&after_delete));
        let back = history.undo(back).unwrap();
        assert!(back.captions.content_eq(&original));
        assert!(history.undo(back.clone()).is_none());

        let forward = history.redo(back).unwrap();
        assert!(forward.captions.content_eq(&after_delete));
    }

    #[test]
    fn selection_alone_is_not_an_edit() {
        let mut history = History::default();
        let mut captions = CaptionTrack::demo();
        history.record(state(&captions));
        captions.select(2, SelectMode::Replace);
        assert!(history.undo(state(&captions)).is_none());
    }

    #[test]
    fn typing_undoes_as_one_step() {
        let mut history = History::default();
        let mut captions = CaptionTrack::demo();
        let original = captions.clone();
        for text in ["H", "He", "Hey"] {
            history.record_coalesced("text-0".into(), state(&captions));
            captions.set_text(0, text.into());
        }
        let back = history.undo(state(&captions)).unwrap();
        assert!(back.captions.content_eq(&original));
        assert!(!history.can_undo());
    }

    /// The project as an assistant and a person take turns at it.
    struct Session {
        history: History,
        captions: CaptionTrack,
    }

    impl Session {
        fn new() -> Self {
            Self { history: History::default(), captions: CaptionTrack::demo() }
        }

        fn asks(&mut self, request: &str, text: &str) -> bool {
            let allowed = self.history.record_group(request, state(&self.captions));
            if allowed {
                self.captions.set_text(0, text.into());
            }
            allowed
        }

        fn types(&mut self, text: &str) {
            self.history.record(state(&self.captions));
            self.captions.set_text(0, text.into());
        }

        fn clicks(&mut self) {
            self.history.record(state(&self.captions));
            self.captions.select(1, SelectMode::Toggle);
        }

        fn undo(&mut self) -> &str {
            if let Some(back) = self.history.undo(state(&self.captions)) {
                self.captions = back.captions;
            }
            self.text()
        }

        fn redo(&mut self) -> &str {
            if let Some(next) = self.history.redo(state(&self.captions)) {
                self.captions = next.captions;
            }
            self.text()
        }

        fn text(&self) -> &str {
            &self.captions.captions()[0].text
        }
    }

    #[test]
    fn a_request_undoes_as_one_step() {
        let mut session = Session::new();
        session.types("mine");
        for text in ["cut", "styled"] {
            assert!(session.asks("a", text));
            // No time limit, and clicks don't matter.
            assert!(session.history.last.is_none());
            session.clicks();
            session.clicks();
        }
        assert!(session.asks("a", "late captions"));
        assert_eq!(session.undo(), "mine");
        assert_eq!(session.redo(), "late captions");
        // Back in place, it goes on as the same step.
        assert!(session.asks("a", "more"));
        assert_eq!(session.undo(), "mine");
        assert_eq!(session.undo(), "Welcome to OpenCut.");
    }

    #[test]
    fn a_persons_edit_is_never_undone_with_a_request() {
        let mut session = Session::new();
        assert!(session.asks("a", "cut"));
        session.types("mine");
        assert!(session.asks("a", "late captions"));
        assert_eq!(session.undo(), "mine");
        assert_eq!(session.undo(), "cut");
        assert_eq!(session.undo(), "Welcome to OpenCut.");

        // Not even when the request had changed nothing before it.
        let mut session = Session::new();
        assert!(session.asks("a", "Welcome to OpenCut."));
        session.types("mine");
        assert!(session.asks("a", "late captions"));
        assert_eq!(session.undo(), "mine");

        // Nor typing that goes on after it.
        let mut session = Session::new();
        session.history.record_coalesced("text".into(), state(&session.captions));
        session.captions.set_text(0, "typed".into());
        assert!(session.asks("a", "cut"));
        session.history.record_coalesced("text".into(), state(&session.captions));
        session.captions.set_text(0, "typed on".into());
        assert_eq!(session.undo(), "cut");
        // Theirs undone, the request is the latest again.
        assert!(session.asks("a", "more"));
        assert_eq!(session.undo(), "typed");
    }

    #[test]
    fn an_undone_request_stays_undone() {
        let mut session = Session::new();
        session.types("mine");
        assert!(session.asks("a", "cut"));
        assert_eq!(session.undo(), "mine");
        assert!(!session.asks("a", "late captions"));
        assert_eq!(session.text(), "mine");
        assert_eq!(session.redo(), "cut");
        // Other work on top doesn't bring it back, a click neither.
        session.undo();
        session.clicks();
        assert!(!session.asks("a", "late captions"));
        assert!(session.asks("b", "other"));
        session.types("mine again");
        assert!(!session.asks("a", "late captions"));
        assert_eq!(session.text(), "mine again");
    }

    /// Finding nothing to do is no edit: undoing one's own work afterwards
    /// says nothing about the request.
    #[test]
    fn a_request_that_changed_nothing_isnt_undone() {
        let mut session = Session::new();
        assert!(session.asks("a", "cut"));
        session.types("mine");
        assert!(session.asks("a", "mine"));
        assert_eq!(session.undo(), "cut");
        assert!(session.asks("a", "late captions"));
        assert_eq!(session.undo(), "Welcome to OpenCut.");
        assert!(!session.asks("a", "more"));

        let mut session = Session::new();
        session.types("mine");
        assert!(session.asks("a", "mine"));
        session.undo();
        assert_eq!(session.redo(), "mine");
        assert!(session.asks("a", "cut"));
        assert_eq!(session.undo(), "mine");
    }

    #[test]
    fn a_request_that_changed_nothing_last_can_still_be_undone() {
        let mut session = Session::new();
        assert!(session.asks("a", "cut"));
        session.types("mine");
        assert!(session.asks("a", "mine"));
        session.clicks();
        assert_eq!(session.undo(), "cut");
        assert_eq!(session.undo(), "Welcome to OpenCut.");
        assert!(!session.asks("a", "late captions"));
    }

    #[test]
    fn requests_keep_their_own_steps() {
        let mut session = Session::new();
        assert!(session.asks("a", "one") && session.asks("b", "two") && session.asks("b", "three"));
        assert_eq!(session.undo(), "one");
        assert!(!session.asks("b", "four"));
        assert!(session.asks("a", "five"));
        assert_eq!(session.undo(), "Welcome to OpenCut.");
    }

    #[test]
    fn a_full_history_doesnt_mix_steps_up() {
        // Where the request falls at the limit, and what it is after it.
        for earlier in [LIMIT - 2, LIMIT - 1, LIMIT, LIMIT + 5] {
            let mut session = Session::new();
            for step in 0..earlier {
                session.types(&format!("mine {step}"));
            }
            let before = session.text().to_string();
            assert!(session.asks("a", "cut") && session.asks("a", "styled"));
            session.types("after");
            assert!(session.asks("a", "late captions"));
            assert_eq!(session.history.undo.len(), LIMIT.min(earlier + 3));
            assert_eq!(session.undo(), "after");
            assert_eq!(session.undo(), "styled");
            assert_eq!(session.undo(), before);
        }
        // So far back that its own step is gone.
        let mut session = Session::new();
        assert!(session.asks("a", "cut"));
        for step in 0..LIMIT {
            session.types(&format!("mine {step}"));
        }
        let before = session.text().to_string();
        assert!(session.asks("a", "late captions"));
        assert_eq!(session.undo(), before);
    }
}
