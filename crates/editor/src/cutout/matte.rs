//! Finding the people: the networks, the mattes they gave lately, and
//! keeping those steady from one picture to the next.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use media::VideoFrame;
use rten::{Model, ModelOptions, NodeId, OpRegistry, RunOptions, ThreadPool, ValueOrView, op_registry};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;

use super::tidy::tidy;
use super::{FINE_MODEL_MISSING, Quality};
use crate::pixels::{Pixels, pixel, resample, shrink};
use crate::render::Taken;
use crate::video_track::FrameSource;

/// MediaPipe's selfie segmentation, Apache-2.0: see `models/README.md`.
static FAST_MODEL: &[u8] = include_bytes!("../../models/selfie.onnx");
/// The side of the square the fast model looks at, whatever the shape.
const FAST_SIDE: usize = 256;
/// The threads it runs on: with more it is hardly done sooner, and they
/// spend their time waiting for each other.
const FAST_THREADS: usize = 2;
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
/// Pictures at even steps up to this long, in seconds of the file, are a
/// clip playing fast, or on a slow device.
const STEP: f64 = 0.5;
/// How far apart pictures looked at only to steady the next one are.
const LEAD_IN: f64 = 1.0 / 30.0;

/// In the preview, a picture does with what the network saw in one up to
/// this long away, in seconds of the file, if hardly anything moved between
/// them.
const BORROWS: f64 = 0.1;

/// How much of each pixel is a person, in 255ths, for a whole picture.
#[derive(Clone, Copy)]
pub(crate) struct Matte<'a> {
    pub alpha: &'a [u8],
    /// The picture at the same size.
    pub bgra: &'a [u8],
    pub width: usize,
    pub height: usize,
}

struct Net {
    model: Model,
    input: NodeId,
    output: NodeId,
    quality: Quality,
    /// Where the fast model doubles the size of what it has.
    doublings: Vec<Doubling>,
    /// `None` for as many as there are cores.
    threads: Option<Arc<ThreadPool>>,
}

/// The library takes a fifth of the model's time for doubling pictures, so
/// the model runs in parts, and `doubled` is what goes on between them.
struct Doubling {
    /// What is doubled, and the outcome.
    from: NodeId,
    to: NodeId,
    /// What the part after it takes from the first part besides.
    aside: NodeId,
}

/// The names of these, in the order they run.
const DOUBLINGS: [[&str; 3]; 3] = [
    ["/Mul_1_output_0", "/final_block1/interp/Resize_output_0", "/Add_output_0"],
    ["/final_block1/Add_2_output_0", "/final_block2/interp/Resize_output_0", "/conv3_3/Conv_output_0"],
    ["/final_block2/Add_2_output_0", "/final_block3/interp/Resize_output_0", "/HardSwish_output_0"],
];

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
        let fast = quality == Quality::Fast;
        let doublings = DOUBLINGS.iter().filter(|_| fast).map(|names| {
            let [from, to, aside] = names.map(|name| model.node_id(name));
            Ok(Doubling { from: from?, to: to?, aside: aside? })
        });
        let doublings = doublings.collect::<Result<_, rten::RunError>>().map_err(|error| error.to_string())?;
        let threads = fast.then(|| Arc::new(ThreadPool::with_num_threads(FAST_THREADS)));
        Ok(Self { model, input, output, quality, doublings, threads })
    }

    fn fast() -> Result<&'static Self, String> {
        static NET: OnceLock<Result<Net, String>> = OnceLock::new();
        let load = || {
            let mut options = ModelOptions::with_ops(operators());
            Self::new(options.prepack_weights(true).load_static_slice(FAST_MODEL), Quality::Fast)
        };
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
        let run = |inputs: Vec<(NodeId, ValueOrView)>, outputs: &[NodeId]| {
            let options = RunOptions::default().with_thread_pool(self.threads.clone());
            self.model.run(inputs, outputs, Some(options)).map_err(|error| failed(error.to_string()))
        };
        // Each part ends with what is to be doubled, and the last with the matte.
        let ends: Vec<NodeId> = self.doublings.iter().map(|doubling| doubling.from).chain([self.output]).collect();
        let first: Vec<NodeId> = ends[..1].iter().copied().chain(self.doublings.iter().map(|d| d.aside)).collect();
        let mut asides = run(vec![(self.input, input.into())], &first)?.into_iter();
        let mut output = asides.next().ok_or_else(|| failed("no output".into()))?;
        for ((doubling, aside), end) in self.doublings.iter().zip(asides).zip(&ends[1..]) {
            let small: NdTensor<f32, 4> = output.try_into().map_err(|_| failed("odd output".into()))?;
            let parts = run(vec![(doubling.to, doubled(&small).into()), (doubling.aside, aside.into())], &[*end])?;
            output = parts.into_iter().next().ok_or_else(|| failed("no output".into()))?;
        }
        let output: rten_tensor::Tensor<f32> = output.try_into().map_err(|_| failed("odd output".into()))?;
        let alpha: Vec<u8> = output.iter().map(|value| (value * 255.0 + 0.5) as u8).collect();
        if alpha.len() == count { Ok(alpha) } else { Err(failed("odd output size".into())) }
    }
}

