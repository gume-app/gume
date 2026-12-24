//! The tracks themselves: hiding, locking, naming and ordering them, and
//! moving clips from one to another.

use serde::{Deserialize, Serialize};

use super::*;

/// Any track of the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackId {
    Main,
    Lane(LaneId),
}

/// What the main track has besides its clips.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MainTrack {
    /// Neither drawn nor heard.
    pub hidden: bool,
    pub muted: bool,
    /// Its clips can't be changed.
    pub locked: bool,
    /// Empty until the user names it.
    pub name: String,
    /// Laid over the volume of each of its clips.
    pub volume: f32,
}

impl Default for MainTrack {
    fn default() -> Self {
        Self { hidden: false, muted: false, locked: false, name: String::new(), volume: 1.0 }
    }
}

/// Where to put a clip that changes lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneTarget {
    Lane(LaneId),
    /// A new lane, at this place in `lanes()`.
    New(usize),
}

impl VideoTrack {
    pub fn main_track(&self) -> &MainTrack {
        &self.main
    }

    /// Every track as shown, top to bottom: overlays from the topmost, the
    /// main track, then sound.
    pub fn tracks(&self) -> Vec<TrackId> {
        let of = |kind| self.lanes.iter().filter(move |lane| lane.kind == kind).map(|lane| TrackId::Lane(lane.id));
        of(LaneKind::Video).rev().chain([TrackId::Main]).chain(of(LaneKind::Audio)).collect()
    }

    /// The track a clip is on.
    pub fn track_of(&self, id: ClipId) -> Option<TrackId> {
        match self.lane_clip(id) {
            Some((lane, _)) => Some(TrackId::Lane(lane.id)),
            None => self.clip_index(id).map(|_| TrackId::Main),
        }
    }

    fn lane_mut(&mut self, id: LaneId) -> Option<&mut Lane> {
        self.lanes.iter_mut().find(|lane| lane.id == id)
    }

    pub fn set_hidden(&mut self, track: TrackId, hidden: bool) {
        match track {
            TrackId::Main => self.main.hidden = hidden,
            TrackId::Lane(id) => drop(self.lane_mut(id).map(|lane| lane.hidden = hidden)),
        }
    }

    pub fn set_muted(&mut self, track: TrackId, muted: bool) {
        match track {
            TrackId::Main => self.main.muted = muted,
            TrackId::Lane(id) => drop(self.lane_mut(id).map(|lane| lane.muted = muted)),
        }
    }

    pub fn set_locked(&mut self, track: TrackId, locked: bool) {
        match track {
            TrackId::Main => self.main.locked = locked,
            TrackId::Lane(id) => drop(self.lane_mut(id).map(|lane| lane.locked = locked)),
        }
    }

    /// A lane's volume (0 to `MAX_VOLUME`), on top of its clips' own.
    pub fn set_lane_volume(&mut self, lane: LaneId, volume: f32) {
        if let Some(lane) = self.lane_mut(lane) {
            lane.volume = volume.clamp(0.0, MAX_VOLUME);
        }
    }

    /// The main track's volume, read as `main_track().volume`.
    pub fn set_main_volume(&mut self, volume: f32) {
        self.main.volume = volume.clamp(0.0, MAX_VOLUME);
    }

    /// The volume of everything together.
    pub fn master_volume(&self) -> f32 {
        self.master_volume
    }

    pub fn set_master_volume(&mut self, volume: f32) {
        self.master_volume = volume.clamp(0.0, MAX_VOLUME);
    }

    /// Names a track; an empty name goes back to the default one.
    pub fn rename_track(&mut self, track: TrackId, name: &str) {
        let name = name.trim().to_string();
        match track {
            TrackId::Main => self.main.name = name,
            TrackId::Lane(id) => drop(self.lane_mut(id).map(|lane| lane.name = name)),
        }
    }

    /// Whether a clip is on a locked track, so edits to it do nothing.
    pub fn is_locked(&self, id: ClipId) -> bool {
        match self.lane_clip(id) {
            Some((lane, _)) => lane.locked,
            None => self.main.locked && self.clip_index(id).is_some(),
        }
    }

