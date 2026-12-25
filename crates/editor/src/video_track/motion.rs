//! What a clip does over time: effects, animations, keyframes, playing
//! backwards, and swapping its media under all of that.

use super::*;
use crate::keyframes::{Easing, Property, SAME_TIME};

/// The settings main-track and lane clips share, to change.
pub(super) struct Settings<'a> {
    pub source_start: f64,
    pub duration: f64,
    pub speed: f64,
    pub volume: &'a mut f32,
    pub look: &'a mut Look,
    pub reversed: &'a mut bool,
    pub own_sound: &'a mut Option<OwnSound>,
    pub fade_in: &'a mut f64,
    pub fade_out: &'a mut f64,
    pub effects: &'a mut Vec<Effect>,
    pub animations: &'a mut Animations,
    pub keyframes: &'a mut Keyframes,
}

macro_rules! settings {
    ($clip:expr) => {{
        let clip = $clip;
        Settings {
            source_start: clip.source_start,
            duration: clip.duration,
            speed: clip.speed,
            volume: &mut clip.volume,
            look: &mut clip.look,
            reversed: &mut clip.reversed,
            own_sound: &mut clip.own_sound,
            fade_in: &mut clip.fade_in,
            fade_out: &mut clip.fade_out,
            effects: &mut clip.effects,
            animations: &mut clip.animations,
            keyframes: &mut clip.keyframes,
        }
    }};
}
pub(super) use settings;

