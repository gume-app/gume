//! Keyframes: values pinned at moments of a clip, eased in between.
//!
//! Times are seconds from the clip's start. Trimming or splitting a clip
//! leaves keyframes outside it in place, so the motion doesn't change and
//! dragging the edge back brings them all back.

use serde::{Deserialize, Serialize};

use crate::look::Look;

/// Two times closer than this are the same keyframe: under a frame even
/// at 60 fps.
pub const SAME_TIME: f64 = 0.01;

/// What can have keyframes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Property {
    Zoom,
    Offset,
    Rotation,
    Opacity,
    Volume,
}

impl Property {
    pub const ALL: [Self; 5] = [Self::Zoom, Self::Offset, Self::Rotation, Self::Opacity, Self::Volume];

    pub fn label(self) -> &'static str {
        match self {
            Self::Zoom => "Zoom",
            Self::Offset => "Position",
            Self::Rotation => "Rotation",
            Self::Opacity => "Opacity",
            Self::Volume => "Volume",
        }
    }
}

/// How a value travels from one keyframe to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Easing {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseBoth,
}

impl Easing {
    pub const ALL: [Self; 4] = [Self::Linear, Self::EaseIn, Self::EaseOut, Self::EaseBoth];

    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::EaseIn => "Ease in",
            Self::EaseOut => "Ease out",
            Self::EaseBoth => "Ease both",
        }
    }

    /// The same way, gone backwards.
    fn mirrored(self) -> Self {
        match self {
            Self::EaseIn => Self::EaseOut,
            Self::EaseOut => Self::EaseIn,
            same => same,
        }
    }

    /// 0..1 to 0..1.
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => t * (2.0 - t),
            Self::EaseBoth => t * t * (3.0 - 2.0 * t),
        }
    }
}

/// A value that can be between two others.
pub trait Between: Copy {
    fn between(self, to: Self, t: f32) -> Self;
}

impl Between for f32 {
    fn between(self, to: Self, t: f32) -> Self {
        self + (to - self) * t
    }
}

impl Between for (f32, f32) {
    fn between(self, to: Self, t: f32) -> Self {
        (self.0.between(to.0, t), self.1.between(to.1, t))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe<T> {
    /// Seconds from the clip's start.
    pub time: f64,
    pub value: T,
    /// The way from this keyframe to the next.
    #[serde(default)]
    pub easing: Easing,
}

/// One property's keyframes, sorted by time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve<T>(Vec<Keyframe<T>>);

impl<T> Default for Curve<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Between> Curve<T> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn keys(&self) -> &[Keyframe<T>] {
        &self.0
    }

    /// The value at `time`, held before the first keyframe and after the
    /// last. `None` without keyframes.
    pub fn value_at(&self, time: f64) -> Option<T> {
        let next = self.0.partition_point(|key| key.time <= time);
        let Some(before) = next.checked_sub(1).map(|index| self.0[index]) else {
            return self.0.first().map(|key| key.value);
        };
        let Some(after) = self.0.get(next) else {
            return Some(before.value);
        };
        let t = ((time - before.time) / (after.time - before.time)) as f32;
        Some(before.value.between(after.value, before.easing.apply(t)))
    }

    fn position(&self, time: f64) -> Option<usize> {
        self.0.iter().position(|key| (key.time - time).abs() < SAME_TIME)
    }

    /// Writes a keyframe, over the one already there if any (keeping its
    /// easing).
    pub fn set(&mut self, time: f64, value: T) {
        if let Some(index) = self.position(time) {
            self.0[index].value = value;
            return;
        }
        // A keyframe put on a curve goes on the way that curve went.
        let index = self.0.partition_point(|key| key.time < time);
        let easing = index.checked_sub(1).map_or(Easing::Linear, |index| self.0[index].easing);
        self.0.insert(index, Keyframe { time, value, easing });
    }

    fn remove(&mut self, time: f64) -> Option<T> {
        self.position(time).map(|index| self.0.remove(index).value)
    }

    /// Moves a keyframe, over any other at the new time.
    fn shift(&mut self, from: f64, to: f64) -> bool {
        let Some(index) = self.position(from) else {
            return false;
        };
        let mut key = self.0.remove(index);
        if let Some(under) = self.position(to) {
            self.0.remove(under);
        }
        key.time = to;
        let index = self.0.partition_point(|other| other.time < to);
        self.0.insert(index, key);
        true
    }

    fn set_easing(&mut self, time: f64, easing: Easing) -> bool {
        self.position(time).map(|index| self.0[index].easing = easing).is_some()
    }

    pub(crate) fn retime(&mut self, change: impl Fn(f64) -> f64) {
        for key in &mut self.0 {
            key.time = change(key.time);
        }
    }

    /// Like `retime`, for a change that turns time around.
    pub(crate) fn retime_backwards(&mut self, change: impl Fn(f64) -> f64) {
        self.retime(change);
        self.0.reverse();
        // Each way now leaves from the keyframe it went to. The one after
        // the last leads nowhere, but stays last, to come back as it was.
        let mut ways: Vec<Easing> = self.0.iter().map(|key| key.easing.mirrored()).collect();
        if !ways.is_empty() {
            ways.rotate_left(1);
        }
        for (key, easing) in self.0.iter_mut().zip(ways) {
            key.easing = easing;
        }
    }

    pub(crate) fn map(&mut self, change: impl Fn(T) -> T) {
        for key in &mut self.0 {
            key.value = change(key.value);
        }
    }

    /// Forgets keyframes that no longer matter to a clip `duration` long.
    /// If nothing moves in it anymore, returns the value it stays at.
    fn settle(&mut self, duration: f64) -> Option<T> {
        let first = self.0.partition_point(|key| key.time <= 0.0).saturating_sub(1);
        let last = self.0.partition_point(|key| key.time < duration).min(self.0.len().saturating_sub(1));
        self.0 = self.0.get(first..=last).unwrap_or_default().to_vec();
        let only = match self.0[..] {
            [only] => only,
            _ => return None,
        };
        let inside = (0.0..=duration).contains(&only.time);
        if inside {
            return None;
        }
        self.0.clear();
        Some(only.value)
    }
}

/// All the keyframes of a clip. Where a property has some, they stand in
/// for the clip's own setting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keyframes {
    pub zoom: Curve<f32>,
    pub offset: Curve<(f32, f32)>,
    pub rotation: Curve<f32>,
    pub opacity: Curve<f32>,
    pub volume: Curve<f32>,
}