    /// Lane and index of a lane clip that may be changed.
    pub(super) fn unlocked_position(&self, id: ClipId) -> Option<(usize, usize)> {
        self.lane_position(id).filter(|(lane, _)| !self.lanes[*lane].locked)
    }

    pub(super) fn drop_empty_lanes(&mut self) {
        self.lanes.retain(|lane| !lane.clips.is_empty());
    }

    /// Moves a lane to `index` among the lanes of its kind, bottom first:
    /// what is higher covers what is lower.
    pub fn move_lane(&mut self, id: LaneId, index: usize) {
        let Some(from) = self.lanes.iter().position(|lane| lane.id == id) else {
            return;
        };
        let lane = self.lanes.remove(from);
        let same = self.lanes.iter().enumerate().filter(|(_, other)| other.kind == lane.kind);
        let to = same.map(|(at, _)| at).nth(index).unwrap_or(self.lanes.len());
        self.lanes.insert(to, lane);
    }

    /// The lane for a clip dropped at `target`: that one if it has room
    /// (leaving out `clip` itself), or else a new one right above it.
    /// `None` if the target is of another kind or locked.
    fn landing(
        &mut self,
        kind: LaneKind,
        target: LaneTarget,
        clip: ClipId,
        span: (f64, f64),
        sounds: LaneSound,
    ) -> Option<LaneId> {
        let index = match target {
            LaneTarget::New(index) => index.min(self.lanes.len()),
            LaneTarget::Lane(id) => {
                let index = self.lanes.iter().position(|lane| lane.id == id)?;
                let lane = &self.lanes[index];
                if lane.kind != kind || lane.locked {
                    return None;
                }
                let (start, end) = span;
                let clear = |other: &LaneClip| {
                    other.id == clip || other.end() <= start + 1e-9 || other.start >= end - 1e-9
                };
                if lane.clips.iter().all(clear) {
                    return Some(id);
                }
                index + 1
            }
        };
        let id = self.next_id();
        let (muted, duck, volume) = sounds;
        let lane = Lane {
            id,
            kind,
            muted,
            duck,
            hidden: false,
            locked: false,
            name: String::new(),
            volume,
            clips: Vec::new(),
        };
        self.lanes.insert(index, lane);
        Some(id)
    }

    fn put_on_lane(&mut self, lane: LaneId, clip: LaneClip) {
        if let Some(lane) = self.lane_mut(lane) {
            lane.clips.push(clip);
            lane.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        }
    }

    /// Moves a lane clip to start at `start` on another lane of its kind
    /// (or its own). Where another clip is in the way, it gets a new lane
    /// right above. False if it can't go there.
    pub fn move_to_lane(&mut self, id: ClipId, target: LaneTarget, start: f64) -> bool {
        let Some((lane, clip)) = self.lane_clip(id).filter(|(lane, _)| !lane.locked) else {
            return false;
        };
        let start = start.max(0.0);
        let (kind, sounds, clip) = (lane.kind, lane.sounds(), LaneClip { start, ..clip.clone() });
        let Some(lane) = self.landing(kind, target, id, (start, clip.end()), sounds) else {
            return false;
        };
        for lane in &mut self.lanes {
            lane.clips.retain(|clip| clip.id != id);
        }
        self.put_on_lane(lane, clip);
        self.drop_empty_lanes();
        true
    }

    /// The part of the frame's width and height a clip's picture takes
    /// when it just fits.
    pub(super) fn fitted(&self, media: MediaId, look: &Look) -> Option<(f32, f32)> {
        let video = self.asset(media)?.info.video?;
        let kept = look.crop.kept();
        let (width, height) = self.output_size();
        let across = video.width.max(1) as f32 * kept.0 / width as f32;
        let down = video.height.max(1) as f32 * kept.1 / height as f32;
        let most = across.max(down);
        Some((across / most, down / most))
    }