/// Every channel twice as wide and high, each new pixel three quarters the
/// nearest old one and one the next, both across and down.
fn doubled(small: &NdTensor<f32, 4>) -> NdTensor<f32, 4> {
    let [batch, channels, height, width] = small.shape();
    let small = small.to_vec();
    let mut out = Vec::with_capacity(small.len() * 4);
    let mix = |near: f32, far: f32| near * 0.75 + far * 0.25;
    // A line between two, with its ends once more.
    let mut row = vec![0.0; width + 2];
    for channel in small.chunks_exact(height * width) {
        let line = |y: usize| &channel[y * width..(y + 1) * width];
        for y in 0..height {
            for far in [y.saturating_sub(1), (y + 1).min(height - 1)] {
                row[1..].iter_mut().zip(line(y)).zip(line(far)).for_each(|((out, near), far)| *out = mix(*near, *far));
                (row[0], row[width + 1]) = (row[1], row[width]);
                out.extend(row.windows(3).flat_map(|near| [mix(near[1], near[0]), mix(near[1], near[2])]));
            }
        }
    }
    NdTensor::from_data([batch, channels, height * 2, width * 2], out)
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

/// What of a picture the network looks at. Made where the picture is
/// decoded, so that the picture itself needn't wait for the network.
pub(crate) struct Small {
    /// Seconds into the file.
    time: f64,
    size: (usize, usize),
    /// Not there when the picture was looked at before.
    bgra: Option<Vec<u8>>,
}

/// Which pictures were looked at, without the mattes: enough to decide what
/// to decode next while the network is still busy with those before. Goes
/// through the same changes as `Mattes::seen`.
pub(crate) struct Looks {
    chosen: bool,
    /// Last used first.
    seen: VecDeque<Look>,
}

#[derive(Clone)]
struct Look {
    path: Arc<Path>,
    quality: Quality,
    time: f64,
    /// It was shown, not only looked at to steady another.
    shown: bool,
}

impl Looks {
    /// Moments to look at before the one at `time`, so that a picture
    /// jumped to is as steady as one played up to. Empty while playing.
    pub fn lead_in(&self, path: &Path, time: f64, reversed: bool, wanted: Quality) -> Vec<f64> {
        let quality = chosen(self.chosen, wanted);
        let way = if reversed { -1.0 } else { 1.0 };
        // The picture shown at a moment began a little before it.
        let same = if reversed { -0.9 * LEAD_IN } else { -1e-3 };
        // One already steadied: this very picture, or one just before it. A
        // picture only looked at to steady others has none before itself.
        let near = |seen: &Look| {
            let ago = (time - seen.time) * way;
            seen.shown && (same..REACH).contains(&ago) && seen.quality == quality && *seen.path == *path
        };
        if self.seen.iter().any(near) || (!self.chosen && self.plays(path, time, way)) {
            return Vec::new();
        }
        (1..=NEIGHBORS).rev().map(|n| time - n as f64 * LEAD_IN * way).filter(|time| *time >= 0.0).collect()
    }

    /// Whether the last two pictures shown were as far from each other as
    /// the later one is from `time`: then looking at more would only make
    /// the preview fall behind.
    fn plays(&self, path: &Path, time: f64, way: f64) -> bool {
        let shown = self.seen.iter().filter(|seen| seen.shown && *seen.path == *path);
        let mut ago: Vec<f64> = shown.map(|seen| (time - seen.time) * way).filter(|ago| *ago > 0.0).collect();
        ago.sort_by(f64::total_cmp);
        matches!(ago[..], [last, before, ..] if last < STEP && (before - 2.0 * last).abs() < 0.4 * last)
    }

    /// Takes note that `frame` is looked at next, and gives what the network
    /// needs of it. `shown` when the picture itself was asked for.
    pub fn look(&mut self, path: &Path, frame: &VideoFrame, wanted: Quality, shown: bool) -> Small {
        let quality = chosen(self.chosen, wanted);
        let same = |seen: &Look| (seen.time - frame.time).abs() < 1e-4 && seen.quality == quality && *seen.path == *path;
        let size = looked_at(quality, frame.width as usize, frame.height as usize);
        let (mut look, bgra) = match self.seen.iter().position(same) {
            Some(at) => (self.seen.remove(at).expect("just found"), None),
            None => {
                self.seen.truncate(KEPT - 1);
                let look = Look { path: path.into(), quality, time: frame.time, shown: false };
                (look, Some(small_copy(frame, size)))
            }
        };
        look.shown |= shown;
        self.seen.push_front(look);
        Small { time: frame.time, size, bgra }
    }
}

fn small_copy(frame: &VideoFrame, size: (usize, usize)) -> Vec<u8> {
    let from = Pixels { bgra: &frame.bgra, width: frame.width as usize, height: frame.height as usize };
    resized(from, size.0, size.1)
}

/// The preview always does with the fast one.
fn chosen(chosen: bool, wanted: Quality) -> Quality {
    if chosen { wanted } else { Quality::Fast }
}

/// A `Matte` to hand on, while others are worked out.
pub(crate) struct Kept {
    alpha: Arc<Vec<u8>>,
    bgra: Arc<Vec<u8>>,
    size: (usize, usize),
}

impl Kept {
    pub fn matte(&self) -> Matte<'_> {
        Matte { alpha: &self.alpha, bgra: &self.bgra, width: self.size.0, height: self.size.1 }
    }
}

