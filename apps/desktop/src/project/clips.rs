//! Clips and their tracks: dropping, moving, splitting, trimming, and what
//! a whole track has.

use super::*;
use crate::video_track::{LaneTarget, TrackId};

/// Where on the timeline something is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropPlace {
    /// Between the clips of the main track.
    Main,
    Lane(LaneId),
    /// A lane of its own, at this place in `video.lanes()`.
    NewLane(usize),
}

impl DropPlace {
    fn lane(self) -> Option<LaneTarget> {
        match self {
            Self::Main => None,
            Self::Lane(id) => Some(LaneTarget::Lane(id)),
            Self::NewLane(index) => Some(LaneTarget::New(index)),
        }
    }
}

const LOCKED: &str = "It can't go there: that track is locked or of another kind";

/// What a track is called.
pub(super) fn track_name(video: &VideoTrack, track: TrackId) -> String {
    let id = match track {
        TrackId::Main => {
            let name = &video.main_track().name;
            return if name.is_empty() { "Main track".into() } else { name.clone() };
        }
        TrackId::Lane(id) => id,
    };
    let lanes = video.lanes();
    let Some(found) = lanes.iter().find(|lane| lane.id == id) else {
        return "Track".into();
    };
    if !found.name.is_empty() {
        return found.name.clone();
    }
    let number = lanes.iter().filter(|lane| lane.kind == found.kind).position(|lane| lane.id == id).unwrap_or(0) + 1;
    match found.kind {
        LaneKind::Video => format!("Overlay {number}"),
        LaneKind::Audio => format!("Audio {number}"),
    }
}

impl Project {
    /// Puts media from the library where it is dropped, starting at `time`
    /// (on the main track: between the clips there). Media that doesn't
    /// suit the track, like music on the main one, gets a track that does.
    pub(crate) fn drop_media(
        &mut self,
        media: MediaId,
        place: DropPlace,
        time: f64,
        cx: &mut Context<Self>,
    ) -> Option<ClipId> {
        self.checkpoint();
        self.clear_selection(cx);
        let clip = self.place_media(media, place, time);
        self.edited(cx);
        if clip.is_none() {
            self.say(LOCKED, cx);
        }
        clip
    }

    /// `drop_media` for several, one after the other.
    pub(crate) fn drop_all_media(&mut self, media: &[MediaId], place: DropPlace, time: f64, cx: &mut Context<Self>) {
        let there = |project: &Self| {
            project.video.placed().count() + project.video.lanes().iter().map(|lane| lane.clips.len()).sum::<usize>()
        };
        let before = there(self);
        self.checkpoint();
        self.clear_selection(cx);
        self.place_all(media, ImportTarget::At(place, time));
        self.edited(cx);
        if there(self) == before {
            self.say(LOCKED, cx);
        }
    }

    /// Adds several at the end of the main track; sounds at the playhead.
    pub(crate) fn append_all_media(&mut self, media: &[MediaId], cx: &mut Context<Self>) {
        self.edit(cx, |project| project.place_all(media, ImportTarget::Main));
    }

    fn place_all(&mut self, media: &[MediaId], mut target: ImportTarget) {
        for id in media {
            if !self.missing.contains(id) {
                self.place_import(*id, &mut target);
            }
        }
    }

    fn place_media(&mut self, media: MediaId, place: DropPlace, time: f64) -> Option<ClipId> {
        let info = &self.video.asset(media)?.info;
        let (picture, sound) = (info.video.is_some(), info.has_audio);
        let Some(target) = place.lane() else {
            return if picture {
                self.video.insert_at(media, time)
            } else {
                self.video.add_to_lane(LaneKind::Audio, media, time)
            };
        };
        let natural = if picture { LaneKind::Video } else { LaneKind::Audio };
        let lane = match target {
            LaneTarget::Lane(id) => Some(self.video.lanes().iter().find(|lane| lane.id == id)?),
            LaneTarget::New(_) => None,
        };
        if lane.is_some_and(|lane| lane.locked) {
            return None;
        }
        // A video on a sound track gives its sound.
        let kind = match lane.map(|lane| lane.kind) {
            Some(LaneKind::Audio) if sound => LaneKind::Audio,
            _ => natural,
        };
        let clip = self.video.add_to_lane(kind, media, time)?;
        self.video.move_to_lane(clip, target, time);
        Some(clip)
    }

