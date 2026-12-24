//! Finding the people: the networks, the mattes they gave lately, and
//! keeping those steady from one picture to the next.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use media::VideoFrame;
use rten::{Model, ModelOptions, NodeId, OpRegistry, op_registry};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;

use super::tidy::tidy;
use super::{FINE_MODEL_MISSING, Quality};
use crate::pixels::{Pixels, resample, shrink, spread};

/// MediaPipe's selfie segmentation, Apache-2.0: see `models/README.md`.
static FAST_MODEL: &[u8] = include_bytes!("../../models/selfie.onnx");
/// The side of the square the fast model looks at, whatever the shape.
const FAST_SIDE: usize = 256;
/// About how many pixels the fine model looks at, in the picture's shape.
const FINE_PIXELS: f64 = 512.0 * 288.0;

/// Mattes kept: enough to go back and forth over a cut, or show the same
/// pictures at another size.
const KEPT: usize = 24;
/// A picture is steadied against those up to this long before it, in
/// seconds of the file.
const REACH: f64 = 0.2;
/// Against how many of them.
const NEIGHBORS: usize = 2;
/// How far apart pictures looked at only to steady the next one are.
const LEAD_IN: f64 = 1.0 / 30.0;

/// How much of each pixel is a person, in 255ths, for a whole picture.
#[derive(Clone, Copy)]
pub(crate) struct Matte<'a> {
    pub alpha: &'a [u8],
    pub width: usize,
    pub height: usize,
}

struct Net {
    model: Model,
    input: NodeId,
    output: NodeId,
    quality: Quality,
}

/// Only what the two models are made of, to keep the app small.
fn operators() -> OpRegistry {
    op_registry!(
        Add,
        BatchNormalization,
        Clip,
        Concat,
        Conv,
        ConvTranspose,
        Expand,
        Gather,
        GlobalAveragePool,
        HardSwish,
        InstanceNormalization,
        MatMul,
        Mul,
        ReduceMean,
        Relu,
        Reshape,
        Resize,
        Shape,
        Sigmoid,
        Slice,
        Unsqueeze
    )
}

impl Net {
    fn new(model: Result<Model, rten::LoadError>, quality: Quality) -> Result<Self, String> {
        let model = model.map_err(|error| format!("Could not load the background removal model: {error}"))?;
        let (Some(&input), Some(&output)) = (model.input_ids().first(), model.output_ids().first()) else {
            return Err("The background removal model is not what it should be".into());
        };
        Ok(Self { model, input, output, quality })
    }

    fn fast() -> Result<&'static Self, String> {
        static NET: OnceLock<Result<Net, String>> = OnceLock::new();
        let load = || Self::new(ModelOptions::with_ops(operators()).load_static_slice(FAST_MODEL), Quality::Fast);
        NET.get_or_init(load).as_ref().map_err(Clone::clone)
    }

    fn fine() -> Result<Self, String> {
        let Some(file) = Quality::Fine.download().filter(|file| file.is_downloaded()) else {
            return Err(FINE_MODEL_MISSING.into());
        };
        Self::new(ModelOptions::with_ops(operators()).load_file(file.path()), Quality::Fine)
    }

    /// Finds the people in a picture of the size `looked_at` gives.
    fn run(&self, seen: Pixels) -> Result<Vec<u8>, String> {
        let failed = |error: String| format!("Could not remove the background: {error}");
        let count = seen.width * seen.height;
        // 0 to 1 for the fast model, -1 to 1 for the other.
        let (scale, shift) = match self.quality {
            Quality::Fast => (1.0 / 255.0, 0.0),
            Quality::Fine => (2.0 / 255.0, -1.0),
        };
        let mut planes = Vec::with_capacity(count * 3);
        for channel in [2, 1, 0] {
            planes.extend(seen.bgra.chunks_exact(4).map(|pixel| pixel[channel] as f32 * scale + shift));
        }
        let input = NdTensor::from_data([1, 3, seen.height, seen.width], planes);
        let [output] = self
            .model
            .run_n(vec![(self.input, input.into())], [self.output], None)
            .map_err(|error| failed(error.to_string()))?;
        let output: rten_tensor::Tensor<f32> = output.try_into().map_err(|_| failed("odd output".into()))?;
        let alpha: Vec<u8> = output.iter().map(|value| (value * 255.0 + 0.5) as u8).collect();
        if alpha.len() == count { Ok(alpha) } else { Err(failed("odd output size".into())) }
    }
}

/// The size a picture is looked at, given its own.
fn looked_at(quality: Quality, width: usize, height: usize) -> (usize, usize) {
    match quality {
        Quality::Fast => (FAST_SIDE, FAST_SIDE),
        Quality::Fine => {
            let scale = (FINE_PIXELS / (width * height) as f64).sqrt();
            // The network halves it five times over.
            let side = |length: usize| ((length as f64 * scale / 32.0).round() as usize).clamp(3, 48) * 32;
            (side(width), side(height))
        }
    }
}

