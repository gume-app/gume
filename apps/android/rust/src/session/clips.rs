//! Commands for clips and their tracks: cutting and moving, how they look
//! and sound, keyframes and transitions.

use editor::animation::Animations;
use editor::captions::{CaptionId, Edge};
use editor::keyframes::{Easing, Property};
use editor::video_track::{
    Background, ClipId, DEFAULT_TRANSITION, FitMode, LaneId, LaneKind, LaneTarget, TrackId, Transition, TransitionKind,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::command::{Answer, Command, Handled, Problem, pick, problem};
use super::framing::split_caption;
use super::{Session, command};

/// Somewhere to put a clip.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Place {
    /// Between the clips of the main track.
    Main,
    /// Before this one of the main track's other clips, wherever its middle is.
    At(usize),
    /// After the last of them.
    End,
    Lane(LaneId),
    /// A lane of its own, at this place among all lanes.
    NewLane(usize),
}

impl Place {
    fn lane(self) -> Option<LaneTarget> {
        match self {
            Self::Main | Self::At(_) | Self::End => None,
            Self::Lane(id) => Some(LaneTarget::Lane(id)),
            Self::NewLane(index) => Some(LaneTarget::New(index)),
        }
    }
}

pub(super) fn wrong_track() -> Problem {
    problem("wrong_track", "It can't go there: that track is locked or of another kind")
}

fn locked() -> Problem {
    problem("locked", "That track is locked")
}

pub(super) fn edge(command: &Command) -> Result<Edge, Problem> {
    match command.text("edge")? {
        "start" => Ok(Edge::Start),
        "end" => Ok(Edge::End),
        other => Err(command::unknown("edge", other)),
    }
}

/// `None` for "none". The first screens had names of their own.
fn transition_kind(command: &Command) -> Result<Option<TransitionKind>, Problem> {
    let name = command.optional_text("kind")?.unwrap_or("none");
    Ok(Some(match name {
        "none" => return Ok(None),
        "dissolve" => TransitionKind::Dissolve,
        "fade" => TransitionKind::FadeBlack,
        "fade_white" => TransitionKind::FadeWhite,
        "wipe" => TransitionKind::WipeLeft,
        "wipe_right" => TransitionKind::WipeRight,
        "slide" => TransitionKind::SlideLeft,
        "slide_right" => TransitionKind::SlideRight,
        "slide_up" => TransitionKind::SlideUp,
        "slide_down" => TransitionKind::SlideDown,
        "zoom" => TransitionKind::Zoom,
        "circle" => TransitionKind::Circle,
        name => pick("transition", name, &TransitionKind::ALL)?,
    }))
}

fn background(command: &Command) -> Result<Background, Problem> {
    Ok(match command.read("background")? {
        Background::Color(color) => Background::Color(color & 0xFFFFFF),
        other => other,
    })
}

impl Session {
    /// The clip a command is about, on whatever track.
    pub(super) fn any_clip(&self, command: &Command) -> Result<ClipId, Problem> {
        let id = command.id("id")?;
        self.video.track_of(id).map(|_| id).ok_or_else(|| problem("no_clip", "That clip is gone"))
    }

    /// The same, when it may be changed.
    pub(super) fn clip(&self, command: &Command) -> Result<ClipId, Problem> {
        let id = self.any_clip(command)?;
        if self.video.is_locked(id) { Err(locked()) } else { Ok(id) }
    }

    /// The clip, and with `together` those selected along with it.
    pub(super) fn clips(&self, command: &Command) -> Result<Vec<ClipId>, Problem> {
        let id = self.clip(command)?;
        if command.flag("together") && self.video.is_selected(id) {
            let selected = self.video.selection().iter().copied();
            return Ok(selected.filter(|id| !self.video.is_locked(*id)).collect());
        }
        Ok(vec![id])
    }