impl VideoTrack {
    /// A clip's settings, unless it is locked.
    pub(super) fn settings(&mut self, id: ClipId) -> Option<Settings<'_>> {
        if self.is_locked(id) {
            return None;
        }
        if let Some((lane, index)) = self.lane_position(id) {
            return Some(settings!(&mut self.lanes[lane].clips[index]));
        }
        self.clips.iter_mut().find(|clip| clip.id == id).map(|clip| settings!(clip))
    }

    fn main_clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips.iter().find(|clip| clip.id == id)
    }

    pub fn effects(&self, id: ClipId) -> &[Effect] {
        match self.lane_clip(id) {
            Some((_, clip)) => &clip.effects,
            None => self.main_clip(id).map_or(&[], |clip| &clip.effects),
        }
    }

    /// Replaces a clip's effects; they are laid on in this order.
    pub fn set_effects(&mut self, id: ClipId, mut effects: Vec<Effect>) {
        for effect in &mut effects {
            effect.intensity = effect.intensity.clamp(0.0, 1.0);
        }
        if let Some(clip) = self.settings(id) {
            *clip.effects = effects;
        }
    }

    pub fn animations(&self, id: ClipId) -> Option<Animations> {
        match self.lane_clip(id) {
            Some((_, clip)) => Some(clip.animations),
            None => self.main_clip(id).map(|clip| clip.animations),
        }
    }

    pub fn set_animations(&mut self, id: ClipId, animations: Animations) {
        if let Some(clip) = self.settings(id) {
            *clip.animations = animations.clamped();
        }
    }

    pub fn is_reversed(&self, id: ClipId) -> bool {
        match self.lane_clip(id) {
            Some((_, clip)) => clip.reversed,
            None => self.main_clip(id).is_some_and(|clip| clip.reversed),
        }
    }

    /// Plays the same stretch of media backwards, or forwards again. Held
    /// pictures have no direction.
    pub fn set_reversed(&mut self, id: ClipId, reversed: bool) {
        if self.is_held(id) {
            return;
        }
        if let Some(clip) = self.settings(id) {
            *clip.reversed = reversed;
        }
    }

    /// What is behind a main-track clip.
    pub fn background(&self, id: ClipId) -> Option<Background> {
        self.main_clip(id).map(|clip| clip.background)
    }

    pub fn set_background(&mut self, id: ClipId, background: Background) {
        if self.main.locked {
            return;
        }
        if let Some(clip) = self.clips.iter_mut().find(|clip| clip.id == id) {
            clip.background = match background {
                Background::Blur(much) => Background::Blur(much.clamp(0.0, 1.0)),
                Background::Color(color) => Background::Color(color & 0xFF_FFFF),
                Background::Black => Background::Black,
            };
        }
    }

    /// Gives every main-track clip the background of `id`.
    pub fn background_to_all(&mut self, id: ClipId) {
        let Some(background) = self.background(id).filter(|_| !self.main.locked) else {
            return;
        };
        for clip in &mut self.clips {
            clip.background = background;
        }
    }

    /// Puts other media in a clip, keeping its place, trim, look, sound
    /// settings and transitions, but not its measured loudness. It only
    /// gets shorter if the new media is.
    /// False if the media doesn't suit the track.
    pub fn replace_media(&mut self, id: ClipId, media: MediaId) -> bool {
        let Some(info) = self.asset(media).map(|asset| asset.info.clone()) else {
            return false;
        };
        let suits = match self.lane_clip(id) {
            Some((lane, _)) if lane.kind == LaneKind::Audio => info.has_audio,
            Some(_) => info.video.is_some(),
            // The main track takes sound too, but not in place of a picture.
            None => self.main_clip(id).is_some_and(|clip| {
                info.video.is_some() || self.asset(clip.media).is_some_and(|old| old.info.video.is_none())
            }),
        };
        if !suits || self.is_locked(id) || info.duration <= 0.0 {
            return false;
        }
        if !info.has_audio || info.video.is_none() || info.still {
            self.set_picture_speed_only(id, false);
        }
        // A sound with its own place keeps it while the new file has it all.
        let fits = self.heard(id).is_none_or(|heard| heard.source_start + heard.media_length() <= info.duration + 0.01);
        // As much of the same stretch as the new media has.
        let fit = |source_start: &mut f64, duration: &mut f64, speed: f64, frozen: bool| {
            if info.still {
                *source_start = 0.0;
            } else if frozen {
                *source_start = source_start.min((info.duration - 0.05).max(0.0));
            } else {
                *duration = duration.min(info.duration / speed).max(MIN_TRIM);
                *source_start = source_start.min(info.duration - *duration * speed).max(0.0);
            }
        };
        if let Some((lane, index)) = self.lane_position(id) {
            let clip = &mut self.lanes[lane].clips[index];
            if clip.media != media {
                clip.sound = unmeasured(clip.sound);
            }
            clip.media = media;
            let before = clip.source_start;
            fit(&mut clip.source_start, &mut clip.duration, clip.speed, clip.frozen);
            clip.reversed &= !info.still;
            if !fits || clip.source_start != before {
                let length = clip.duration * clip.speed;
                clip.own_sound = clip.own_sound.map(|sound| sound.restarted(clip.source_start, length));
            }
            clip.fade_in = clip.fade_in.min(clip.duration / 2.0);
            clip.fade_out = clip.fade_out.min(clip.duration / 2.0);
        } else if let Some(clip) = self.clips.iter_mut().find(|clip| clip.id == id) {
            if clip.media != media {
                clip.sound = unmeasured(clip.sound);
            }
            clip.media = media;
            let before = clip.source_start;
            fit(&mut clip.source_start, &mut clip.duration, clip.speed, clip.frozen);
            clip.reversed &= !info.still;
            if !fits || clip.source_start != before {
                let length = clip.duration * clip.speed;
                clip.own_sound = clip.own_sound.map(|sound| sound.restarted(clip.source_start, length));
            }
            clip.fade_in = clip.fade_in.min(clip.duration / 2.0);
            clip.fade_out = clip.fade_out.min(clip.duration / 2.0);
        }
        true
    }

    /// Timeline `time` as seconds into a clip, which is how keyframes are
    /// timed; held at the clip's ends.
    pub fn clip_time(&self, id: ClipId, time: f64) -> Option<f64> {
        let (start, end) = self.clip_span(id)?;
        Some((time - start).clamp(0.0, end - start))
    }

    pub fn keyframes(&self, id: ClipId) -> Option<&Keyframes> {
        match self.lane_clip(id) {
            Some((_, clip)) => Some(&clip.keyframes),
            None => self.main_clip(id).map(|clip| &clip.keyframes),
        }
    }

    /// The look `at` seconds into the clip, as its keyframes have it.
    pub fn look_at(&self, id: ClipId, at: f64) -> Option<Look> {
        Some(self.keyframes(id)?.look_at(self.look(id)?, at))
    }

    /// Edits the look shown `at` seconds into the clip: start from
    /// `look_at` and change what you want. Properties with keyframes get
    /// one there if they changed; everything else is set for the whole
    /// clip. Keyframed rotation may go past half a turn, to spin.
    pub fn set_look_at(&mut self, id: ClipId, look: Look, at: f64) {
        let wanted = look.clamped();
        if let Some(clip) = self.settings(id) {
            let at = at.clamp(0.0, clip.duration);
            let rotation = if clip.keyframes.has(Property::Rotation) {
                look.rotation.clamp(-3600.0, 3600.0)
            } else {
                wanted.rotation
            };
            *clip.look = clip.keyframes.edit_look(*clip.look, Look { rotation, ..wanted }, at);
        }
    }

    /// The volume `at` seconds into the clip, before fades.
    pub fn volume_at(&self, id: ClipId, at: f64) -> Option<f32> {
        let own = match self.lane_clip(id) {
            Some((_, clip)) => clip.volume,
            None => self.main_clip(id)?.volume,
        };
        Some(self.keyframes(id)?.volume.value_at(at).unwrap_or(own))
    }

    /// Sets the volume: a keyframe there if it has any, or else the whole
    /// clip's.
    pub fn set_volume_at(&mut self, id: ClipId, volume: f32, at: f64) {
        let volume = volume.clamp(0.0, MAX_VOLUME);
        if let Some(clip) = self.settings(id) {
            if clip.keyframes.has(Property::Volume) {
                clip.keyframes.volume.set(at.clamp(0.0, clip.duration), volume);
            } else {
                *clip.volume = volume;
            }
        }
    }

    /// Pins a property where it is, `at` seconds into the clip.
    pub fn add_keyframe(&mut self, id: ClipId, property: Property, at: f64) {
        if let Some(clip) = self.settings(id) {
            clip.keyframes.add(property, at.clamp(0.0, clip.duration), clip.look, *clip.volume);
        }
    }

    pub fn remove_keyframe(&mut self, id: ClipId, property: Property, at: f64) -> bool {
        self.settings(id).is_some_and(|clip| clip.keyframes.remove(property, at, clip.look, clip.volume))
    }

    /// Takes all of a property's keyframes away; it stays as it is shown
    /// `at` seconds into the clip.
    pub fn clear_keyframes(&mut self, id: ClipId, property: Property, at: f64) {
        let (Some(look), Some(volume)) = (self.look_at(id, at), self.volume_at(id, at)) else {
            return;
        };
        let Some(clip) = self.settings(id) else {
            return;
        };
        let keys = clip.keyframes;
        match property {
            Property::Zoom => (keys.zoom, clip.look.zoom) = (Default::default(), look.zoom),
            Property::Offset => (keys.offset, clip.look.offset) = (Default::default(), look.offset),
            Property::Rotation => (keys.rotation, clip.look.rotation) = (Default::default(), look.rotation),
            Property::Opacity => (keys.opacity, clip.look.opacity) = (Default::default(), look.opacity),
            Property::Volume => (keys.volume, *clip.volume) = (Default::default(), volume),
        }
    }

    /// Moves a keyframe in time, over any other there.
    pub fn move_keyframe(&mut self, id: ClipId, property: Property, from: f64, to: f64) -> bool {
        self.settings(id).is_some_and(|clip| clip.keyframes.shift(property, from, to.clamp(0.0, clip.duration)))
    }

    /// How the property goes from this keyframe to the next.
    pub fn set_keyframe_easing(&mut self, id: ClipId, property: Property, at: f64, easing: Easing) -> bool {
        self.settings(id).is_some_and(|clip| clip.keyframes.set_easing(property, at, easing))
    }

    /// The times of the keyframes inside the clip, of one property or of
    /// all, in order.
    pub fn keyframe_times(&self, id: ClipId, property: Option<Property>) -> Vec<f64> {
        let (Some(keys), Some((start, end))) = (self.keyframes(id), self.clip_span(id)) else {
            return Vec::new();
        };
        let wanted = Property::ALL.into_iter().filter(|p| property.is_none_or(|only| only == *p));
        let mut times: Vec<f64> = wanted
            .flat_map(|property| keys.times(property))
            .map(|(time, _)| time)
            .filter(|time| (-1e-6..=end - start + 1e-6).contains(time))
            .collect();
        times.sort_by(f64::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < SAME_TIME);
        times
    }

    pub fn has_keyframe_at(&self, id: ClipId, property: Property, at: f64) -> bool {
        self.keyframe_times(id, Some(property)).iter().any(|time| (time - at).abs() < SAME_TIME)
    }

    pub fn next_keyframe(&self, id: ClipId, property: Option<Property>, at: f64) -> Option<f64> {
        self.keyframe_times(id, property).into_iter().find(|time| *time >= at + SAME_TIME)
    }

    pub fn previous_keyframe(&self, id: ClipId, property: Option<Property>, at: f64) -> Option<f64> {
        self.keyframe_times(id, property).into_iter().rev().find(|time| *time <= at - SAME_TIME)
    }
}