/// Runs the same code on the curve of a property, whatever its type.
macro_rules! curve {
    ($keys:expr, $property:expr, $curve:ident => $work:expr) => {
        match $property {
            Property::Zoom => { let $curve = &mut $keys.zoom; $work }
            Property::Offset => { let $curve = &mut $keys.offset; $work }
            Property::Rotation => { let $curve = &mut $keys.rotation; $work }
            Property::Opacity => { let $curve = &mut $keys.opacity; $work }
            Property::Volume => { let $curve = &mut $keys.volume; $work }
        }
    };
}

impl Keyframes {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn has(&self, property: Property) -> bool {
        !match property {
            Property::Zoom => self.zoom.is_empty(),
            Property::Offset => self.offset.is_empty(),
            Property::Rotation => self.rotation.is_empty(),
            Property::Opacity => self.opacity.is_empty(),
            Property::Volume => self.volume.is_empty(),
        }
    }

    /// When the property has keyframes, and how each goes on to the next.
    pub fn times(&self, property: Property) -> Vec<(f64, Easing)> {
        fn list<T>(curve: &Curve<T>) -> Vec<(f64, Easing)> {
            curve.0.iter().map(|key| (key.time, key.easing)).collect()
        }
        match property {
            Property::Zoom => list(&self.zoom),
            Property::Offset => list(&self.offset),
            Property::Rotation => list(&self.rotation),
            Property::Opacity => list(&self.opacity),
            Property::Volume => list(&self.volume),
        }
    }

    /// Whether `check` is true for any stretch of the clip, from one time to
    /// another, in which the picture moves.
    pub(crate) fn any_move(&self, check: impl Fn(f64, f64) -> bool) -> bool {
        fn any<T: PartialEq>(curve: &Curve<T>, check: impl Fn(f64, f64) -> bool) -> bool {
            curve.0.windows(2).any(|keys| keys[0].value != keys[1].value && check(keys[0].time, keys[1].time))
        }
        any(&self.zoom, &check) || any(&self.offset, &check) || any(&self.rotation, &check) || any(&self.opacity, &check)
    }

    /// `look` as it is `time` seconds into the clip.
    pub fn look_at(&self, look: Look, time: f64) -> Look {
        Look {
            zoom: self.zoom.value_at(time).unwrap_or(look.zoom),
            offset: self.offset.value_at(time).unwrap_or(look.offset),
            rotation: self.rotation.value_at(time).unwrap_or(look.rotation),
            opacity: self.opacity.value_at(time).unwrap_or(look.opacity),
            ..look
        }
    }

    /// Turns the change from the look shown at `time` to `wanted` into
    /// keyframes where the property has them, and returns the clip's own
    /// look with the rest of the change.
    pub(crate) fn edit_look(&mut self, own: Look, wanted: Look, time: f64) -> Look {
        fn write<T: Between + PartialEq>(curve: &mut Curve<T>, time: f64, own: T, wanted: T) -> T {
            match curve.value_at(time) {
                None => wanted,
                Some(shown) => {
                    if shown != wanted {
                        curve.set(time, wanted);
                    }
                    own
                }
            }
        }
        Look {
            zoom: write(&mut self.zoom, time, own.zoom, wanted.zoom),
            offset: write(&mut self.offset, time, own.offset, wanted.offset),
            rotation: write(&mut self.rotation, time, own.rotation, wanted.rotation),
            opacity: write(&mut self.opacity, time, own.opacity, wanted.opacity),
            ..wanted
        }
    }

