//! The timeline as the app draws it. What is at its default is left out:
//! the whole of it goes over on every edit.

use editor::captions::CaptionTrack;
use editor::effects::Effect;
use editor::keyframes::Keyframes;
use editor::look::Look;
use editor::sound::Sound;
use editor::video_track::{Clip, ClipId, FitMode, Heard, LaneClip, LaneKind, MediaId};
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::Session;

/// Only the fields that differ from the default, also in nested parts.
pub(super) fn changes<T: Serialize + Default>(value: &T) -> Value {
    let json = |value: &T| serde_json::to_value(value).unwrap_or_default();
    difference(json(value), &json(&T::default()))
}

fn difference(value: Value, default: &Value) -> Value {
    let (Value::Object(fields), Value::Object(defaults)) = (value, default) else {
        return Value::Object(Map::new());
    };
    let changed = fields.into_iter().filter(|(name, value)| defaults.get(name) != Some(value));
    changed
        .map(|(name, value)| match defaults.get(&name) {
            Some(default @ Value::Object(_)) if value.is_object() => {
                let nested = difference(value, default);
                (name, nested)
            }
            _ => (name, value),
        })
        .collect::<Map<_, _>>()
        .into()
}

/// What clips of every track have alike.
struct Common<'a> {
    id: ClipId,
    media: MediaId,
    start: f64,
    duration: f64,
    source_start: f64,
    speed: f64,
    volume: f32,
    fades: (f64, f64),
    frozen: bool,
    reversed: bool,
    look: &'a Look,
    effects: &'a [Effect],
    animations: Value,
    keyframes: &'a Keyframes,
    sound: &'a Sound,
}

impl<'a> Common<'a> {
    fn main(clip: &'a Clip, start: f64) -> Self {
        Self {
            id: clip.id,
            media: clip.media,
            start,
            duration: clip.duration,
            source_start: clip.source_start,
            speed: clip.speed,
            volume: clip.volume,
            fades: (clip.fade_in, clip.fade_out),
            frozen: clip.frozen,
            reversed: clip.reversed,
            look: &clip.look,
            effects: &clip.effects,
            animations: changes(&clip.animations),
            keyframes: &clip.keyframes,
            sound: &clip.sound,
        }
    }

    fn lane(clip: &'a LaneClip) -> Self {
        Self {
            id: clip.id,
            media: clip.media,
            start: clip.start,
            duration: clip.duration,
            source_start: clip.source_start,
            speed: clip.speed,
            volume: clip.volume,
            fades: (clip.fade_in, clip.fade_out),
            frozen: clip.frozen,
            reversed: clip.reversed,
            look: &clip.look,
            effects: &clip.effects,
            animations: changes(&clip.animations),
            keyframes: &clip.keyframes,
            sound: &clip.sound,
        }
    }
}

impl Session {
    fn clip_state(&self, clip: Common) -> Value {
        let asset = self.video.asset(clip.media);
        let own_sound = self.video.is_picture_speed_only(clip.id).then(|| self.video.heard(clip.id));
        // As long as they really are, with less heard than the clip lasts.
        let fades = own_sound.flatten().map_or(clip.fades, |heard| (heard.fade(clip.fades.0), heard.fade(clip.fades.1)));
        json!({
            "id": clip.id, "media": clip.media, "name": asset.map_or("", |asset| &asset.name),
            "start": clip.start, "duration": clip.duration, "source_start": clip.source_start,
            "speed": clip.speed, "volume": clip.volume, "fade_in": fades.0, "fade_out": fades.1,
            "has_video": asset.is_some_and(|asset| asset.info.video.is_some()),
            // A freeze frame is silent.
            "has_audio": !clip.frozen && asset.is_some_and(|asset| asset.info.has_audio),
            "held": self.video.is_held(clip.id), "frozen": clip.frozen, "reversed": clip.reversed,
            "can_speed_picture_only": self.video.can_speed_picture_only(clip.id),
            "picture_speed": own_sound.map(|heard| self.picture_speed_state(clip.id, heard)),
            "can_detach_audio": self.video.can_detach_audio(clip.id),
            "look": changes(clip.look), "effects": clip.effects, "animations": clip.animations,
            "keyframes": changes(clip.keyframes), "keyframe_times": self.video.keyframe_times(clip.id, None),
            "sound": changes(clip.sound), "measuring": self.is_measuring(clip.id),
            "beats": self.clip_beats(clip.id, clip.media), "finding_beats": self.is_finding_beats(clip.media),
            "beats_shown": self.shows_beats(clip.media),
        })
    }

    /// What there is to say of a speed that is only the picture's. The sound
    /// then has its own place, at normal pace; `heard` is null when all of
    /// the clip is silent.
    fn picture_speed_state(&self, id: ClipId, heard: Option<Heard>) -> Value {
        let heard = heard.map(|heard| {
            json!({ "offset": heard.offset, "duration": heard.duration, "source_start": heard.source_start })
        });
        json!({ "heard": heard, "in_step": self.video.is_sound_in_step(id) })
    }