    /// Lifts a main-track clip to an overlay lane at `start`, looking the
    /// same; the main track closes up behind it.
    pub fn main_to_lane(&mut self, id: ClipId, target: LaneTarget, start: f64) -> bool {
        let Some(index) = self.clip_index(id).filter(|_| !self.main.locked) else {
            return false;
        };
        let start = start.max(0.0);
        let clip = self.clips[index].clone();
        let Some(fitted) = self.fitted(clip.media, &clip.look) else {
            return false;
        };
        let sounds = (self.main.muted, false, self.main.volume);
        let Some(lane) =
            self.landing(LaneKind::Video, target, id, (start, start + clip.duration), sounds)
        else {
            return false;
        };
        self.clips.remove(index);
        self.transitions.remove(&id);
        let mut moved = LaneClip {
            source_start: clip.source_start,
            volume: clip.volume,
            speed: clip.speed,
            fade_in: clip.fade_in,
            fade_out: clip.fade_out,
            look: clip.look,
            sound: clip.sound,
            frozen: clip.frozen,
            reversed: clip.reversed,
            own_sound: clip.own_sound,
            effects: clip.effects,
            animations: clip.animations,
            keyframes: clip.keyframes,
            phase: clip.phase,
            ..LaneClip::new(id, clip.media, start, clip.duration)
        };
        if clip.fit == FitMode::Fill {
            // Overlays always fit: grown until it covers the frame.
            resize(&mut moved.look, &mut moved.keyframes, 1.0 / fitted.0.min(fitted.1));
        }
        self.put_on_lane(lane, moved);
        true
    }

    /// Puts an overlay on the main track where it is dropped with its start
    /// at `time` (between clips, as `drop_index` has it), looking the same.
    pub fn lane_to_main(&mut self, id: ClipId, time: f64) -> bool {
        if self.main.locked {
            return false;
        }
        let Some((lane, clip)) = self.lane_clip(id).filter(|(lane, _)| !lane.locked) else {
            return false;
        };
        if lane.kind != LaneKind::Video {
            return false;
        }
        let clip = clip.clone();
        let (mut look, mut keyframes) = (clip.look, clip.keyframes);
        if let Some(fitted) = self.fitted(clip.media, &look) {
            // An overlay stays inside the frame before its look moves it.
            let place = |at: f32, size: f32| at.clamp(size * clip.scale / 2.0, 1.0 - size * clip.scale / 2.0) - 0.5;
            let moved = (place(clip.position.0, fitted.0), place(clip.position.1, fitted.1));
            let add = |offset: (f32, f32)| (offset.0 + moved.0, offset.1 + moved.1);
            look.offset = add(look.offset);
            keyframes.offset.map(add);
            resize(&mut look, &mut keyframes, clip.scale);
        }
        let index = self.drop_index(0, time + clip.duration / 2.0);
        for lane in &mut self.lanes {
            lane.clips.retain(|clip| clip.id != id);
        }
        self.drop_empty_lanes();
        self.clips.insert(
            index,
            Clip {
                id,
                media: clip.media,
                source_start: clip.source_start,
                duration: clip.duration,
                volume: clip.volume,
                fit: FitMode::Fit,
                speed: clip.speed,
                fade_in: clip.fade_in,
                fade_out: clip.fade_out,
                look,
                frozen: clip.frozen,
                reversed: clip.reversed,
                own_sound: clip.own_sound,
                effects: clip.effects,
                animations: clip.animations,
                keyframes,
                background: Background::Black,
                sound: clip.sound,
                phase: clip.phase,
            },
        );
        true
    }

    /// Pulls a lane's clips together, from its first one on.
    pub fn close_gaps(&mut self, lane: LaneId) {
        let Some(lane) = self.lane_mut(lane).filter(|lane| !lane.locked) else {
            return;
        };
        let mut end = lane.clips.first().map_or(0.0, |clip| clip.start);
        for clip in &mut lane.clips {
            clip.start = end;
            end = clip.end();
        }
    }
}