/// A picture, and where the people in it are if its background is to go.
pub(crate) struct Found {
    pub frame: Option<VideoFrame>,
    pub matte: Option<Kept>,
}

/// A picture the network has looked at.
struct Seen {
    path: Arc<Path>,
    quality: Quality,
    /// Seconds into the file.
    time: f64,
    size: (usize, usize),
    /// What it looked at, to tell what moved.
    bgra: Arc<Vec<u8>>,
    raw: Vec<u8>,
    /// `raw` is what the network saw in another picture.
    borrowed: bool,
    /// The matte in the end, once the picture itself was asked for.
    steady: Option<Arc<Vec<u8>>>,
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
    /// Taken for each picture besides, as on a slow device.
    #[cfg(test)]
    pub pause: std::time::Duration,
}

impl Mattes {
    pub fn new(chosen: bool) -> Self {
        Self {
            chosen,
            fine: None,
            seen: VecDeque::new(),
            #[cfg(test)]
            runs: 0,
            #[cfg(test)]
            pause: std::time::Duration::ZERO,
        }
    }

    /// What is remembered, for deciding what to decode.
    pub fn looks(&self) -> Looks {
        let look = |seen: &Seen| Look {
            path: seen.path.clone(),
            quality: seen.quality,
            time: seen.time,
            shown: seen.steady.is_some(),
        };
        Looks { chosen: self.chosen, seen: self.seen.iter().map(look).collect() }
    }

    /// The matte for a source's picture, if its background is to go.
    /// `trouble` is why that can't be done.
    pub fn find(&mut self, source: &FrameSource, taken: Taken, trouble: &mut Option<String>) -> Found {
        let Taken { frame, small, before } = taken;
        let Some(quality) = source.look.cutout.map(|cutout| cutout.quality) else {
            return Found { frame, matte: None };
        };
        for small in before {
            // Trouble comes back with the picture itself.
            let _ = self.look(&source.path, small, None, quality);
        }
        let matte = frame.as_ref().zip(small).and_then(|(frame, small)| {
            let matte = self.matte(&source.path, frame, small, source.reversed, quality);
            matte.map_err(|error| *trouble = Some(error)).ok()
        });
        Found { frame, matte }
    }

    /// Looks at a picture, unless it was seen. It is first in line after.
    /// `frame` is the picture itself, where that is at hand.
    fn look(
        &mut self,
        path: &Path,
        small: Small,
        frame: Option<&VideoFrame>,
        wanted: Quality,
    ) -> Result<(), String> {
        let quality = chosen(self.chosen, wanted);
        let Small { time, size, bgra } = small;
        let same = |seen: &Seen| (seen.time - time).abs() < 1e-4 && seen.quality == quality && *seen.path == *path;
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
        // Forgotten since: only after something failed.
        let Some(bgra) = bgra.or_else(|| frame.map(|frame| small_copy(frame, size))) else {
            return Ok(());
        };
        let near = |seen: &&Seen| {
            let ago = (seen.time - time).abs();
            !self.chosen && !seen.borrowed && ago < BORROWS && seen.quality == quality && *seen.path == *path
        };
        let close = |a: &&Seen, b: &&Seen| (a.time - time).abs().total_cmp(&(b.time - time).abs());
        let lender = self.seen.iter().filter(near).min_by(close).filter(|seen| hardly_moved(&bgra, seen));
        let borrowed = lender.is_some();
        let raw = match lender {
            Some(seen) => seen.raw.clone(),
            None => net.run(Pixels { bgra: &bgra, width: size.0, height: size.1 })?,
        };
        #[cfg(test)]
        {
            self.runs += !borrowed as usize;
            std::thread::sleep(self.pause);
        }
        self.seen.truncate(KEPT - 1);
        let (path, bgra) = (path.into(), Arc::new(bgra));
        self.seen.push_front(Seen { path, quality, time, size, bgra, raw, borrowed, steady: None });
        Ok(())
    }