    fn main_clip(&self, command: &Command) -> Result<ClipId, Problem> {
        let id = self.clip(command)?;
        self.video.clip_index(id).map(|_| id).ok_or_else(wrong_track)
    }

    fn track(&self, command: &Command) -> Result<TrackId, Problem> {
        match command.id("track")? {
            0 => Ok(TrackId::Main),
            id if self.video.lanes().iter().any(|lane| lane.id == id) => Ok(TrackId::Lane(id)),
            _ => Err(problem("no_track", "That track is gone")),
        }
    }

    fn lane(&self, command: &Command) -> Result<LaneId, Problem> {
        match self.track(command)? {
            TrackId::Main => Err(wrong_track()),
            TrackId::Lane(id) => Ok(id),
        }
    }

    /// A command's timeline time as seconds into a clip.
    fn time_in(&self, id: ClipId, command: &Command, name: &str) -> Result<f64, Problem> {
        Ok(self.video.clip_time(id, command.time(name)?).unwrap_or(0.0))
    }

    /// The property named, or all of `without` when none is.
    fn properties(command: &Command, without: &[Property]) -> Result<Vec<Property>, Problem> {
        if command.has("property") { Ok(vec![command.choice("property", &Property::ALL)?]) } else { Ok(without.to_vec()) }
    }

