//! From a small matte to a clean cut at the picture's own size: the edge
//! moves to where the picture has one (a guided filter), and the colors of
//! the old background are taken out of its half-transparent pixels.

use media::VideoFrame;

use super::Cutout;
use super::matte::Matte;
use crate::pixels::{Pixels, shrink, spread};

/// The longer side of the small copy the edges are worked out on.
const LONGEST: f32 = 640.0;
/// How far from the matte's edge the picture's may be, in its pixels.
const RADIUS: usize = 5;
/// Contrast (squared) under which an edge in the picture is only noise.
const NOISE: f32 = 4e-4;
/// How far around the colors of person and background are looked for, and
/// how far an edge can be moved or softened, in its pixels.
const AROUND: usize = 6;

/// One pixel of the small copy: how the matte follows from the picture's
/// colors there (three factors and a constant), the person's color and the
/// background's nearby, and how much is person all around.
type Cell = [f32; 11];

/// Makes everything but the people see-through.
pub(crate) fn cut_out(frame: &mut VideoFrame, matte: Matte, cutout: &Cutout) {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let scale = (LONGEST / width.max(height) as f32).min(1.0);
    let small = |side: usize| ((side as f32 * scale).round() as usize).max(1);
    let (w, h) = (small(width), small(height));
    let guide: Vec<[f32; 3]> = shrink(Pixels { bgra: &frame.bgra, width, height }, w, h)
        .chunks_exact(4)
        .map(|pixel| [0, 1, 2].map(|c| pixel[c] as f32 / 255.0))
        .collect();
    let shape = Shape::new(cutout);
    let (cells, kinds) = work_out(&guide, matte, w, h, &shape);

    let columns: Vec<_> = (0..width).map(|x| place(x, width, w)).collect();
    let worth_it = width * height >= 256 * 256;
    spread(&mut frame.bgra, width * 4, worth_it, |y, line| {
        let (y0, y1, down) = place(y, height, h);
        let (top, bottom) = (&cells[y0 * w..(y0 + 1) * w], &cells[y1 * w..(y1 + 1) * w]);
        let (kinds0, kinds1) = (&kinds[y0 * w..(y0 + 1) * w], &kinds[y1 * w..(y1 + 1) * w]);
        for (pixel, &(x0, x1, across)) in line.chunks_exact_mut(4).zip(&columns) {
            let kind = kinds0[x0];
            if kind == kinds1[x1] && kind != Kind::Edge {
                if kind == Kind::Background {
                    pixel.fill(0);
                }
                continue;
            }
            let cell: Cell = std::array::from_fn(|n| {
                let a = top[x0][n] + (top[x1][n] - top[x0][n]) * across;
                let b = bottom[x0][n] + (bottom[x1][n] - bottom[x0][n]) * across;
                a + (b - a) * down
            });
            cut_pixel(pixel, &cell, &shape);
        }
    });
}

fn cut_pixel(pixel: &mut [u8], cell: &Cell, shape: &Shape) {
    let color = [0, 1, 2].map(|c| pixel[c] as f32 / 255.0);
    let alpha = follow(cell, &color);
    let kept = shape.of(alpha, cell[10]);
    let there = pixel[3] as f32 * kept;
    for c in 0..3 {
        let (person, behind) = (cell[4 + c], cell[7 + c]);
        // What the background doesn't explain is the person's own.
        let own = person + alpha * (color[c] - alpha * person - (1.0 - alpha) * behind);
        pixel[c] = (own * kept * 255.0 + 0.5).clamp(0.0, there) as u8;
    }
    pixel[3] = (there + 0.5) as u8;
}

fn follow(cell: &[f32], color: &[f32; 3]) -> f32 {
    let alpha = cell[0] * color[0] + cell[1] * color[1] + cell[2] * color[2] + cell[3];
    // A faint trace of person is a mistake, and so is a faint hole.
    ((alpha - 0.06) / 0.88).clamp(0.0, 1.0)
}

/// What the settings do to the edge.
struct Shape {
    /// Makes the edge crisper.
    gain: f32,
    /// How much of the edge is a wide, even one.
    feather: f32,
    edge: f32,
}