/// The same sound without the evening-out measured on other media.
fn unmeasured(sound: Sound) -> Sound {
    Sound { normalize: false, normalize_gain: 1.0, ..sound }
}

#[cfg(test)]
mod tests {
    use super::super::tracks::tests::{info, track};
    use super::*;
    use crate::animation::{Animation, AnimationKind};
    use crate::effects::EffectKind;

    fn shown(track: &VideoTrack, time: f64) -> FrameSource {
        match track.frame_plan(time) {
            FramePlan::Single(source) => source,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_reversed_clip_runs_its_stretch_backwards() {
        let (mut track, media, [a, ..]) = track();
        track.trim(a, Edge::Start, 1.0);
        track.set_speed(a, 2.0);
        track.set_reversed(a, true);
        // Media 1..4 in a second and a half.
        let times = |track: &VideoTrack| [0.0, 0.5, 1.0, 1.4].map(|t| shown(track, t).time);
        let before = times(&track);
        for (time, expected) in before.into_iter().zip([4.0, 3.0, 2.0, 1.2]) {
            assert!((time - expected).abs() < 0.006, "{before:?}");
        }
        assert!(shown(&track, 0.0).reversed && !shown(&track, 2.0).reversed);
        // A split changes nothing on screen.
        let right = track.split_at(0.6).unwrap();
        assert!(times(&track).iter().zip(before).all(|(a, b)| (a - b).abs() < 0.006));
        // The right half can still show what comes before in the media.
        track.trim(right, Edge::End, 9.0);
        let clip = track.placed().nth(1).unwrap().clip.clone();
        assert!(clip.source_start.abs() < 1e-9 && (clip.duration - 1.4).abs() < 1e-9);
        // And the left half starts at its end.
        track.trim(a, Edge::Start, -9.0);
        assert!((track.timing(a).unwrap().3 - 0.6).abs() < 1e-9);

        let over = track.add_to_lane(LaneKind::Video, media, 0.0).unwrap();
        track.set_reversed(over, true);
        track.trim_lane_clip(over, Edge::Start, 1.0);
        assert!((track.overlays(1.0)[0].source.time - 3.0).abs() < 0.006);
        let right = track.split_lane_clip(over, 2.0).unwrap();
        assert!((track.overlays(2.0)[0].source.time - 2.0).abs() < 0.006);
        assert_eq!(track.lane_clip(right).unwrap().1.source_start, 0.0);
    }

    #[test]
    fn a_reversed_lane_clip_slowed_against_its_neighbor_starts_the_same() {
        let (mut track, media, _) = track();
        let over = track.add_to_lane(LaneKind::Video, media, 0.0).unwrap();
        let next = track.add_to_lane(LaneKind::Video, media, 5.0).unwrap();
        assert_eq!(track.lane_clip(next).unwrap().0.clips.len(), 2);
        track.set_reversed(over, true);
        let first = track.overlays(0.0)[0].source.time;
        track.set_speed(over, 0.5);
        let clip = track.lane_clip(over).unwrap().1;
        assert_eq!((clip.duration, clip.source_start), (5.0, 1.5));
        assert_eq!(track.overlays(0.0)[0].source.time, first);
    }

    #[test]
    fn new_media_takes_over_the_edit() {
        let (mut track, _, [a, b, _]) = track();
        let long = track.add_media("long.mp4".into(), info(60.0, 640, 640));
        let short = track.add_media("short.mp4".into(), info(2.0, 640, 640));
        let sound = track.add_media("s.mp3".into(), media::MediaInfo { video: None, ..info(9.0, 1, 1) });
        let look = Look { zoom: 1.5, ..Look::default() };
        track.trim(a, Edge::Start, 1.0);
        track.set_look(a, look);
        let fade = Transition { kind: TransitionKind::Dissolve, duration: 0.5 };
        track.set_transition(a, Some(fade));
        assert!(track.replace_media(a, long));
        let clip = track.placed().next().unwrap().clip.clone();
        assert_eq!((clip.media, clip.source_start, clip.duration, clip.look), (long, 1.0, 3.0, look));
        assert_eq!(track.transition_after(a), Some(fade));
        // Too short: all of it.
        assert!(track.replace_media(a, short));
        let clip = track.placed().next().unwrap().clip.clone();
        assert_eq!((clip.source_start, clip.duration), (0.0, 2.0));
        assert!(!track.replace_media(b, sound), "a picture doesn't become sound");
        // Loudness measured on one file says nothing about another.
        track.set_sound(b, Sound { pan: 0.5, normalize: true, normalize_gain: 3.0, ..Sound::default() });
        let same = track.placed().nth(1).unwrap().clip.media;
        assert!(track.replace_media(b, same) && track.sound(b).unwrap().normalize);
        assert!(track.replace_media(b, long));
        assert_eq!(track.sound(b), Some(Sound { pan: 0.5, ..Sound::default() }));
    }

    #[test]
    fn keyframes_move_the_picture_and_follow_edits() {
        let (mut track, _, [a, ..]) = track();
        track.add_keyframe(a, Property::Zoom, 1.0);
        let look = track.look_at(a, 3.0).unwrap();
        track.set_look_at(a, Look { zoom: 3.0, opacity: 0.5, ..look }, 3.0);
        let zoom = |track: &VideoTrack, time| shown(track, time).look.zoom;
        assert_eq!([0.0, 1.0, 2.0, 3.5].map(|t| zoom(&track, t)), [1.0, 1.0, 2.0, 3.0]);
        assert_eq!(shown(&track, 0.0).look.opacity, 0.5, "without keyframes it is the whole clip's");
        assert_eq!(track.next_keyframe(a, None, 1.0), Some(3.0));
        assert_eq!(track.previous_keyframe(a, Some(Property::Zoom), 1.0), None);

        // A split and a trim leave the motion as it was.
        let mut cut = track.clone();
        let right = cut.split_at(2.0).unwrap();
        assert_eq!([0.5, 1.5, 2.0, 2.5, 3.5].map(|t| zoom(&cut, t)), [1.0, 1.5, 2.0, 2.5, 3.0]);
        cut.trim(right, Edge::Start, 0.5);
        assert_eq!(zoom(&cut, 2.0), 2.5);
        cut.trim(right, Edge::Start, -0.5);
        assert_eq!(zoom(&cut, 2.0), 2.0);
        // So does speed, faster.
        let mut fast = track.clone();
        fast.set_speed(a, 2.0);
        assert_eq!(zoom(&fast, 1.0), 2.0);
        // A freeze holds the zoom it caught.
        let mut frozen = track.clone();
        frozen.freeze_at(2.0, 1.0);
        assert_eq!([2.0, 2.9, 3.5].map(|t| zoom(&frozen, t)), [2.0, 2.0, 2.5]);

        assert!(track.move_keyframe(a, Property::Zoom, 3.0, 2.0));
        assert!(track.set_keyframe_easing(a, Property::Zoom, 1.0, Easing::EaseIn));
        assert_eq!(zoom(&track, 1.5), 1.5);
        assert!(track.remove_keyframe(a, Property::Zoom, 1.0) && track.remove_keyframe(a, Property::Zoom, 2.0));
        assert_eq!((track.look(a).unwrap().zoom, zoom(&track, 0.0)), (3.0, 3.0), "the last one leaves its value");
    }

    #[test]
    fn volume_keyframes_give_way_to_one_level() {
        let (mut track, _, [a, ..]) = track();
        track.add_keyframe(a, Property::Volume, 0.0);
        track.set_volume_at(a, 0.0, 2.0);
        assert_eq!(track.volume_at(a, 1.0), Some(0.5));
        track.set_volume(a, 0.8);
        assert_eq!(track.volume_at(a, 1.0), Some(0.8));
    }

    #[test]
    fn a_still_picture_only_changes_when_something_moves() {
        let (mut track, _, [a, ..]) = track();
        track.set_effects(a, vec![Effect::new(EffectKind::Blur)]);
        assert_eq!(shown(&track, 1.0).clip_time, 0.0);
        track.set_effects(a, vec![Effect::new(EffectKind::Grain)]);
        assert_eq!(shown(&track, 1.0).clip_time, 1.0);
    }

    #[test]
    fn a_split_goes_on_with_effects_and_loops() {
        use crate::animation::LoopKind;
        let (mut track, media, [a, ..]) = track();
        let over = track.add_to_lane(LaneKind::Video, media, 0.0).unwrap();
        let swing = Animations { repeat: Some(Animation { kind: LoopKind::Swing, duration: 1.7 }), ..Default::default() };
        for id in [a, over] {
            track.set_effects(id, vec![Effect::new(EffectKind::Glitch)]);
            track.set_animations(id, swing);
        }
        let at = |track: &VideoTrack, time: f64| {
            [shown(track, time), track.overlays(time)[0].source.clone()].map(|s| (s.clip_time, s.look.rotation))
        };
        let times = [0.5, 1.1, 1.6, 2.5, 3.3];
        let same = |track: &VideoTrack, before: &VideoTrack| {
            times.into_iter().all(|time| {
                at(track, time).iter().zip(at(before, time)).all(|(a, b)| {
                    (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-3
                })
            })
        };
        let before = track.clone();
        // Twice, so the third piece counts what both before it took.
        for cut in [1.0, 2.0] {
            track.split_at(cut).unwrap();
            let clip = track.lanes()[0].clips.iter().find(|c| c.start < cut && cut < c.end()).unwrap().id;
            track.split_lane_clip(clip, cut).unwrap();
        }
        assert!(same(&track, &before));
        // It goes along to another track.
        let last = track.lanes()[0].clips[2].id;
        assert!(track.lane_to_main(last, 0.0));
        assert_eq!(track.placed().find(|p| p.clip.id == last).unwrap().clip.phase, 2.0);
        // A freeze goes on from the moment it holds.
        let mut frozen = before.clone();
        frozen.freeze_at(1.5, 1.0).unwrap();
        assert!((shown(&frozen, 1.75).clip_time - 1.75).abs() < 1e-9);
    }

    #[test]
    fn halves_keep_their_own_animation() {
        let (mut track, _, [a, ..]) = track();
        let fade = Some(Animation { kind: AnimationKind::Fade, duration: 1.0 });
        track.set_animations(a, Animations { enter: fade, exit: fade, repeat: None });
        let opacity = |track: &VideoTrack, time| shown(track, time).look.opacity;
        assert_eq!([0.5, 2.0, 3.5].map(|t| opacity(&track, t)), [0.5, 1.0, 0.5]);
        track.split_at(2.0).unwrap();
        assert_eq!([0.5, 1.9, 2.1, 3.5].map(|t| opacity(&track, t)), [0.5, 1.0, 1.0, 0.5]);
    }
}