    pub(super) fn clip_command(&mut self, op: &str, command: &Command) -> Handled {
        let answer = match op {
            "split" => self.split(command.time("at")?)?,
            "split_all" => self.split_all(command.time("at")?)?,
            "trim" => {
                let (id, edge, delta) = (self.clip(command)?, edge(command)?, command.number("delta")?);
                if self.video.lane_clip(id).is_some() {
                    self.video.trim_lane_clip(id, edge, delta);
                } else {
                    self.video.trim(id, edge, delta);
                }
                Value::Null
            }
            "trim_to" => self.trim_to(edge(command)?, command.time("at")?)?,
            "move_clip" => {
                let id = self.main_clip(command)?;
                let index = self.video.drop_index(id, command.number("start")?);
                self.video.move_clip(id, index);
                Value::Null
            }
            "move_lane_clip" => {
                let id = self.clip(command)?;
                if self.video.lane_clip(id).is_none() {
                    return Err(wrong_track());
                }
                self.video.move_lane_clip(id, command.time("start")?);
                Value::Null
            }
            "move_to" => {
                let id = self.clip(command)?;
                if !self.relocate(id, command.read("place")?, command.time("start")?) {
                    return Err(wrong_track());
                }
                Value::Null
            }
            "speed" => {
                let speed = command.number("value")?;
                let rejoin = command.flag("rejoin");
                self.each(command, |session, id| {
                    session.video.set_speed(id, speed);
                    if rejoin {
                        session.video.rejoin_sound(id);
                    }
                })?
            }
            "picture_speed" => self.picture_speed(command)?,
            "volume" => {
                let volume = command.number("value")? as f32;
                self.each(command, |session, id| session.video.set_volume(id, volume))?
            }
            "set_volume_at" => {
                let (volume, at) = (command.number("volume")? as f32, command.time("at")?);
                self.each(command, |session, id| {
                    let into = session.video.clip_time(id, at).unwrap_or(0.0);
                    session.video.set_volume_at(id, volume, into);
                })?
            }
            "fades" => {
                let id = self.clip(command)?;
                self.video.set_fades(id, command.number("in")?, command.number("out")?);
                Value::Null
            }
            "fit" => {
                let fit = if command.switch("fill")? { FitMode::Fill } else { FitMode::Fit };
                let behind = command.has("background").then(|| background(command)).transpose()?;
                let ids = match command.has("ids") {
                    true if self.video.main_track().locked => return Err(locked()),
                    true => command.read("ids")?,
                    false => self.clips(command)?,
                };
                for id in ids {
                    self.video.set_fit(id, fit);
                    if let Some(behind) = behind {
                        self.video.set_background(id, behind);
                    }
                }
                Value::Null
            }
            "reverse" => {
                let on = command.switch("on")?;
                if self.video.is_held(self.clip(command)?) {
                    return Err(problem("held", "A photo or freeze frame has no direction"));
                }
                self.each(command, |session, id| session.video.set_reversed(id, on))?
            }
            "freeze" => {
                if self.video.main_track().locked {
                    return Err(locked());
                }
                let (at, duration) = (command.time("at")?, command.number_or("duration", 2.0)?);
                let clip = self.video.freeze_at(at, duration.clamp(0.1, 60.0));
                json!({ "clip": clip.ok_or_else(|| problem("nothing_to_freeze", "There is no video there"))? })
            }
            "detach_audio" => {
                let id = self.clip(command)?;
                let clip = self.video.can_detach_audio(id).then(|| self.video.detach_audio(id)).flatten();
                json!({ "clip": clip.ok_or_else(|| problem("no_sound", "This clip has no sound to detach"))? })
            }
            "set_overlay" => {
                let id = self.clip(command)?;
                let current = self.video.lane_clip(id).filter(|(lane, _)| lane.kind == LaneKind::Video);
                let (scale, position) = current.map(|(_, clip)| (clip.scale, clip.position)).ok_or_else(wrong_track)?;
                let scale = command.number_or("scale", scale.into())? as f32;
                let position = if command.has("position") { command.read("position")? } else { position };
                self.video.set_overlay_layout(id, scale, position);
                Value::Null
            }
            "set_look" => self.set_look(command)?,
            "colors_to_all" => {
                let id = self.any_clip(command)?;
                self.video.colors_to_all(id);
                Value::Null
            }
            "set_effects" => {
                let id = self.clip(command)?;
                self.video.set_effects(id, command.read("effects")?);
                Value::Null
            }
            "set_animations" => {
                let id = self.clip(command)?;
                let current = self.video.animations(id).unwrap_or_default();
                let animations: Animations = command.merged("animations", &current)?;
                self.video.set_animations(id, animations);
                Value::Null
            }
            "set_background" => {
                let id = self.main_clip(command)?;
                self.video.set_background(id, background(command)?);
                Value::Null
            }
            "background_to_all" => {
                let id = self.main_clip(command)?;
                self.video.background_to_all(id);
                Value::Null
            }
            "set_sound" => {
                let clips = self.clips(command)?;
                if command.value("sound")?["normalize"] == false {
                    self.forget_measuring(&clips);
                }
                for id in clips {
                    if let Some(sound) = self.video.sound(id) {
                        self.video.set_sound(id, command.merged("sound", &sound)?);
                    }
                }
                Value::Null
            }
            "add_keyframe" | "remove_keyframe" | "clear_keyframes" | "move_keyframe" | "set_easing" => {
                self.keyframes(op, command)?
            }
            "transition" => {
                let id = self.main_clip(command)?;
                self.set_transitions(&[id], command)?
            }
            "transition_to_all" => {
                if self.video.main_track().locked {
                    return Err(locked());
                }
                let clips: Vec<ClipId> = self.video.placed().map(|placed| placed.clip.id).collect();
                self.set_transitions(clips.split_last().map_or(&[], |(_, before)| before), command)?
            }
            "set_track" => self.set_track(command)?,
            // What the first screens send.
            "duck" => {
                self.video.set_lane_duck(command.id("id")?, command.switch("on")?);
                Value::Null
            }
            "move_track" => {
                let (lane, index) = (self.lane(command)?, command.id("index")? as usize);
                self.video.move_lane(lane, index);
                Value::Null
            }
            "close_gaps" => {
                let lane = self.lane(command)?;
                self.video.close_gaps(lane);
                Value::Null
            }
            "master_volume" => {
                self.video.set_master_volume(command.number("volume")? as f32);
                Value::Null
            }
            _ => return Ok(None),
        };
        Ok(Some(answer))
    }