impl Shape {
    fn new(cutout: &Cutout) -> Self {
        let cutout = cutout.clamped();
        Self {
            gain: 2.2 - 1.2 * (cutout.softness * 2.0).min(1.0),
            feather: (cutout.softness * 2.0 - 1.0).max(0.0),
            edge: cutout.edge,
        }
    }

    /// The final alpha, given how much is person `around`.
    fn of(&self, alpha: f32, around: f32) -> f32 {
        let crisp = ((alpha - 0.5) * self.gain + 0.5).clamp(0.0, 1.0);
        let soft = crisp + (around - crisp) * self.feather;
        // Whatever is near the other side goes over to it.
        let less = |part: f32, near: f32| part * ((near - self.edge.abs() * 0.75) / 0.2 + 1.0).clamp(0.0, 1.0);
        if self.edge < 0.0 { less(soft, around) } else { 1.0 - less(1.0 - soft, 1.0 - around) }
    }
}

/// Neighbors in the small copy and the weight between them, for one
/// coordinate of the large one.
fn place(at: usize, large: usize, small: usize) -> (usize, usize, f32) {
    let at = ((at as f32 + 0.5) * small as f32 / large as f32 - 0.5).clamp(0.0, (small - 1) as f32);
    let first = at as usize;
    (first, (first + 1).min(small - 1), at - first as f32)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Background,
    Person,
    Edge,
}

fn work_out(guide: &[[f32; 3]], matte: Matte, w: usize, h: usize, shape: &Shape) -> (Vec<Cell>, Vec<Kind>) {
    let mut sums = vec![[0.0f32; 13]; w * h];
    spread(&mut sums, w, true, |y, out| {
        let (y0, y1, down) = place(y, h, matte.height);
        for (x, out) in out.iter_mut().enumerate() {
            let (x0, x1, across) = place(x, w, matte.width);
            let at = |x: usize, y: usize| matte.alpha[y * matte.width + x] as f32 / 255.0;
            let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * across;
            let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * across;
            let p = top + (bottom - top) * down;
            let [b, g, r] = guide[y * w + x];
            *out = [b, g, r, p, b * b, b * g, b * r, g * g, g * r, r * r, b * p, g * p, r * p];
        }
    });
    box_mean(&mut sums, w, h, RADIUS);
    let mut factors: Vec<[f32; 4]> = vec![[0.0; 4]; w * h];
    spread(&mut factors, w, true, |y, out| {
        for (out, mean) in out.iter_mut().zip(&sums[y * w..]) {
            *out = fit(mean);
        }
    });
    box_mean(&mut factors, w, h, RADIUS);

    // The colors of each side, from the pixels that are surely on it.
    let mut sides = vec![[0.0f32; 9]; w * h];
    spread(&mut sides, w, true, |y, out| {
        let at = y * w;
        for ((out, factors), color) in out.iter_mut().zip(&factors[at..]).zip(&guide[at..]) {
            let alpha = follow(factors, color);
            let person = ((alpha - 0.7) / 0.3).max(0.0) + 1e-4;
            let behind = ((0.3 - alpha) / 0.3).max(0.0) + 1e-4;
            let [b, g, r] = *color;
            *out = [b * person, g * person, r * person, person, b * behind, g * behind, r * behind, behind, alpha];
        }
    });
    box_mean(&mut sides, w, h, AROUND);

    let mut cells: Vec<Cell> = vec![[0.0; 11]; w * h];
    spread(&mut cells, w, true, |y, out| {
        let at = y * w;
        for ((out, factors), sides) in out.iter_mut().zip(&factors[at..]).zip(&sides[at..]) {
            let [pb, pg, pr, person, bb, bg, br, behind, around] = *sides;
            let [a, b, c, d] = *factors;
            let (pb, pg, pr) = (pb / person, pg / person, pr / person);
            *out = [a, b, c, d, pb, pg, pr, bb / behind, bg / behind, br / behind, around];
        }
    });
    let kinds = kinds(guide, &cells, w, h, shape);
    (cells, kinds)
}

