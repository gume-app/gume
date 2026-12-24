//! How a clip looks: at the playhead, where keyframes may say otherwise
//! than the clip itself, with effects, animations and what is behind it.
//!
//! In all of these `new_step` starts an undo step: pass what a slider's
//! `on_change` gives as its second argument, and true for a plain click.

use super::*;
use crate::keyframes::{Easing, Property};
use editor::effects::{Effect, EffectKind};
use editor::look::{Filter, FilterKind};

impl Project {
    /// The playhead as seconds into a clip, held at its ends: the time
    /// keyframes are set at.
    pub(crate) fn time_in(&self, clip: ClipId) -> f64 {
        self.video.clip_time(clip, self.playhead).unwrap_or(0.0)
    }

    /// The look of a clip at the playhead, keyframes included.
    pub(crate) fn look_now(&self, clip: ClipId) -> Option<Look> {
        self.video.look_at(clip, self.time_in(clip))
    }

    /// Changes a clip's look at the playhead; what has keyframes gets one.
    pub(crate) fn edit_look(
        &mut self,
        clip: ClipId,
        new_step: bool,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Look),
    ) {
        self.edit_look_of(&[clip], new_step, cx, change);
    }

    /// `edit_look` for a clip and everything selected with it.
    pub(crate) fn edit_looks(
        &mut self,
        clip: ClipId,
        new_step: bool,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Look),
    ) {
        self.edit_look_of(&self.with_selection(clip), new_step, cx, change);
    }

    fn edit_look_of(&mut self, clips: &[ClipId], new_step: bool, cx: &mut Context<Self>, change: impl Fn(&mut Look)) {
        if clips.len() == 1 && self.is_blocked(clips[0], cx) {
            return;
        }
        if new_step {
            self.checkpoint();
        }
        self.change_looks(clips, change);
        cx.notify();
    }

    pub(super) fn change_looks(&mut self, clips: &[ClipId], change: impl Fn(&mut Look)) {
        for clip in clips {
            let at = self.time_in(*clip);
            if let Some(mut look) = self.video.look_at(*clip, at) {
                change(&mut look);
                self.video.set_look_at(*clip, look, at);
            }
        }
    }

    /// A ready-made look on a clip (and those selected with it), keeping
    /// the strength it had; `None` takes it off.
    pub(crate) fn set_filter(&mut self, clip: ClipId, kind: Option<FilterKind>, cx: &mut Context<Self>) {
        self.edit_looks(clip, true, cx, |look| {
            let strength = look.filter.map_or(1.0, |filter| filter.strength);
            look.filter = kind.map(|kind| Filter { kind, strength });
        });
    }

    /// The clip a filter or effect picked in the browser goes on: the
    /// selected one if it has a picture, or the main clip at the playhead.
    pub(crate) fn picture_target(&self) -> Option<ClipId> {
        let picture = |id: &ClipId| {
            let media = self.clip_media(*id).and_then(|media| self.video.asset(media));
            media.is_some_and(|asset| asset.info.video.is_some())
                && self.video.lane_clip(*id).is_none_or(|(lane, _)| lane.kind == LaneKind::Video)
        };
        let under = || self.video.clip_at(self.playhead).map(|placed| placed.clip.id);
        self.video.selected().filter(picture).or_else(|| under().filter(picture))
    }

    /// The media any clip is cut from.
    pub(crate) fn clip_media(&self, clip: ClipId) -> Option<MediaId> {
        match self.video.lane_clip(clip) {
            Some((_, clip)) => Some(clip.media),
            None => self.video.placed().find(|placed| placed.clip.id == clip).map(|placed| placed.clip.media),
        }
    }

    // --- Effects and animations -----------------------------------------

    /// Replaces a clip's effects, first laid on first.
    pub(crate) fn set_effects(
        &mut self,
        clip: ClipId,
        effects: Vec<Effect>,
        new_step: bool,
        cx: &mut Context<Self>,
    ) {
        if self.is_blocked(clip, cx) {
            return;
        }
        if new_step {
            self.checkpoint();
        }
        self.video.set_effects(clip, effects);
        cx.notify();
    }

    /// Lays one more effect on top; a kind it has already is left alone.
    pub(crate) fn add_effect(&mut self, clip: ClipId, kind: EffectKind, cx: &mut Context<Self>) {
        let mut effects = self.video.effects(clip).to_vec();
        if effects.iter().any(|effect| effect.kind == kind) {
            return self.say("This clip has that effect already", cx);
        }
        effects.push(Effect::new(kind));
        self.set_effects(clip, effects, true, cx);
    }

    pub(crate) fn background_to_all(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.video.background_to_all(clip));
        self.say("Background applied to every clip", cx);
    }

    // --- Keyframes ------------------------------------------------------

    /// Whether there is a keyframe of `property` at the playhead: a filled
    /// diamond.
    pub(crate) fn keyframe_here(&self, clip: ClipId, property: Property) -> bool {
        self.video.has_keyframe_at(clip, property, self.time_in(clip))
    }

    /// Whether `property` has keyframes at all.
    pub(crate) fn is_keyframed(&self, clip: ClipId, property: Property) -> bool {
        self.video.keyframes(clip).is_some_and(|keyframes| keyframes.has(property))
    }

    /// The diamond button: adds a keyframe at the playhead, or removes the
    /// one there.
    pub(crate) fn toggle_keyframe(&mut self, clip: ClipId, property: Property, cx: &mut Context<Self>) {
        if self.is_blocked(clip, cx) {
            return;
        }
        let at = self.time_in(clip);
        self.edit(cx, |project| {
            if project.video.has_keyframe_at(clip, property, at) {
                project.video.remove_keyframe(clip, property, at);
            } else {
                project.video.add_keyframe(clip, property, at);
            }
        });
    }

    /// Pins place, size, turn and opacity at the playhead all together.
    pub(crate) fn add_all_keyframes(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        if self.is_blocked(clip, cx) {
            return;
        }
        let at = self.time_in(clip);
        self.edit(cx, |project| {
            for property in [Property::Zoom, Property::Offset, Property::Rotation, Property::Opacity] {
                project.video.add_keyframe(clip, property, at);
            }
        });
    }

    /// Deletes a clip's keyframes of every property at one moment.
    pub(crate) fn delete_keyframes_at(&mut self, clip: ClipId, at: f64, cx: &mut Context<Self>) {
        self.edit(cx, |project| {
            for property in Property::ALL {
                project.video.remove_keyframe(clip, property, at);
            }
        });
    }

    /// Moves a clip's keyframes at `from`, of every property, to `to`, live
    /// while dragging: call `checkpoint` when the drag begins.
    pub(crate) fn move_keyframes(&mut self, clip: ClipId, from: f64, to: f64, cx: &mut Context<Self>) {
        for property in Property::ALL {
            if self.video.has_keyframe_at(clip, property, from) {
                self.video.move_keyframe(clip, property, from, to);
            }
        }
        if self.ui.keyframe == Some((clip, from)) {
            self.ui.keyframe = Some((clip, to));
        }
        self.replay_soon(cx);
    }

    /// The way from the keyframes at `at` to the next ones, of every
    /// property there.
    pub(crate) fn set_easing(&mut self, clip: ClipId, at: f64, easing: Easing, cx: &mut Context<Self>) {
        self.edit(cx, |project| {
            for property in Property::ALL {
                project.video.set_keyframe_easing(clip, property, at, easing);
            }
        });
    }

    /// The easing of the first keyframe found at `at`.
    pub(crate) fn easing_at(&self, clip: ClipId, at: f64) -> Option<Easing> {
        let keyframes = self.video.keyframes(clip)?;
        let mut times = Property::ALL.into_iter().flat_map(|property| keyframes.times(property));
        times.find(|(time, _)| (time - at).abs() < editor::keyframes::SAME_TIME).map(|(_, easing)| easing)
    }

    /// Jumps to the next or previous keyframe of a clip (`None`: of any
    /// property).
    pub(crate) fn seek_keyframe(
        &mut self,
        clip: ClipId,
        property: Option<Property>,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let at = self.time_in(clip);
        let found = if forward {
            self.video.next_keyframe(clip, property, at)
        } else {
            self.video.previous_keyframe(clip, property, at)
        };
        if let (Some(found), Some((start, _))) = (found, self.video.clip_span(clip)) {
            self.seek(start + found, cx);
        }
    }

    /// Picks a keyframe on the timeline and moves the playhead to it.
    pub(crate) fn select_keyframe(&mut self, clip: ClipId, at: f64, cx: &mut Context<Self>) {
        self.select_clip(clip, cx);
        self.ui.keyframe = Some((clip, at));
        if let Some((start, _)) = self.video.clip_span(clip) {
            self.seek(start + at, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::with_clip;
    use super::*;

    #[test]
    fn a_look_changes_where_the_playhead_is() {
        let mut project = with_clip("a.mp4");
        let clip = project.video.selected().unwrap();
        project.video.add_keyframe(clip, Property::Zoom, 0.0);
        project.playhead = 10.0;
        project.change_looks(&[clip], |look| (look.zoom, look.opacity) = (2.0, 0.5));
        assert!(project.keyframe_here(clip, Property::Zoom));
        assert!(project.is_keyframed(clip, Property::Zoom) && !project.is_keyframed(clip, Property::Opacity));
        assert_eq!(project.easing_at(clip, 10.0), Some(Easing::Linear));
        assert_eq!(project.easing_at(clip, 5.0), None);
        project.playhead = 5.0;
        let look = project.look_now(clip).unwrap();
        assert_eq!((look.zoom, look.opacity), (1.5, 0.5));
    }

    #[test]
    fn effects_go_on_a_picture() {
        let mut project = with_clip("a.mp4");
        let main = project.video.selected().unwrap();
        let media = project.video.media()[0].id;
        let song = project.video.add_to_lane(LaneKind::Audio, media, 0.0);
        assert_eq!(project.video.selected(), song);
        assert_eq!(project.picture_target(), Some(main));
        let over = project.video.add_to_lane(LaneKind::Video, media, 0.0);
        assert_eq!(project.picture_target(), over);
        project.video.select(None);
        project.playhead = 100.0;
        assert_eq!(project.picture_target(), None);
    }
}