    /// `matte` for a picture nothing was prepared for.
    #[cfg(test)]
    pub fn matte_of(&mut self, path: &Path, frame: &VideoFrame, wanted: Quality) -> Result<Kept, String> {
        let size = looked_at(chosen(self.chosen, wanted), frame.width as usize, frame.height as usize);
        self.matte(path, frame, Small { time: frame.time, size, bgra: None }, false, wanted)
    }

    /// The matte for `frame`, steadied against those shown just before it:
    /// later ones in the file when it plays backwards.
    pub fn matte(
        &mut self,
        path: &Path,
        frame: &VideoFrame,
        small: Small,
        reversed: bool,
        wanted: Quality,
    ) -> Result<Kept, String> {
        self.look(path, small, Some(frame), wanted)?;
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
            first.steady = Some(Arc::new(alpha));
        }
        let alpha = first.steady.clone().expect("just made");
        Ok(Kept { alpha, bgra: first.bgra.clone(), size })
    }
}

/// The matte of `now` averaged with those `before` it, where the picture
/// did not move: only the network changed its mind there.
fn steady(now: &Seen, before: &[&Seen]) -> Vec<u8> {
    let mut sums: Vec<u32> = now.raw.iter().map(|raw| *raw as u32 * 255).collect();
    let mut weights = vec![255u32; sums.len()];
    for seen in before {
        for (((sum, weight), raw), still) in sums.iter_mut().zip(&mut weights).zip(&seen.raw).zip(stillness(now, seen)) {
            *sum += *raw as u32 * still as u32;
            *weight += still as u32;
        }
    }
    sums.iter().zip(&weights).map(|(sum, weight)| (*sum as f32 / *weight as f32 + 0.5) as u8).collect()
}

/// Whether what the network saw in a picture is as good for another one,
/// `bgra`: nowhere did more move than an edge by about a pixel. Inside a
/// person anything may.
fn hardly_moved(bgra: &[u8], seen: &Seen) -> bool {
    const INSIDE: u8 = 250;
    /// Parts of this side are looked at, and may have so many moving pixels.
    const PART: usize = 16;
    const FEW: usize = 24;
    let width = seen.size.0;
    let mut moved = vec![0; width.div_ceil(PART)];
    for (y, line) in seen.raw.chunks_exact(width).enumerate() {
        if y % PART == 0 {
            moved.fill(0);
        }
        let row = y * width * 4..(y + 1) * width * 4;
        let pixels = bgra[row.clone()].chunks_exact(4).zip(seen.bgra[row].chunks_exact(4));
        for (x, (raw, (a, b))) in line.iter().zip(pixels).enumerate() {
            moved[x / PART] += (*raw < INSIDE && apart(a, b) >= MOVES as i32) as usize;
        }
        if moved.iter().any(|moved| *moved > FEW) {
            return false;
        }
    }
    true
}

/// Differences between pictures up to the first are noise; from the second
/// on, something moved.
const NOISE: usize = 5;
const MOVES: usize = 14;

/// The most that two pixels differ in a channel: in whole numbers, which
/// several pixels at once can be done in.
#[inline(always)]
fn apart(a: &[u8], b: &[u8]) -> i32 {
    let (a, b) = (pixel(a, 0) as i32, pixel(b, 0) as i32);
    let channel = |shift: i32| ((a >> shift & 255) - (b >> shift & 255)).abs();
    channel(0).max(channel(8)).max(channel(16))
}