/// The guided filter's fit: which mix of the colors around a pixel comes
/// closest to the matte there.
fn fit(mean: &[f32; 13]) -> [f32; 4] {
    let [b, g, r, p, bb, bg, br, gg, gr, rr, bp, gp, rp] = *mean;
    // How the colors vary together, and with the matte.
    let (bb, bg, br) = (bb - b * b + NOISE, bg - b * g, br - b * r);
    let (gg, gr, rr) = (gg - g * g + NOISE, gr - g * r, rr - r * r + NOISE);
    let (bp, gp, rp) = (bp - b * p, gp - g * p, rp - r * p);
    // That matrix inverted, by its cofactors.
    let (c0, c1, c2) = (gg * rr - gr * gr, br * gr - bg * rr, bg * gr - br * gg);
    let (c3, c4, c5) = (bb * rr - br * br, bg * br - bb * gr, bb * gg - bg * bg);
    let whole = bb * c0 + bg * c1 + br * c2;
    let x = (c0 * bp + c1 * gp + c2 * rp) / whole;
    let y = (c1 * bp + c3 * gp + c4 * rp) / whole;
    let z = (c2 * bp + c4 * gp + c5 * rp) / whole;
    [x, y, z, p - x * b - y * g - z * r]
}

/// Which parts need no work: all person or all background, and so are
/// their neighbors.
fn kinds(guide: &[[f32; 3]], cells: &[Cell], w: usize, h: usize, shape: &Shape) -> Vec<Kind> {
    let own: Vec<Kind> = cells
        .iter()
        .zip(guide)
        .map(|(cell, color)| match shape.of(follow(cell, color), cell[10]) {
            alpha if alpha <= 0.004 => Kind::Background,
            alpha if alpha >= 0.996 => Kind::Person,
            _ => Kind::Edge,
        })
        .collect();
    let mut kinds = vec![Kind::Edge; w * h];
    spread(&mut kinds, w, true, |y, out| {
        let lines = y.saturating_sub(1)..(y + 2).min(h);
        for (x, out) in out.iter_mut().enumerate() {
            let kind = own[y * w + x];
            let columns = x.saturating_sub(1)..(x + 2).min(w);
            let same = |line: usize| own[line * w + columns.start..line * w + columns.end].iter().all(|k| *k == kind);
            if lines.clone().all(same) {
                *out = kind;
            }
        }
    });
    kinds
}

/// Replaces each pixel by the average of those up to `radius` away in a
/// square, at the same cost for every radius.
fn box_mean<const N: usize>(data: &mut [[f32; N]], w: usize, h: usize, radius: usize) {
    let add = |sum: &mut [f32; N], value: &[f32; N], sign: f32| {
        for (sum, value) in sum.iter_mut().zip(value) {
            *sum += value * sign;
        }
    };
    let across: Vec<f32> = (0..w).map(|x| 1.0 / ((x + radius + 1).min(w) - x.saturating_sub(radius)) as f32).collect();
    spread(data, w, true, |_, line| {
        let from = line.to_vec();
        let mut sum = [0.0f32; N];
        from[..radius.min(w)].iter().for_each(|value| add(&mut sum, value, 1.0));
        for (x, out) in line.iter_mut().enumerate() {
            if x + radius < w {
                add(&mut sum, &from[x + radius], 1.0);
            }
            *out = sum.map(|sum| sum * across[x]);
            if x >= radius {
                add(&mut sum, &from[x - radius], -1.0);
            }
        }
    });
    let from = data.to_vec();
    // In bands, each starting its own sums.
    const BAND: usize = 48;
    spread(data, w * BAND, true, |band, out| {
        let mut sums = vec![[0.0f32; N]; w];
        let take = |line: usize, sign: f32, sums: &mut Vec<[f32; N]>| {
            sums.iter_mut().zip(&from[line * w..]).for_each(|(sum, value)| add(sum, value, sign));
        };
        let start = band * BAND;
        for line in start.saturating_sub(radius)..(start + radius).min(h) {
            take(line, 1.0, &mut sums);
        }
        for (n, out) in out.chunks_exact_mut(w).enumerate() {
            let y = start + n;
            if y + radius < h {
                take(y + radius, 1.0, &mut sums);
            }
            let share = 1.0 / ((y + radius + 1).min(h) - y.saturating_sub(radius)) as f32;
            for (out, sum) in out.iter_mut().zip(&sums) {
                *out = sum.map(|sum| sum * share);
            }
            if y >= radius {
                take(y - radius, -1.0, &mut sums);
            }
        }
    });
}