fn resize(look: &mut Look, keyframes: &mut Keyframes, by: f32) {
    let grow = |zoom: f32| (zoom * by).clamp(crate::look::MIN_ZOOM, crate::look::MAX_ZOOM);
    look.zoom = grow(look.zoom);
    keyframes.zoom.map(grow);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn info(duration: f64, width: u32, height: u32) -> media::MediaInfo {
        media::MediaInfo {
            duration,
            video: Some(media::VideoInfo { width, height, frame_rate: 30.0 }),
            has_audio: true,
            still: false,
        }
    }

    /// Three 4-second clips on the main track.
    pub fn track() -> (VideoTrack, MediaId, [ClipId; 3]) {
        let mut track = VideoTrack::default();
        let media = track.add_media("a.mp4".into(), info(4.0, 1280, 720));
        let clips = [0; 3].map(|_| track.append(media).unwrap());
        (track, media, clips)
    }

    fn lane_of(track: &VideoTrack, id: ClipId) -> LaneId {
        track.lane_clip(id).unwrap().0.id
    }

    #[test]
    fn hidden_tracks_are_neither_seen_nor_heard() {
        let (mut track, media, _) = track();
        let over = track.add_to_lane(LaneKind::Video, media, 1.0).unwrap();
        let lane = TrackId::Lane(lane_of(&track, over));
        let heard = |track: &VideoTrack| track.audio_plan(0.0).iter().filter(|s| s.has_audio).count();
        assert_eq!((heard(&track), track.overlays(2.0).len()), (4, 1));
        let before = track.clone();
        track.set_hidden(lane, true);
        assert_eq!((heard(&track), track.overlays(2.0).len()), (3, 0));
        track.set_hidden(TrackId::Main, true);
        assert_eq!((heard(&track), track.frame_plan(2.0)), (0, FramePlan::Black));
        assert_eq!(track.duration(), 12.0, "it still takes its time");
        assert!(!track.content_eq(&before), "undo sees it");
        track.set_hidden(TrackId::Main, false);
        track.set_muted(TrackId::Main, true);
        assert!(heard(&track) == 0 && track.frame_plan(2.0) != FramePlan::Black);
    }

    #[test]
    fn sound_taken_from_a_quiet_track_stays_quiet() {
        let (mut track, _, [a, b, _]) = track();
        track.set_muted(TrackId::Main, true);
        let heard = |track: &VideoTrack| track.audio_plan(0.0).iter().filter(|s| s.has_audio).count();
        track.detach_audio(a).unwrap();
        assert!(track.main_to_lane(b, LaneTarget::New(0), 0.0));
        assert_eq!(heard(&track), 0);
    }

    #[test]
    fn track_and_master_volumes_multiply() {
        let (mut track, media, _) = track();
        let music = track.add_to_lane(LaneKind::Audio, media, 0.0).unwrap();
        let lane = lane_of(&track, music);
        track.set_volume(music, 0.5);
        let before = track.clone();
        track.set_lane_volume(lane, 0.5);
        track.set_main_volume(9.0);
        assert!(!track.content_eq(&before), "undo sees it");
        track.set_master_volume(0.4);
        assert_eq!((track.lanes()[0].volume, track.main_track().volume, track.master_volume()), (0.5, 2.0, 0.4));
        let volumes = |track: &VideoTrack| track.audio_plan(0.0).iter().map(|s| s.volume).collect::<Vec<_>>();
        let near = |got: Vec<f32>, wanted: [f32; 4]| got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near(volumes(&track), [0.8, 0.8, 0.8, 0.1]), "{:?}", volumes(&track));
        // Keyframes too.
        track.add_keyframe(music, crate::keyframes::Property::Volume, 1.0);
        let plan = track.audio_plan(0.0);
        assert!((plan[3].volume_keys.value_at(2.0).unwrap() - 0.1).abs() < 1e-6);
        // Transcription hears the tracks as recorded.
        let heard = track.transcription_plan(CaptionSource::All).unwrap().sources;
        assert!(near(heard.iter().map(|s| s.volume).collect(), [1.0, 1.0, 1.0, 0.5]));
        let heard = track.transcription_plan(CaptionSource::Lane(lane)).unwrap().sources;
        assert_eq!(heard[0].volume, 1.0);
        track.set_master_volume(0.0);
        assert!(track.audio_plan(0.0).iter().all(|s| !s.has_audio));
        assert!(track.transcription_plan(CaptionSource::All).unwrap().sources.iter().all(|s| s.has_audio));
    }

    #[test]
    fn moved_sound_stays_as_loud() {
        let (mut track, media, [a, b, _]) = track();
        track.set_main_volume(0.5);
        let sound = track.detach_audio(a).unwrap();
        assert_eq!(track.lane_clip(sound).unwrap().0.volume, 0.5);
        assert!(track.main_to_lane(b, LaneTarget::New(0), 30.0));
        assert_eq!(track.lane_clip(b).unwrap().0.volume, 0.5);
        let plain = track.add_to_lane(LaneKind::Audio, media, 0.0).unwrap();
        assert_eq!(track.lane_clip(plain).unwrap().0.volume, 1.0);
    }

    #[test]
    fn a_short_piece_never_grows_over_its_neighbor() {
        let (mut track, media, _) = track();
        let left = track.add_to_lane(LaneKind::Audio, media, 0.0).unwrap();
        let right = track.split_lane_clip(left, 0.06).unwrap();
        track.trim_lane_clip(left, Edge::End, -1.0);
        track.trim_lane_clip(left, Edge::End, 1.0);
        assert_eq!(track.lane_clip(left).unwrap().1.end(), track.lane_clip(right).unwrap().1.start);
    }

    #[test]
    fn locked_tracks_refuse_every_edit() {
        let (mut track, media, [first, ..]) = track();
        let over = track.add_to_lane(LaneKind::Video, media, 1.0).unwrap();
        let lane = lane_of(&track, over);
        track.set_locked(TrackId::Main, true);
        track.set_locked(TrackId::Lane(lane), true);
        let before = track.clone();
        for id in [first, over] {
            assert!(track.is_locked(id));
            track.select(Some(id));
            track.delete_selected();
            track.trim(id, Edge::End, -1.0);
            track.trim_lane_clip(id, Edge::End, -1.0);
            track.set_look(id, Look { zoom: 2.0, ..Look::default() });
            track.set_look_at(id, Look { zoom: 2.0, ..Look::default() }, 1.0);
            track.set_speed(id, 2.0);
            track.set_volume(id, 0.1);
            track.set_fades(id, 1.0, 1.0);
            track.set_fit(id, FitMode::Fill);
            track.set_overlay_layout(id, 0.3, (0.0, 0.0));
            track.set_reversed(id, true);
            track.set_picture_speed_only(id, true);
            track.set_effects(id, vec![Effect::new(crate::effects::EffectKind::Blur)]);
            track.set_background(id, Background::Blur(1.0));
            track.set_transition(id, Some(Transition { kind: TransitionKind::Zoom, duration: 1.0 }));
            track.replace_media(id, media);
            track.move_clip(id, 2);
            track.move_lane_clip(id, 9.0);
            track.move_selected(5.0);
            track.drop_selection(id, 9.0);
            track.detach_audio(id);
            track.lane_to_main(id, 0.0);
            track.main_to_lane(id, LaneTarget::New(0), 0.0);
            track.move_to_lane(id, LaneTarget::New(0), 0.0);
            track.split_lane_clip(id, 2.0);
        }
        track.split_at(2.0);
        track.freeze_at(2.0, 1.0);
        track.append(media);
        track.insert_at(media, 0.0);
        track.colors_to_all(first);
        track.background_to_all(first);
        track.close_gaps(lane);
        assert!(track.content_eq(&before));
        // New clips go beside a locked lane, not on it.
        let next = track.add_to_lane(LaneKind::Video, media, 20.0).unwrap();
        assert_ne!(lane_of(&track, next), lane);
    }

    #[test]
    fn dropped_media_lands_between_clips() {
        let (mut track, media, [a, b, c]) = track();
        let order = |track: &VideoTrack| track.placed().map(|p| p.clip.id).collect::<Vec<_>>();
        let second = track.insert_at(media, 5.0).unwrap();
        assert_eq!(order(&track), [a, second, b, c]);
        let last = track.insert_at(media, 99.0).unwrap();
        let first = track.insert_at(media, 0.0).unwrap();
        assert_eq!(order(&track), [first, a, second, b, c, last]);
        assert_eq!(track.selected(), Some(first));
    }

    #[test]
    fn lane_clips_change_lanes() {
        let (mut track, media, _) = track();
        let a = track.add_to_lane(LaneKind::Video, media, 0.0).unwrap();
        let b = track.add_to_lane(LaneKind::Video, media, 2.0).unwrap();
        let sound = track.add_to_lane(LaneKind::Audio, media, 0.0).unwrap();
        let (low, high) = (lane_of(&track, a), lane_of(&track, b));
        assert!(!track.move_to_lane(a, LaneTarget::Lane(lane_of(&track, sound)), 0.0), "another kind");
        // Room after b: they share its lane, and the empty one goes.
        assert!(track.move_to_lane(a, LaneTarget::Lane(high), 6.0));
        assert_eq!((lane_of(&track, a), track.lanes().len()), (high, 2));
        assert!(track.lanes().iter().all(|lane| lane.id != low));
        // Its own place is no obstacle, but another clip is.
        assert!(track.move_to_lane(a, LaneTarget::Lane(high), 7.0));
        assert_eq!((lane_of(&track, a), track.lane_clip(a).unwrap().1.start), (high, 7.0));
        assert!(track.move_to_lane(a, LaneTarget::Lane(high), 3.0));
        let above = track.lanes().iter().position(|lane| lane.id == high).unwrap() + 1;
        assert_eq!(track.lanes()[above].clips[0].id, a);
        // And back under, by moving the lane.
        track.move_lane(lane_of(&track, a), 0);
        let overlays: Vec<_> = track.lanes().iter().filter(|l| l.kind == LaneKind::Video).map(|l| l.clips[0].id).collect();
        assert_eq!(overlays, [a, b]);
        let rows = track.tracks();
        assert_eq!((rows[0], rows[2]), (TrackId::Lane(high), TrackId::Main));
        assert!(track.move_to_lane(a, LaneTarget::New(99), 0.0));
        assert_eq!(track.lanes().last().unwrap().clips[0].id, a);
    }

    #[test]
    fn a_clip_looks_the_same_on_a_lane_and_back() {
        let mut track = VideoTrack::default();
        let wide = track.add_media("a.mp4".into(), info(4.0, 1280, 720));
        let tall = track.add_media("b.mp4".into(), info(4.0, 720, 1280));
        track.append(wide);
        let clip = track.append(tall).unwrap();
        track.set_aspect(Aspect::Landscape16x9);
        track.set_fit(clip, FitMode::Fill);
        track.set_reversed(clip, true);
        assert!(track.main_to_lane(clip, LaneTarget::New(0), 1.0));
        assert_eq!(track.main_duration(), 4.0);
        let (_, moved) = track.lane_clip(clip).unwrap();
        assert!((moved.look.zoom - (16.0f32 / 9.0).powi(2)).abs() < 1e-3 && moved.reversed);
        // From a corner at half size.
        track.set_look(clip, Look::default());
        track.set_overlay_layout(clip, 0.5, (0.0, 1.0));
        assert!(track.lane_to_main(clip, 0.0));
        assert_eq!((track.clip_index(clip), track.lanes().len()), (Some(0), 0));
        let look = track.look(clip).unwrap();
        // A tall picture is 81/256 of the frame's width, half of that here.
        assert!((look.offset.0 - (81.0 / 256.0 / 4.0 - 0.5)).abs() < 1e-3, "{look:?}");
        assert!((look.offset.1 - 0.25).abs() < 1e-3 && look.zoom == 0.5);
        // Sound has no place there.
        let sound = track.add_to_lane(LaneKind::Audio, wide, 0.0).unwrap();
        assert!(!track.lane_to_main(sound, 0.0));
    }

    #[test]
    fn gaps_close_from_the_first_clip_on() {
        let (mut track, media, _) = track();
        let clips = [1.0, 7.0, 20.0].map(|start| track.add_to_lane(LaneKind::Audio, media, start).unwrap());
        track.close_gaps(lane_of(&track, clips[0]));
        assert_eq!(clips.map(|id| track.lane_clip(id).unwrap().1.start), [1.0, 5.0, 9.0]);
    }
}