fn resized(from: Pixels, width: usize, height: usize) -> Vec<u8> {
    if width <= from.width && height <= from.height {
        return shrink(from, width, height);
    }
    let mut out = vec![0; width * height * 4];
    let step = (from.width as f32 / width as f32, from.height as f32 / height as f32);
    resample(from, &mut out, width, (0.0, 0.0), step);
    out
}

/// A picture the network has looked at.
struct Seen {
    path: PathBuf,
    quality: Quality,
    /// Seconds into the file.
    time: f64,
    size: (usize, usize),
    /// What it looked at, to tell what moved.
    bgra: Vec<u8>,
    raw: Vec<u8>,
    /// The matte in the end, once the picture itself was asked for.
    steady: Option<Vec<u8>>,
}

/// Gives the mattes of pictures, never looking at one twice while it
/// remembers it.
pub(crate) struct Mattes {
    /// Uses the quality clips ask for, not always the fast one.
    chosen: bool,
    fine: Option<Net>,
    /// Last used first.
    seen: VecDeque<Seen>,
    /// How many pictures the networks looked at.
    #[cfg(test)]
    pub runs: usize,
}

impl Mattes {
    pub fn new(chosen: bool) -> Self {
        Self {
            chosen,
            fine: None,
            seen: VecDeque::new(),
            #[cfg(test)]
            runs: 0,
        }
    }

    fn quality(&self, wanted: Quality) -> Quality {
        if self.chosen { wanted } else { Quality::Fast }
    }

    /// Moments to `look` at before the one at `time`, so that a picture
    /// jumped to is as steady as one played up to. Empty while playing.
    pub fn lead_in(&self, path: &Path, time: f64, reversed: bool, wanted: Quality) -> Vec<f64> {
        let quality = self.quality(wanted);
        let way = if reversed { -1.0 } else { 1.0 };
        // The picture shown at a moment began a little before it.
        let same = if reversed { -0.9 * LEAD_IN } else { -1e-3 };
        // One already steadied: this very picture, or one just before it. A
        // picture only looked at to steady others has none before itself.
        let near = |seen: &Seen| {
            let ago = (time - seen.time) * way;
            seen.steady.is_some() && (same..REACH).contains(&ago) && seen.quality == quality && seen.path == path
        };
        if self.seen.iter().any(near) {
            return Vec::new();
        }
        (1..=NEIGHBORS).rev().map(|n| time - n as f64 * LEAD_IN * way).filter(|time| *time >= 0.0).collect()
    }

    /// Looks at a picture, unless it was seen. It is first in line after.
    pub fn look(&mut self, path: &Path, frame: &VideoFrame, wanted: Quality) -> Result<(), String> {
        let quality = self.quality(wanted);
        let same = |seen: &Seen| (seen.time - frame.time).abs() < 1e-4 && seen.quality == quality && seen.path == path;
        if let Some(at) = self.seen.iter().position(same) {
            let seen = self.seen.remove(at).expect("just found");
            self.seen.push_front(seen);
            return Ok(());
        }
        let net = match quality {
            Quality::Fast => Net::fast()?,
            Quality::Fine => match &mut self.fine {
                Some(net) => net,
                none => none.insert(Net::fine()?),
            },
        };
        let (width, height) = (frame.width as usize, frame.height as usize);
        let size = looked_at(quality, width, height);
        let bgra = resized(Pixels { bgra: &frame.bgra, width, height }, size.0, size.1);
        let raw = net.run(Pixels { bgra: &bgra, width: size.0, height: size.1 })?;
        #[cfg(test)]
        {
            self.runs += 1;
        }
        self.seen.truncate(KEPT - 1);
        self.seen.push_front(Seen { path: path.into(), quality, time: frame.time, size, bgra, raw, steady: None });
        Ok(())
    }

    /// The matte for `frame`, steadied against those shown just before it:
    /// later ones in the file when it plays backwards.
    pub fn matte(
        &mut self,
        path: &Path,
        frame: &VideoFrame,
        reversed: bool,
        wanted: Quality,
    ) -> Result<Matte<'_>, String> {
        self.look(path, frame, wanted)?;
        let (first, rest) = self.seen.make_contiguous().split_first_mut().expect("just looked at");
        let size = first.size;
        if first.steady.is_none() {
            let ago = |seen: &Seen| (first.time - seen.time) * if reversed { -1.0 } else { 1.0 };
            let mut before: Vec<&Seen> = rest
                .iter()
                .filter(|seen| seen.quality == first.quality && seen.path == first.path && seen.size == size)
                .filter(|seen| ago(seen) > 0.0 && ago(seen) < REACH)
                .collect();
            before.sort_by(|a, b| ago(a).total_cmp(&ago(b)));
            before.truncate(NEIGHBORS);
            let mut alpha = steady(first, &before);
            tidy(&mut alpha, &first.bgra, size.0, first.quality);
            first.steady = Some(alpha);
        }
        let alpha = first.steady.as_ref().expect("just made");
        Ok(Matte { alpha, width: size.0, height: size.1 })
    }
}