/// How still each pixel is between two pictures: 255 not moving at all, 0
/// moving.
fn stillness(a: &Seen, b: &Seen) -> Vec<u8> {
    /// By the sum of the differences of nine pixels.
    const STILL: [u8; MOVES * 9 + 1] = {
        let mut still = [255; MOVES * 9 + 1];
        let mut sum = NOISE * 9;
        while sum < still.len() {
            still[sum] = ((MOVES - sum / 9) * 255 / (MOVES - NOISE)) as u8;
            sum += 1;
        }
        still
    };
    let (width, height) = a.size;
    let moved: Vec<u16> = a
        .bgra
        .chunks_exact(4)
        .zip(b.bgra.chunks_exact(4))
        .map(|(a, b)| apart(a, b) as u16)
        .collect();
    // Past the sides, the pixels there once more.
    let line = |y: usize| &moved[y * width..(y + 1) * width];
    let mut sums = vec![0; width + 2];
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        let (above, below) = (line(y.saturating_sub(1)), line((y + 1).min(height - 1)));
        for (((sum, a), b), c) in sums[1..].iter_mut().zip(above).zip(line(y)).zip(below) {
            *sum = a + b + c;
        }
        (sums[0], sums[width + 1]) = (sums[1], sums[width]);
        out.extend(sums.windows(3).map(|near| STILL[((near[0] + near[1] + near[2]) as usize).min(MOVES * 9)]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gray picture, 8 x 8, all of it `raw` person.
    fn seen(time: f64, gray: u8, raw: u8) -> Seen {
        Seen {
            path: Path::new("a.mp4").into(),
            quality: Quality::Fast,
            time,
            size: (8, 8),
            bgra: Arc::new(vec![gray; 8 * 8 * 4]),
            raw: vec![raw; 8 * 8],
            borrowed: false,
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
        let mut looks = Mattes::new(false).looks();
        let path = Path::new("a.mp4");
        let look = |time, shown| Look { path: path.into(), quality: Quality::Fast, time, shown };
        let mut at = |time: f64, reversed: bool| {
            let times = looks.lead_in(path, time, reversed, Quality::Fine);
            for time in &times {
                looks.seen.push_front(look(*time, false));
            }
            looks.seen.push_front(look(time, true));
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
        assert_eq!([20.0, 20.4, 20.8, 21.1].map(|time| at(time, false).len()), [2, 2, 0, 0], "playing fast");
    }

    #[test]
    fn a_picture_borrows_only_where_little_moves() {
        const SIDE: usize = 64;
        let mut before = Seen { size: (SIDE, SIDE), ..seen(1.0, 100, 0) };
        before.bgra = Arc::new(vec![100; SIDE * SIDE * 4]);
        // A person in the left half.
        before.raw = (0..SIDE * SIDE).map(|at| if at % SIDE < SIDE / 2 { 255 } else { 0 }).collect();
        let with = |columns: std::ops::Range<usize>, value: u8| {
            let mut bgra = before.bgra.to_vec();
            for (at, pixel) in bgra.chunks_exact_mut(4).enumerate() {
                if columns.contains(&(at % SIDE)) && at / SIDE < 20 {
                    pixel.fill(value);
                }
            }
            hardly_moved(&bgra, &before)
        };
        assert!(with(0..SIDE, 105), "noise");
        assert!(with(0..SIDE / 2, 200), "the person's own shirt");
        assert!(with(SIDE / 2..SIDE / 2 + 1, 200), "the edge by a pixel");
        assert!(!with(SIDE / 2..SIDE / 2 + 4, 200), "an arm");
        assert!(!with(SIDE - 5..SIDE, 200), "someone coming in");
    }

    #[test]
    fn in_parts_the_model_finds_the_same() {
        let net = Net::fast().unwrap();
        // Blocks of all colors, with a soft dark patch in the middle.
        let bgra: Vec<u8> = (0..FAST_SIDE * FAST_SIDE)
            .flat_map(|at| {
                let (x, y) = (at % FAST_SIDE, at / FAST_SIDE);
                let near = (x.abs_diff(128) + y.abs_diff(150)).min(255);
                [x / 16 * 90 % 256, y / 16 * 70 % 256, (x + y) / 9 * 50 % 256, 255].map(|c| (c * near / 255) as u8)
            })
            .collect();
        let seen = Pixels { bgra: &bgra, width: FAST_SIDE, height: FAST_SIDE };
        let whole = Net::new(ModelOptions::with_ops(operators()).load_static_slice(FAST_MODEL), Quality::Fast);
        let whole = Net { doublings: Vec::new(), ..whole.unwrap() }.run(seen).unwrap();
        assert!(whole.iter().any(|alpha| *alpha > 50) && whole.iter().any(|alpha| *alpha < 10), "nothing to compare");
        assert!(net.run(seen).unwrap().iter().zip(&whole).all(|(a, b)| a.abs_diff(*b) <= 1));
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