    /// Whether the speed is only the picture's. Of several clips, those with
    /// both a picture and a sound change.
    fn picture_speed(&mut self, command: &Command) -> Answer {
        let on = command.switch("on")?;
        if on && !self.clips(command)?.iter().any(|id| self.video.can_speed_picture_only(*id)) {
            return Err(problem("bad_command", "Only a video with sound can speed up just its picture"));
        }
        self.each(command, |session, id| session.video.set_picture_speed_only(id, on))
    }

    fn each(&mut self, command: &Command, change: impl Fn(&mut Self, ClipId)) -> Answer {
        for id in self.clips(command)? {
            change(self, id);
        }
        Ok(Value::Null)
    }

    /// The start with which `clip` is dropped at `index` among the main
    /// clips that `stays` tells: its middle is then on that cut.
    pub(super) fn start_before(&self, clip: ClipId, index: usize, stays: impl Fn(ClipId) -> bool) -> f64 {
        let staying = self.video.placed().filter(|placed| stays(placed.clip.id));
        let cut: f64 = staying.take(index).map(|placed| placed.clip.duration).sum();
        let (start, end) = self.video.clip_span(clip).unwrap_or_default();
        cut - (end - start) / 2.0
    }

    fn relocate(&mut self, clip: ClipId, place: Place, start: f64) -> bool {
        let start = match place {
            Place::End => self.video.main_duration(),
            Place::At(index) => self.start_before(clip, index, |other| other != clip),
            _ => start,
        };
        match (self.video.clip_index(clip).is_some(), place.lane()) {
            (true, None) => {
                let index = match place {
                    Place::End => self.video.placed().count() - 1,
                    _ => self.video.drop_index(clip, start),
                };
                self.video.move_clip(clip, index);
                true
            }
            (true, Some(target)) => self.video.main_to_lane(clip, target, start),
            // Past the middle of the last clip is after it.
            (false, None) => self.video.lane_to_main(clip, start),
            (false, Some(target)) => self.video.move_to_lane(clip, target, start),
        }
    }

    /// Splits what is selected at `time`; with nothing selected there, the
    /// main track.
    fn split(&mut self, time: f64) -> Answer {
        let mut split = (self.texts.split_selected(time) > 0) | self.split_captions(time);
        let selection = self.video.selection().to_vec();
        let under = |id: ClipId| self.video.clip_span(id).is_some_and(|(start, end)| start < time && time < end);
        let main = selection.iter().any(|id| self.video.clip_index(*id).is_some() && under(*id));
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
        if !split {
            return Err(problem("nothing_to_split", "Nothing to split under the playhead"));
        }
        self.video.select(None);
        for half in halves {
            self.video.toggle_selected(half);
        }
        Ok(Value::Null)
    }

    fn split_all(&mut self, time: f64) -> Answer {
        let mut split = self.video.split_at(time).is_some();
        let clips = self.video.lanes().iter().flat_map(|lane| &lane.clips);
        let clips: Vec<ClipId> = clips.filter(|c| c.start < time && time < c.end()).map(|c| c.id).collect();
        for clip in clips {
            split |= self.video.split_lane_clip(clip, time).is_some();
        }
        let texts: Vec<CaptionId> = self.texts.active_at(time).map(|item| item.id).collect();
        for id in texts {
            split |= self.texts.split(id, time).is_some();
        }
        let captions: Vec<CaptionId> = self.captions.active_at(time).map(|item| item.id).collect();
        for id in captions {
            split |= split_caption(&mut self.captions, id, time).is_some();
        }
        if split { Ok(Value::Null) } else { Err(problem("nothing_to_split", "Nothing to split under the playhead")) }
    }