/// The matte of `now` averaged with those `before` it, where the picture
/// did not move: only the network changed its mind there.
fn steady(now: &Seen, before: &[&Seen]) -> Vec<u8> {
    let width = now.size.0;
    let still: Vec<Vec<u8>> = before.iter().map(|seen| stillness(now, seen)).collect();
    let mut out = now.raw.clone();
    spread(&mut out, width, true, |y, out| {
        for (x, out) in out.iter_mut().enumerate() {
            let at = y * width + x;
            let (mut sum, mut weight) = (*out as u32 * 255, 255);
            for (seen, still) in before.iter().zip(&still) {
                sum += seen.raw[at] as u32 * still[at] as u32;
                weight += still[at] as u32;
            }
            *out = ((sum + weight / 2) / weight) as u8;
        }
    });
    out
}

/// How still each pixel is between two pictures: 255 not moving at all, 0
/// moving.
fn stillness(a: &Seen, b: &Seen) -> Vec<u8> {
    /// Differences up to the first are noise; from the second on, movement.
    const NOISE: i32 = 5;
    const MOVES: i32 = 14;
    let (width, height) = a.size;
    let apart: Vec<u8> = a
        .bgra
        .chunks_exact(4)
        .zip(b.bgra.chunks_exact(4))
        .map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0))
        .collect();
    let mut out = vec![0u8; width * height];
    spread(&mut out, width, true, |y, out| {
        let lines = y.saturating_sub(1)..(y + 2).min(height);
        for (x, out) in out.iter_mut().enumerate() {
            let columns = x.saturating_sub(1)..(x + 2).min(width);
            let sum: i32 = lines
                .clone()
                .map(|line| apart[line * width + columns.start..line * width + columns.end].iter().map(|&d| d as i32).sum::<i32>())
                .sum();
            let moved = sum / (lines.len() * columns.len()) as i32;
            *out = ((MOVES - moved) * 255 / (MOVES - NOISE)).clamp(0, 255) as u8;
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gray picture, 8 x 8, all of it `raw` person.
    fn seen(time: f64, gray: u8, raw: u8) -> Seen {
        Seen {
            path: "a.mp4".into(),
            quality: Quality::Fast,
            time,
            size: (8, 8),
            bgra: vec![gray; 8 * 8 * 4],
            raw: vec![raw; 8 * 8],
            steady: None,
        }
    }

    #[test]
    fn only_what_stays_still_is_steadied() {
        let now = seen(1.0, 100, 90);
        // The network wavers over a still picture.
        assert_eq!(steady(&now, &[&seen(0.96, 102, 150), &seen(0.92, 99, 120)]), [120; 64]);
        // Something moved: nothing of what was there stays behind.
        assert_eq!(steady(&now, &[&seen(0.96, 160, 255)]), [90; 64]);
        assert_eq!(steady(&now, &[]), [90; 64]);
    }

    #[test]
    fn only_jumps_look_at_what_was_before() {
        let mut mattes = Mattes::new(false);
        let path = Path::new("a.mp4");
        let mut at = |time: f64, reversed: bool| {
            let times = mattes.lead_in(path, time, reversed, Quality::Fine);
            for time in &times {
                mattes.seen.push_front(seen(*time, 0, 0));
            }
            mattes.seen.push_front(Seen { steady: Some(Vec::new()), ..seen(time, 0, 0) });
            times
        };
        assert_eq!(at(0.0, false), [0.0; 0], "nothing before the start");
        assert_eq!(at(0.04, false), [0.0; 0], "playing");
        assert_eq!(at(5.0, false), [5.0 - 2.0 * LEAD_IN, 5.0 - LEAD_IN]);
        assert_eq!(at(5.0, false), [0.0; 0], "held");
        assert_eq!(at(5.1, false), [0.0; 0], "playing slowly");
        assert_eq!(at(5.35, false).len(), 2, "too far to be steadied by the last");
        assert_eq!(at(5.35 - LEAD_IN, false).len(), 2, "a step back, to one only looked at");
        assert_eq!(at(3.0, false).len(), 2, "back");
        assert_eq!(at(9.0, true), [9.0 + 2.0 * LEAD_IN, 9.0 + LEAD_IN], "backwards");
        assert_eq!(at(8.96, true), [0.0; 0]);
    }

    #[test]
    fn the_fine_model_sees_the_shape_of_the_picture() {
        assert_eq!(looked_at(Quality::Fine, 1080, 1920), (288, 512));
        assert_eq!(looked_at(Quality::Fine, 1920, 1080), (512, 288));
        for (width, height) in [(500, 500), (4000, 100), (3, 900)] {
            let (w, h) = looked_at(Quality::Fine, width, height);
            assert!(w % 32 == 0 && h % 32 == 0 && w * h <= 2 * FINE_PIXELS as usize, "{w}x{h}");
        }
    }
}