    /// Pins the property where it is at `time`.
    pub(crate) fn add(&mut self, property: Property, time: f64, look: &Look, volume: f32) {
        fn pin<T: Between>(curve: &mut Curve<T>, time: f64, own: T) {
            curve.set(time, curve.value_at(time).unwrap_or(own));
        }
        match property {
            Property::Zoom => pin(&mut self.zoom, time, look.zoom),
            Property::Offset => pin(&mut self.offset, time, look.offset),
            Property::Rotation => pin(&mut self.rotation, time, look.rotation),
            Property::Opacity => pin(&mut self.opacity, time, look.opacity),
            Property::Volume => pin(&mut self.volume, time, volume),
        }
    }

    /// Removes a keyframe. The last one leaves its value to the clip, so
    /// the picture doesn't jump.
    pub(crate) fn remove(&mut self, property: Property, time: f64, look: &mut Look, volume: &mut f32) -> bool {
        fn take<T: Between>(curve: &mut Curve<T>, time: f64, own: &mut T) -> bool {
            let Some(value) = curve.remove(time) else {
                return false;
            };
            if curve.is_empty() {
                *own = value;
            }
            true
        }
        match property {
            Property::Zoom => take(&mut self.zoom, time, &mut look.zoom),
            Property::Offset => take(&mut self.offset, time, &mut look.offset),
            Property::Rotation => take(&mut self.rotation, time, &mut look.rotation),
            Property::Opacity => take(&mut self.opacity, time, &mut look.opacity),
            Property::Volume => take(&mut self.volume, time, volume),
        }
    }

    pub(crate) fn shift(&mut self, property: Property, from: f64, to: f64) -> bool {
        curve!(self, property, curve => curve.shift(from, to))
    }

    pub(crate) fn set_easing(&mut self, property: Property, time: f64, easing: Easing) -> bool {
        curve!(self, property, curve => curve.set_easing(time, easing))
    }

    /// Moves every keyframe in time: the clip's start or speed changed.
    pub(crate) fn retime(&mut self, change: impl Fn(f64) -> f64) {
        for property in Property::ALL {
            curve!(self, property, curve => curve.retime(&change));
        }
    }

    /// After a cut: drops what the clip can't reach, and gives back to it
    /// the properties that don't move anymore.
    pub(crate) fn settle(&mut self, duration: f64, look: &mut Look, volume: &mut f32) {
        look.zoom = self.zoom.settle(duration).unwrap_or(look.zoom);
        look.offset = self.offset.settle(duration).unwrap_or(look.offset);
        look.rotation = self.rotation.settle(duration).unwrap_or(look.rotation);
        look.opacity = self.opacity.settle(duration).unwrap_or(look.opacity);
        *volume = self.volume.settle(duration).unwrap_or(*volume);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(keys: &[(f64, f32)]) -> Curve<f32> {
        let mut curve = Curve::default();
        for (time, value) in keys {
            curve.set(*time, *value);
        }
        curve
    }

    #[test]
    fn values_hold_outside_and_ease_between() {
        let mut zoom = curve(&[(3.0, 2.0), (1.0, 1.0)]);
        assert_eq!([0.0, 1.0, 2.0, 3.0, 9.0].map(|t| zoom.value_at(t).unwrap()), [1.0, 1.0, 1.5, 2.0, 2.0]);
        assert!(zoom.set_easing(1.0, Easing::EaseIn));
        assert_eq!(zoom.value_at(2.0), Some(1.25));
        assert_eq!(curve(&[]).value_at(1.0), None);
        for easing in Easing::ALL {
            assert_eq!((easing.apply(0.0), easing.apply(1.0)), (0.0, 1.0), "{easing:?}");
        }
    }

    #[test]
    fn keys_move_and_replace_each_other() {
        let mut zoom = curve(&[(1.0, 1.0), (2.0, 5.0), (3.0, 3.0)]);
        assert!(zoom.shift(1.0, 3.0));
        assert_eq!(zoom.keys().iter().map(|k| (k.time, k.value)).collect::<Vec<_>>(), [(2.0, 5.0), (3.0, 1.0)]);
        assert!(!zoom.shift(1.0, 0.0));
    }

    #[test]
    fn a_cut_keeps_only_what_moves() {
        // Between keyframes on both sides, both stay.
        let mut across = curve(&[(-4.0, 9.0), (-1.0, 1.0), (5.0, 2.0), (8.0, 9.0)]);
        assert_eq!(across.settle(2.0), None);
        assert_eq!(across, curve(&[(-1.0, 1.0), (5.0, 2.0)]));
        // After the last one the value just stays.
        let mut after = curve(&[(-3.0, 1.0), (-1.0, 4.0)]);
        assert_eq!(after.settle(2.0), Some(4.0));
        assert!(after.is_empty());
    }

    #[test]
    fn an_edit_becomes_a_keyframe_only_where_there_are_some() {
        let mut keys = Keyframes::default();
        let own = Look::default();
        keys.add(Property::Zoom, 0.0, &own, 1.0);
        let shown = keys.look_at(own, 2.0);
        let own = keys.edit_look(own, Look { zoom: 2.0, opacity: 0.5, ..shown }, 2.0);
        assert_eq!((own.zoom, own.opacity), (1.0, 0.5));
        assert_eq!(keys.look_at(own, 1.0).zoom, 1.5);
        assert!(!keys.has(Property::Opacity) && !keys.has(Property::Offset));
    }
}