    /// The whole timeline for the app to draw.
    pub(super) fn state(&mut self) -> Value {
        self.revision += 1;
        let video = &self.video;
        let main = video.placed().map(|placed| {
            let clip = placed.clip;
            let mut state = self.clip_state(Common::main(clip, placed.start));
            state["fill"] = json!(clip.fit == FitMode::Fill);
            state["background"] = json!(clip.background);
            state["transition"] = json!(video.transition_after(clip.id));
            state
        });
        let lanes = video.lanes().iter().map(|lane| {
            let clips = lane.clips.iter().map(|clip| {
                let mut state = self.clip_state(Common::lane(clip));
                state["scale"] = json!(clip.scale);
                state["position"] = json!(clip.position);
                state
            });
            json!({
                "id": lane.id, "kind": if lane.kind == LaneKind::Video { "overlay" } else { "audio" },
                "name": lane.name, "hidden": lane.hidden, "muted": lane.muted, "locked": lane.locked,
                "duck": lane.duck, "volume": lane.volume, "clips": clips.collect::<Vec<_>>(),
            })
        });
        let items = |track: &CaptionTrack| {
            let items = track.captions().iter().map(|item| {
                json!({
                    "id": item.id, "start": item.start, "end": item.end, "text": item.text, "title": item.title(),
                    "selected": track.is_selected(item.id), "style": changes(&item.style),
                    "anchor": item.anchor, "shape": item.shape,
                    "color": item.style.color, "bold": item.style.bold, "size": item.style.font_size,
                })
            });
            items.collect::<Vec<_>>()
        };
        let media = video.media().iter().map(|asset| {
            let (width, height) = asset.info.video.map_or((0, 0), |video| (video.width, video.height));
            json!({
                "id": asset.id, "name": asset.name, "path": asset.path.display().to_string(),
                "duration": asset.info.duration, "width": width, "height": height,
                "has_video": asset.info.video.is_some(), "has_audio": asset.info.has_audio,
                "still": asset.info.still, "missing": self.missing.contains(&asset.path),
                "used": self.is_used(asset.id),
            })
        });
        let track = video.main_track();
        json!({
            "revision": self.revision, "edits": self.edits,
            "duration": self.duration(),
            "size": video.output_size(), "frame_rate": video.frame_rate(),
            "aspect": video.aspect().label(), "covered": self.covered(),
            "master_volume": video.master_volume(),
            "can_undo": self.history.can_undo(), "can_redo": self.history.can_redo(),
            "can_paste": self.clipboard.is_some(),
            "dirty": !self.snapshot().same_content(&self.saved),
            "file": self.file.as_ref().map(|file| file.display().to_string()),
            "selected": video.selected(), "selection": video.selection(),
            "main_track": {
                "id": 0, "name": track.name, "hidden": track.hidden, "muted": track.muted,
                "locked": track.locked, "volume": track.volume,
            },
            "main": main.collect::<Vec<_>>(),
            "lanes": lanes.collect::<Vec<_>>(),
            "captions": items(&self.captions),
            "texts": items(&self.texts),
            "media": media.collect::<Vec<_>>(),
        })
    }

    /// Where the pictures of clips are in the frame at `time`, lowest first.
    pub(super) fn clip_boxes(&self, time: f64) -> Vec<Value> {
        let video = &self.video;
        let main = video.clip_at(time).filter(|_| !video.main_track().hidden).map(|placed| placed.clip.id);
        let lanes = video.lanes().iter().filter(|lane| lane.kind == LaneKind::Video && !lane.hidden);
        let over = lanes.filter_map(|lane| lane.clips.iter().find(|clip| clip.start <= time && time < clip.end()));
        let shown = main.into_iter().chain(over.map(|clip| clip.id));
        shown.filter_map(|id| self.clip_box(id, time)).collect()
    }

    /// As the engine places it, in fractions of the frame. Without what
    /// animations do to it: handles that swing can't be grabbed.
    fn clip_box(&self, id: ClipId, time: f64) -> Option<Value> {
        let video = &self.video;
        let look = video.look_at(id, video.clip_time(id, time)?)?;
        let lane = video.lane_clip(id).map(|(_, clip)| clip);
        let main = video.placed().find(|placed| placed.clip.id == id).map(|placed| placed.clip);
        let media = lane.map(|clip| clip.media).or(main.map(|clip| clip.media))?;
        let shape = video.asset(media)?.info.video?;
        let (width, height) = video.output_size();
        let kept = look.crop.kept();
        // How much of the frame it would take at its own size.
        let whole = (
            shape.width.max(1) as f32 * kept.0 / width as f32,
            shape.height.max(1) as f32 * kept.1 / height as f32,
        );
        let fill = main.is_some_and(|clip| clip.fit == FitMode::Fill);
        let scale = if fill { 1.0 / whole.0.min(whole.1) } else { 1.0 / whole.0.max(whole.1) };
        let (mut size, mut center) = ((whole.0 * scale, whole.1 * scale), (0.5, 0.5));
        if let Some(clip) = lane {
            // Overlays rest inside the frame.
            let along = |size: f32, position: f32| {
                let size = (size * clip.scale).min(1.0);
                (size, position.clamp(size / 2.0, 1.0 - size / 2.0))
            };
            (size.0, center.0) = along(size.0, clip.position.0);
            (size.1, center.1) = along(size.1, clip.position.1);
        }
        Some(json!({
            "id": id, "rotation": look.rotation,
            "x": center.0 + look.offset.0, "y": center.1 + look.offset.1,
            "width": size.0 * look.zoom, "height": size.1 * look.zoom,
        }))
    }
}