    /// Cuts away one side of what is selected at `time`, or of the main
    /// clip there. Tells where the playhead's picture is afterwards.
    fn trim_to(&mut self, edge: Edge, time: f64) -> Answer {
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
            return Ok(json!({ "playhead": time }));
        }
        let main = self.video.clip_at(time).map(|placed| (placed.clip.id, placed.start));
        let main = main.filter(|(id, _)| selection.is_empty() || selection.contains(id));
        let trimmed = self.video.trim_selected_to(edge, time);
        if !trimmed && items == 0 {
            return Err(problem("nothing_to_trim", "Put the playhead inside the clip to trim"));
        }
        // The rest moved back under where the playhead was.
        let start = main.filter(|_| trimmed && edge == Edge::Start).map(|(_, start)| start);
        Ok(json!({ "playhead": start.unwrap_or(time) }))
    }

    fn set_look(&mut self, command: &Command) -> Answer {
        for id in self.clips(command)? {
            if command.has("at") {
                let into = self.time_in(id, command, "at")?;
                if let Some(look) = self.video.look_at(id, into) {
                    self.video.set_look_at(id, command.merged("look", &look)?, into);
                }
            } else if let Some(look) = self.video.look(id) {
                self.video.set_look(id, command.merged("look", &look)?);
            }
        }
        Ok(Value::Null)
    }

    fn keyframes(&mut self, op: &str, command: &Command) -> Answer {
        let id = self.clip(command)?;
        // Place, size, turn and opacity are pinned together.
        let pinned = [Property::Zoom, Property::Offset, Property::Rotation, Property::Opacity];
        let without = if op == "add_keyframe" { &pinned[..] } else { &Property::ALL[..] };
        let properties = Self::properties(command, without)?;
        if op == "move_keyframe" {
            let (from, to) = (self.time_in(id, command, "from")?, self.time_in(id, command, "to")?);
            for property in properties {
                if self.video.has_keyframe_at(id, property, from) {
                    self.video.move_keyframe(id, property, from, to);
                }
            }
            return Ok(Value::Null);
        }
        let at = self.time_in(id, command, "at")?;
        for property in properties {
            match op {
                "add_keyframe" => self.video.add_keyframe(id, property, at),
                "remove_keyframe" => drop(self.video.remove_keyframe(id, property, at)),
                "clear_keyframes" => self.video.clear_keyframes(id, property, at),
                _ => {
                    let easing = command.choice("easing", &Easing::ALL)?;
                    self.video.set_keyframe_easing(id, property, at, easing);
                }
            }
        }
        Ok(Value::Null)
    }

    fn set_transitions(&mut self, clips: &[ClipId], command: &Command) -> Answer {
        let kind = transition_kind(command)?;
        let last = self.video.placed().last().map(|placed| placed.clip.id);
        if clips.is_empty() || clips.iter().any(|id| Some(*id) == last) {
            return Err(problem("no_cut", "Transitions go between two clips of the main track"));
        }
        for &id in clips {
            let current = self.video.transition_after(id).map_or(DEFAULT_TRANSITION, |transition| transition.duration);
            let duration = command.number_or("duration", current)?;
            self.video.set_transition(id, kind.map(|kind| Transition { kind, duration }));
        }
        Ok(Value::Null)
    }

    fn set_track(&mut self, command: &Command) -> Answer {
        let track = self.track(command)?;
        if command.has("hidden") {
            self.video.set_hidden(track, command.switch("hidden")?);
        }
        if command.has("muted") {
            self.video.set_muted(track, command.switch("muted")?);
        }
        if command.has("locked") {
            self.video.set_locked(track, command.switch("locked")?);
        }
        if command.has("name") {
            self.video.rename_track(track, command.text("name")?);
        }
        if command.has("duck") {
            let duck = command.switch("duck")?;
            self.video.set_lane_duck(self.lane(command)?, duck);
        }
        if command.has("volume") {
            let volume = command.number("volume")? as f32;
            match track {
                TrackId::Main => self.video.set_main_volume(volume),
                TrackId::Lane(id) => self.video.set_lane_volume(id, volume),
            }
        }
        Ok(Value::Null)
    }
}