    /// Puts an imported file where the import goes; the next one follows it.
    pub(super) fn place_import(&mut self, media: MediaId, target: &mut ImportTarget) {
        let Some(info) = self.video.asset(media).map(|asset| asset.info.clone()) else {
            return;
        };
        match *target {
            ImportTarget::Library => {}
            ImportTarget::Main | ImportTarget::Audio => {
                if info.still || (info.video.is_some() && *target == ImportTarget::Main) {
                    self.video.append(media);
                } else {
                    let at = self.playhead;
                    self.video.add_to_lane(LaneKind::Audio, media, at);
                }
            }
            ImportTarget::At(place, time) => {
                let Some(clip) = self.place_media(media, place, time) else {
                    return;
                };
                let end = self.video.clip_span(clip).map_or(time, |(_, end)| end);
                let place = match (place, self.video.track_of(clip)) {
                    (DropPlace::NewLane(_), Some(TrackId::Lane(lane))) => DropPlace::Lane(lane),
                    _ => place,
                };
                *target = ImportTarget::At(place, end);
            }
        }
    }

    /// Inserts media at the playhead on the main track.
    pub(crate) fn insert_media(&mut self, media: MediaId, cx: &mut Context<Self>) {
        self.drop_media(media, DropPlace::Main, self.playhead, cx);
    }

    /// Moves one clip to `place`, starting at `start`: along its track, to
    /// another lane, or between the main track and an overlay lane. Where
    /// another clip is in the way it gets a new lane. False if it can't go.
    pub(crate) fn move_clip_to(
        &mut self,
        clip: ClipId,
        place: DropPlace,
        start: f64,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_blocked(clip, cx) {
            return false;
        }
        let moved = self.edit(cx, |project| project.relocate(clip, place, start));
        if !moved {
            self.say(LOCKED, cx);
        }
        moved
    }

    fn relocate(&mut self, clip: ClipId, place: DropPlace, start: f64) -> bool {
        let on_main = self.video.clip_index(clip).is_some();
        match (on_main, place.lane()) {
            (true, None) => {
                let index = self.video.drop_index(clip, start);
                self.video.move_clip(clip, index);
                true
            }
            (true, Some(target)) => self.video.main_to_lane(clip, target, start),
            (false, None) => self.video.lane_to_main(clip, start),
            (false, Some(target)) => self.video.move_to_lane(clip, target, start),
        }
    }

    /// Moves the selected main-track clip up to an overlay lane, in place.
    pub(crate) fn lift_to_overlay(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        let start = self.video.clip_span(clip).map_or(0.0, |(start, _)| start);
        let above = self.video.lanes().iter().rposition(|lane| lane.kind == LaneKind::Video).map_or(0, |at| at + 1);
        self.move_clip_to(clip, DropPlace::NewLane(above), start, cx);
    }

    /// Splits what is selected under the playhead, on any track; with
    /// nothing selected there, the main track.
    pub(crate) fn split_at_playhead(&mut self, cx: &mut Context<Self>) {
        self.checkpoint();
        let split = self.split_selection(self.playhead);
        self.edited(cx);
        if !split {
            self.say("Nothing to split under the playhead", cx);
        }
    }

    fn split_selection(&mut self, time: f64) -> bool {
        let mut split = self.texts.split_selected(time) + self.captions.split_selected(time) > 0;
        let selection = self.video.selection().to_vec();
        let under = |project: &Self, id: ClipId| {
            project.video.clip_span(id).is_some_and(|(start, end)| start < time && time < end)
        };
        let main = selection.iter().any(|id| self.video.clip_index(*id).is_some() && under(self, *id));
        // Splitting selects only the new half: put the others back after.
        let mut halves = selection.clone();
        for id in &selection {
            if let Some(half) = self.video.split_lane_clip(*id, time) {
                halves.retain(|other| other != id);
                halves.push(half);
                split = true;
            }
        }
        if main || !split {
            let cut = self.video.clip_at(time).map(|placed| placed.clip.id);
            if let Some(half) = self.video.split_at(time) {
                halves.retain(|other| Some(*other) != cut);
                halves.push(half);
                if !split {
                    self.texts.clear_selection();
                    self.captions.clear_selection();
                }
                split = true;
            }
        }
        if split {
            self.video.select(None);
            for half in halves {
                self.video.toggle_selected(half);
            }
        }
        split
    }

    /// Splits every clip, text and caption under the playhead.
    pub(crate) fn split_all_tracks(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.split_everything(project.playhead));
    }

    fn split_everything(&mut self, time: f64) {
        self.video.split_at(time);
        let clips = self.video.lanes().iter().flat_map(|lane| &lane.clips);
        let clips: Vec<ClipId> = clips.filter(|c| c.start < time && time < c.end()).map(|c| c.id).collect();
        for clip in clips {
            self.video.split_lane_clip(clip, time);
        }
        for track in [&mut self.texts, &mut self.captions] {
            let ids: Vec<CaptionId> = track.active_at(time).map(|item| item.id).collect();
            for id in ids {
                track.split(id, time);
            }
        }
    }

    /// Q and W: trims the start or the end to the playhead, of what is
    /// selected there, or of the main-track clip.
    pub(crate) fn trim_to_playhead(&mut self, edge: Edge, cx: &mut Context<Self>) {
        self.checkpoint();
        let trimmed = self.trim_selection(edge, self.playhead);
        if let Some(start) = trimmed.filter(|_| edge == Edge::Start) {
            // The rest moved back under where the playhead was.
            self.playhead = start;
        }
        self.edited(cx);
        if trimmed.is_none() {
            self.say("Put the playhead inside the clip to trim", cx);
        }
    }

    /// Where the playhead's picture is afterwards, if anything was trimmed.
    fn trim_selection(&mut self, edge: Edge, time: f64) -> Option<f64> {
        let mut items = 0;
        for track in [&mut self.texts, &mut self.captions] {
            let under = track.selected_captions().filter(|item| item.start < time && time < item.end);
            let under: Vec<_> = under.map(|item| (item.id, item.start, item.end)).collect();
            items += under.len();
            for (id, start, end) in under {
                track.trim(id, edge, time - if edge == Edge::Start { start } else { end });
            }
        }
        let selection = self.video.selection();
        if items > 0 && selection.is_empty() {
            return Some(time);
        }
        let main = self.video.clip_at(time).map(|placed| (placed.clip.id, placed.start));
        let main = main.filter(|(id, _)| selection.is_empty() || selection.contains(id));
        let trimmed = self.video.trim_selected_to(edge, time);
        (trimmed || items > 0).then(|| main.filter(|_| trimmed).map_or(time, |(_, start)| start))
    }

    /// After a drag that changed clips live (`trim_clip`, `move_selection`).
    pub(crate) fn finish_drag(&mut self, cx: &mut Context<Self>) {
        self.edited(cx);
    }

    /// Puts other media in a clip, keeping its trim, look and effects.
    pub(crate) fn replace_media(&mut self, clip: ClipId, media: MediaId, cx: &mut Context<Self>) {
        if self.is_blocked(clip, cx) {
            return;
        }
        if !self.edit(cx, |project| project.video.replace_media(clip, media)) {
            self.say("That file doesn't suit this clip: it needs a picture, or sound on a sound track", cx);
        }
    }

    /// `replace_media` with a file, which also joins the library.
    pub(crate) fn replace_with_file(&mut self, clip: ClipId, path: PathBuf, cx: &mut Context<Self>) {
        let probing = cx.background_spawn(async move {
            let info = media::probe(&path);
            (path, info)
        });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let (path, info) = probing.await;
            let _ = this.update(cx, |project, cx| match info {
                _ if project.generation != generation => {}
                Ok(info) => {
                    project.checkpoint();
                    let (media, new) = project.library_item(path.clone(), info);
                    if new {
                        project.load_previews(media, path, cx);
                    }
                    if project.video.replace_media(clip, media) {
                        project.say("Clip replaced", cx);
                    } else {
                        project.say("Added to the library: it doesn't suit this clip", cx);
                    }
                    project.edited(cx);
                }
                Err(error) => project.say(format!("Could not open that file: {error}"), cx),
            });
        })
        .detach();
    }

    /// Plays a clip (and everything selected with it) backwards, or forward
    /// again.
    pub(crate) fn toggle_reversed(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        if self.is_blocked(clip, cx) {
            return;
        }
        let reversed = !self.video.is_reversed(clip);
        self.edit(cx, |project| {
            for id in project.with_selection(clip) {
                project.video.set_reversed(id, reversed);
            }
        });
    }

    /// Whether the speed of a clip (and of everything selected with it)
    /// leaves its sound at the normal pace.
    pub(crate) fn set_picture_speed_only(&mut self, clip: ClipId, on: bool, cx: &mut Context<Self>) {
        if self.is_blocked(clip, cx) {
            return;
        }
        self.edit(cx, |project| {
            for id in project.with_selection(clip) {
                project.video.set_picture_speed_only(id, on);
            }
        });
    }

    /// The clip, or all selected clips when it is one of them: what an
    /// inspector control should change.
    pub(crate) fn with_selection(&self, clip: ClipId) -> Vec<ClipId> {
        if self.video.is_selected(clip) { self.video.selection().to_vec() } else { vec![clip] }
    }

    pub(crate) fn close_gaps(&mut self, lane: LaneId, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.video.close_gaps(lane));
    }

    // --- Transitions ----------------------------------------------------

    /// Puts a transition on the cut nearest to `time` and selects it.
    pub(crate) fn drop_transition(&mut self, kind: TransitionKind, time: f64, cx: &mut Context<Self>) {
        let Some((clip, _)) = self.nearest_cut(time) else {
            return self.say("Transitions go between two clips of the main track", cx);
        };
        let duration = self.video.transition_after(clip).map_or(DEFAULT_TRANSITION, |t| t.duration);
        self.edit(cx, |project| project.video.set_transition(clip, Some(Transition { kind, duration })));
        self.clear_selection(cx);
        self.selected_transition = self.video.transition_after(clip).map(|_| clip);
    }

    /// The cut nearest to `time`: the clip before it, and when it is.
    pub(crate) fn nearest_cut(&self, time: f64) -> Option<(ClipId, f64)> {
        let clips: Vec<_> = self.video.placed().map(|placed| (placed.clip.id, placed.end())).collect();
        let cuts = clips.split_last().map_or(&[][..], |(_, cuts)| cuts);
        cuts.iter().copied().min_by(|a, b| (a.1 - time).abs().total_cmp(&(b.1 - time).abs()))
    }

    /// The same transition on every cut, or none.
    pub(crate) fn transition_to_all(&mut self, transition: Option<Transition>, cx: &mut Context<Self>) {
        self.edit(cx, |project| {
            let clips: Vec<ClipId> = project.video.placed().map(|placed| placed.clip.id).collect();
            for clip in clips.split_last().map_or(&[][..], |(_, before)| before) {
                project.video.set_transition(*clip, transition);
            }
        });
    }

    // --- Tracks ---------------------------------------------------------

    /// What a track is called: the name it was given, or "Overlay 2".
    pub(crate) fn track_name(&self, track: TrackId) -> String {
        track_name(&self.video, track)
    }

    pub(crate) fn set_track_hidden(&mut self, track: TrackId, hidden: bool, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.video.set_hidden(track, hidden));
    }

    pub(crate) fn set_track_muted(&mut self, track: TrackId, muted: bool, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.video.set_muted(track, muted));
    }

    pub(crate) fn set_track_locked(&mut self, track: TrackId, locked: bool, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.video.set_locked(track, locked));
    }

    /// 0 to `MAX_VOLUME`, on top of each clip's own.
    pub(crate) fn track_volume(&self, track: TrackId) -> f32 {
        match track {
            TrackId::Main => self.video.main_track().volume,
            TrackId::Lane(id) => {
                self.video.lanes().iter().find(|lane| lane.id == id).map_or(1.0, |lane| lane.volume)
            }
        }
    }

    /// See `motion` for `new_step`.
    pub(crate) fn set_track_volume(
        &mut self,
        track: TrackId,
        volume: f32,
        new_step: bool,
        cx: &mut Context<Self>,
    ) {
        if new_step {
            self.checkpoint();
        }
        match track {
            TrackId::Main => self.video.set_main_volume(volume),
            TrackId::Lane(id) => self.video.set_lane_volume(id, volume),
        }
        self.replay_soon(cx);
    }

    /// The volume of everything together; read it with
    /// `video.master_volume()`.
    pub(crate) fn set_master_volume(&mut self, volume: f32, new_step: bool, cx: &mut Context<Self>) {
        if new_step {
            self.checkpoint();
        }
        self.video.set_master_volume(volume);
        self.replay_soon(cx);
    }

    /// An empty name goes back to the default one.
    pub(crate) fn rename_track(&mut self, track: TrackId, name: &str, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.video.rename_track(track, name));
    }

    /// `index` among the lanes of its kind, 0 at the bottom.
    pub(crate) fn move_lane(&mut self, lane: LaneId, index: usize, cx: &mut Context<Self>) {
        self.edit(cx, |project| project.video.move_lane(lane, index));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{info, with_clip};
    use super::*;

    fn sound() -> media::MediaInfo {
        media::MediaInfo { video: None, ..info() }
    }

    #[test]
    fn several_media_go_one_after_the_other() {
        let mut project = with_clip("a.mp4");
        let ids = ["b.mp4", "c.mp4", "d.mp4"].map(|path| project.video.add_media(path.into(), info()));
        project.missing.push(ids[1]);
        project.place_all(&ids, ImportTarget::At(DropPlace::Main, 0.0));
        let main: Vec<_> = project.video.placed().map(|placed| placed.clip.media).collect();
        assert_eq!(main[..2], [ids[0], ids[2]]);
        assert_eq!(main.len(), 3);
    }

    #[test]
    fn dropped_media_finds_a_track_that_suits_it() {
        let mut project = with_clip("a.mp4");
        let video = project.video.media()[0].id;
        let music = project.video.add_media("song.mp3".into(), sound());

        let track = |project: &Project, clip| project.video.track_of(clip).unwrap();
        let kind = |project: &Project, clip: ClipId| project.video.lane_clip(clip).unwrap().0.kind;
        // Music never lands between the main clips.
        let song = project.place_media(music, DropPlace::Main, 3.0).unwrap();
        assert_eq!(kind(&project, song), LaneKind::Audio);
        assert_eq!(project.video.clip_span(song).unwrap().0, 3.0);
        // A video on the music's track is only heard; there is no room at 10.
        let TrackId::Lane(lane) = track(&project, song) else { panic!() };
        let heard = project.place_media(video, DropPlace::Lane(lane), 10.0).unwrap();
        assert_eq!(kind(&project, heard), LaneKind::Audio);
        assert_ne!(track(&project, heard), TrackId::Lane(lane));
        // Music on an overlay track gets a sound track too.
        let over = project.place_media(video, DropPlace::NewLane(0), 8.0).unwrap();
        assert_eq!((kind(&project, over), project.video.lanes()[0].clips[0].id), (LaneKind::Video, over));
        let TrackId::Lane(lane) = track(&project, over) else { panic!() };
        let other = project.place_media(music, DropPlace::Lane(lane), 200.0).unwrap();
        assert_eq!(kind(&project, other), LaneKind::Audio);
        // Nothing goes on a locked track.
        project.video.set_locked(TrackId::Lane(lane), true);
        assert_eq!(project.place_media(video, DropPlace::Lane(lane), 200.0), None);
    }

    #[test]
    fn files_dropped_together_follow_each_other() {
        let mut project = with_clip("a.mp4");
        let video = project.video.media()[0].id;
        let mut target = ImportTarget::At(DropPlace::NewLane(0), 5.0);
        project.place_import(video, &mut target);
        project.place_import(video, &mut target);
        assert_eq!(project.video.lanes().len(), 1);
        let starts: Vec<f64> = project.video.lanes()[0].clips.iter().map(|clip| clip.start).collect();
        assert_eq!(starts, [5.0, 65.0]);
    }

    #[test]
    fn clips_go_between_the_main_track_and_lanes() {
        let mut project = with_clip("a.mp4");
        let clip = project.video.selected().unwrap();
        assert!(project.relocate(clip, DropPlace::NewLane(0), 4.0));
        assert_eq!(project.video.clip_span(clip), Some((4.0, 64.0)));
        assert!(project.video.placed().next().is_none());
        assert!(project.relocate(clip, DropPlace::Main, 9.0));
        assert_eq!(project.video.clip_span(clip), Some((0.0, 60.0)));
        assert!(project.video.lanes().is_empty());
    }

    #[test]
    fn a_split_cuts_what_is_selected() {
        let mut project = with_clip("a.mp4");
        let media = project.video.media()[0].id;
        let over = project.video.add_to_lane(LaneKind::Video, media, 5.0).unwrap();
        let song = project.video.add_to_lane(LaneKind::Audio, media, 0.0).unwrap();
        project.video.toggle_selected(over);
        assert!(project.split_selection(20.0));
        let count = |project: &Project| {
            let lanes = project.video.lanes().iter().map(|lane| lane.clips.len());
            (project.video.placed().count(), lanes.collect::<Vec<_>>())
        };
        assert_eq!(count(&project), (1, vec![2, 2]));
        assert_eq!(project.video.selection().len(), 2);
        assert!(!project.video.is_selected(over) && !project.video.is_selected(song));
        // Nothing selected under the playhead: the main track.
        assert!(project.split_selection(2.0));
        assert_eq!(count(&project), (2, vec![2, 2]));
        assert!(!project.split_selection(500.0));
        project.split_everything(40.0);
        assert_eq!(count(&project), (3, vec![3, 3]));
    }

    #[test]
    fn trimming_the_start_brings_the_playhead_along() {
        let mut project = with_clip("a.mp4");
        let media = project.video.media()[0].id;
        project.video.append(media);
        project.video.select(None);
        // The second clip loses 10 s: its new start is where it was, at 60.
        assert_eq!(project.trim_selection(Edge::Start, 70.0), Some(60.0));
        assert_eq!(project.video.duration(), 110.0);
        assert_eq!(project.trim_selection(Edge::End, 100.0), Some(60.0));
        assert_eq!(project.video.duration(), 100.0);
        assert_eq!(project.trim_selection(Edge::End, 300.0), None);
        // A selected text alone, and only the text.
        let text = project.texts.add_text(2.0, 8.0, "Hi".into(), CaptionStyle::default(), (0.5, 0.5));
        assert_eq!(project.trim_selection(Edge::Start, 5.0), Some(5.0));
        assert_eq!(project.texts.get(text).unwrap().start, 5.0);
        assert_eq!(project.video.duration(), 100.0);
    }

    #[test]
    fn tracks_have_names() {
        let mut project = with_clip("a.mp4");
        let media = project.video.media()[0].id;
        project.video.add_to_lane(LaneKind::Audio, media, 0.0);
        project.video.add_to_lane(LaneKind::Audio, media, 1.0);
        let lane = TrackId::Lane(project.video.lanes()[1].id);
        assert_eq!(project.track_name(lane), "Audio 2");
        project.video.rename_track(lane, "Music");
        assert_eq!(project.track_name(lane), "Music");
        assert_eq!(project.track_name(TrackId::Main), "Main track");
    }

    #[test]
    fn the_nearest_cut_is_never_the_end() {
        let mut project = with_clip("a.mp4");
        assert_eq!(project.nearest_cut(0.0), None);
        let first = project.video.selected().unwrap();
        project.video.append(project.video.media()[0].id);
        assert_eq!(project.nearest_cut(119.0), Some((first, 60.0)));
    }
}
