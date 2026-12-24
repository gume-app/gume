//! From a small matte to a clean cut at the picture's own size: the edge
//! moves to where the picture has one (a guided filter), and the colors of
//! the old background are taken out of its half-transparent pixels.

use media::VideoFrame;

use super::Cutout;
use super::matte::Matte;
use crate::pixels::{Pixels, shrink, spread};

/// The longer side of the small copy the edges are worked out on, and of
/// that for pictures up to `SMALL`: a preview has to keep up.
const LONGEST: f32 = 512.0;
const LONGEST_OF_SMALL: f32 = 384.0;
const SMALL: usize = 1280;
/// How far from the matte's edge the picture's may be, in its pixels.
const RADIUS: usize = 5;
/// Contrast (squared) under which an edge in the picture is only noise.
const NOISE: f32 = 4e-4;
/// How much more person a pixel can be than the matte around it, as a
/// factor, and how much more background. The first is less: things behind
/// have edges the matte would follow.
const REACH: (f32, f32) = (2.0, 3.0);
/// How far around the colors of person and background are looked for, and
/// how far an edge can be moved or softened, in its pixels.
const AROUND: usize = 6;

/// One pixel of the small copy: how the matte follows from the picture's
/// colors there (three factors and a constant), the person's color and the
/// background's nearby, how much is person all around, and how much of the
/// matte there was before.
type Cell = [f32; 12];

/// Makes everything but the people see-through.
pub(crate) fn cut_out(frame: &mut VideoFrame, matte: Matte, cutout: &Cutout) {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let longer = width.max(height);
    let longest = if longer > SMALL { LONGEST } else { LONGEST_OF_SMALL };
    let scale = (longest / longer as f32).min(1.0);
    let small = |side: usize| ((side as f32 * scale).round() as usize).max(1);
    let whole = (small(width), small(height));
    let Some(area) = Area::of(&matte, whole) else {
        frame.bgra.fill(0);
        return;
    };
    let copy = shrink(Pixels { bgra: &frame.bgra, width, height }, whole.0, whole.1);
    let guide: Vec<[f32; 3]> = copy
        .chunks_exact(whole.0 * 4)
        .skip(area.top)
        .take(area.h)
        .flat_map(|line| line[area.left * 4..(area.left + area.w) * 4].chunks_exact(4))
        .map(|pixel| [0, 1, 2].map(|c| pixel[c] as f32 / 255.0))
        .collect();
    let shape = Shape::new(cutout);
    let (cells, kinds) = work_out(&guide, matte, &area, &shape);

    let w = area.w;
    let columns: Vec<_> = (0..width).map(|x| within(place(x, width, whole.0), area.left, w)).collect();
    let worth_it = width * height >= 256 * 256;
    spread(&mut frame.bgra, width * 4, worth_it, |y, line| {
        let Some((y0, y1, down)) = within(place(y, height, whole.1), area.top, area.h) else {
            return line.fill(0);
        };
        let (top, bottom) = (&cells[y0 * w..(y0 + 1) * w], &cells[y1 * w..(y1 + 1) * w]);
        let (kinds0, kinds1) = (&kinds[y0 * w..(y0 + 1) * w], &kinds[y1 * w..(y1 + 1) * w]);
        for (pixel, column) in line.chunks_exact_mut(4).zip(&columns) {
            let &Some((x0, x1, across)) = column else {
                pixel.fill(0);
                continue;
            };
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
    let alpha = settle(cell, &color);
    let kept = shape.of(alpha, cell[10]);
    let there = pixel[3] as f32 * kept;
    for c in 0..3 {
        let (person, behind) = (cell[4 + c], cell[7 + c]);
        // What the background doesn't explain is the person's own.
        let own = person + alpha * (color[c] - alpha * person - (1.0 - alpha) * behind);
        pixel[c] = (own * kept * 255.0 + 0.5).min(there).max(0.0) as u8;
    }
    pixel[3] = (there + 0.5) as u8;
}

/// The matte where the picture has `color`, given how much of it there was
/// around, `matte`.
fn follow(cell: &[f32], color: &[f32; 3], matte: f32) -> f32 {
    let alpha = cell[0] * color[0] + cell[1] * color[1] + cell[2] * color[2] + cell[3];
    // Something behind may have the person's colors: far from the matte it
    // is no person, and well inside it no hole.
    let alpha = alpha.min(matte * REACH.0).max(1.0 - (1.0 - matte) * REACH.1);
    // A faint trace of person is a mistake, and so is a faint hole.
    ((alpha - 0.2) / 0.74).clamp(0.0, 1.0)
}

/// The matte in the end: along its edge, a pixel that is partly the color
/// of the background is no more person than its color says. Without this
/// a thin line of old background stays around people.
fn settle(cell: &Cell, color: &[f32; 3]) -> f32 {
    let alpha = follow(cell, color, cell[11]);
    // Well inside, a pixel like the background is only a light or a dark spot.
    let edge = ((0.95 - cell[11]) / 0.15).clamp(0.0, 1.0);
    if alpha <= 0.0 || edge <= 0.0 {
        return alpha;
    }
    let (mut along, mut apart) = (0.0, 0.0);
    for c in 0..3 {
        let (person, behind) = (cell[4 + c], cell[7 + c]);
        along += (color[c] - behind) * (person - behind);
        apart += (person - behind) * (person - behind);
    }
    // Colors too much alike say nothing.
    let sure = ((apart - 0.01) / 0.05).clamp(0.0, 1.0);
    let seen = (along / apart.max(1e-4)).clamp(0.0, 1.0);
    alpha - (alpha - seen).max(0.0) * edge * sure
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
        // Whatever is near the other side goes over to it. Even right at the
        // edge half is, so the first steps are the longest.
        let near_enough = self.edge.abs().sqrt() * 0.9;
        let less = |part: f32, near: f32| part * ((near - near_enough) / 0.2 + 1.0).clamp(0.0, 1.0);
        let moved = if self.edge < 0.0 { less(soft, around) } else { 1.0 - less(1.0 - soft, 1.0 - around) };
        // Sums leave `around` a hair outside.
        moved.clamp(0.0, 1.0)
    }
}

/// Neighbors in the small copy and the weight between them, for one
/// coordinate of the large one.
fn place(at: usize, large: usize, small: usize) -> (usize, usize, f32) {
    let at = ((at as f32 + 0.5) * small as f32 / large as f32 - 0.5).clamp(0.0, (small - 1) as f32);
    let first = at as usize;
    (first, (first + 1).min(small - 1), at - first as f32)
}

/// `place` counted from `start`, in a part `length` long; `None` outside.
fn within(place: (usize, usize, f32), start: usize, length: usize) -> Option<(usize, usize, f32)> {
    let (first, second, between) = place;
    (first >= start && second < start + length).then(|| (first - start, second - start, between))
}

/// The part of the small copy people are in, with room around: the rest
/// needs no work.
struct Area {
    left: usize,
    top: usize,
    w: usize,
    h: usize,
    /// The size of the whole copy.
    whole: (usize, usize),
}

impl Area {
    /// `None` without any people.
    fn of(matte: &Matte, whole: (usize, usize)) -> Option<Self> {
        // So little comes to nothing in `follow`.
        const TRACE: u8 = 10;
        // As far as anything reaches: the filter's two steps, the colors
        // around, and the neighbors looked at.
        const ROOM: usize = 2 * RADIUS + AROUND + 2;
        let there = |alpha: &u8| *alpha > TRACE;
        let (mut left, mut right) = (matte.width, 0);
        let (mut top, mut bottom) = (matte.height, 0);
        for (y, line) in matte.alpha.chunks_exact(matte.width).enumerate() {
            let Some(first) = line.iter().position(there) else { continue };
            left = left.min(first);
            right = right.max(line.iter().rposition(there).unwrap_or(first) + 1);
            top = top.min(y);
            bottom = y + 1;
        }
        if bottom == 0 {
            return None;
        }
        let part = |from: usize, to: usize, of: usize, whole: usize| {
            let start = (from * whole / of).saturating_sub(ROOM);
            (start, ((to * whole).div_ceil(of) + ROOM).min(whole) - start)
        };
        let (left, w) = part(left, right, matte.width, whole.0);
        let (top, h) = part(top, bottom, matte.height, whole.1);
        Some(Self { left, top, w, h, whole })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Background,
    Person,
    Edge,
}

fn work_out(guide: &[[f32; 3]], matte: Matte, area: &Area, shape: &Shape) -> (Vec<Cell>, Vec<Kind>) {
    let (w, h) = (area.w, area.h);
    let mut sums = vec![[0.0f32; 13]; w * h];
    spread(&mut sums, w, true, |y, out| {
        let (y0, y1, down) = place(area.top + y, area.whole.1, matte.height);
        for (x, out) in out.iter_mut().enumerate() {
            let (x0, x1, across) = place(area.left + x, area.whole.0, matte.width);
            let at = |x: usize, y: usize| matte.alpha[y * matte.width + x] as f32 / 255.0;
            let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * across;
            let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * across;
            let p = top + (bottom - top) * down;
            let [b, g, r] = guide[y * w + x];
            *out = [b, g, r, p, b * b, b * g, b * r, g * g, g * r, r * r, b * p, g * p, r * p];
        }
    });
    box_mean(&mut sums, w, h, RADIUS);
    let mattes: Vec<f32> = sums.iter().map(|mean| mean[3]).collect();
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
        for (x, out) in out.iter_mut().enumerate() {
            let color = &guide[at + x];
            let alpha = follow(&factors[at + x], color, mattes[at + x]);
            let person = ((alpha - 0.7) / 0.3).max(0.0) + 1e-3;
            let behind = ((0.3 - alpha) / 0.3).max(0.0) + 1e-3;
            let [b, g, r] = *color;
            *out = [b * person, g * person, r * person, person, b * behind, g * behind, r * behind, behind, alpha];
        }
    });
    box_mean(&mut sides, w, h, AROUND);

    let mut cells: Vec<Cell> = vec![[0.0; 12]; w * h];
    spread(&mut cells, w, true, |y, out| {
        let at = y * w;
        for (x, out) in out.iter_mut().enumerate() {
            let [pb, pg, pr, person, bb, bg, br, behind, around] = sides[at + x];
            let [a, b, c, d] = factors[at + x];
            let (pb, pg, pr) = (pb / person, pg / person, pr / person);
            *out = [a, b, c, d, pb, pg, pr, bb / behind, bg / behind, br / behind, around, mattes[at + x]];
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
        .map(|(cell, color)| {
            let alpha = settle(cell, color);
            let kept = shape.of(alpha, cell[10]);
            // Kept by a looser edge, a pixel still has the wall's color.
            if kept <= 0.004 {
                Kind::Background
            } else if kept.min(alpha) >= 0.996 {
                Kind::Person
            } else {
                Kind::Edge
            }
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
pub(super) fn box_mean<const N: usize>(data: &mut [[f32; N]], w: usize, h: usize, radius: usize) {
    let add = |sum: &mut [f32; N], value: &[f32; N], sign: f32| {
        for (sum, value) in sum.iter_mut().zip(value) {
            *sum += value * sign;
        }
    };
    let across: Vec<f32> = (0..w).map(|x| 1.0 / ((x + radius + 1).min(w) - x.saturating_sub(radius)) as f32).collect();
    let mut rows = vec![[0.0f32; N]; w * h];
    let from = &*data;
    // A matte alone is quicker without threads.
    let worth_it = w * h * N > 256 * 256 * 2;
    spread(&mut rows, w, worth_it, |y, line| {
        let from = &from[y * w..(y + 1) * w];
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
    let from = &rows;
    // In bands, each starting its own sums.
    const BAND: usize = 48;
    spread(data, w * BAND, worth_it, |band, out| {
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

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 200;

    /// How dark (the person) a column of the picture is: the edge, at 100,
    /// is three pixels soft.
    fn there(x: usize) -> f32 {
        ((101.5 - x as f32) / 3.0).clamp(0.0, 1.0)
    }

    /// A dark person on the left of a white wall, found by a network that
    /// is a little off and blurry.
    fn cut(cutout: Cutout) -> Vec<[u8; 4]> {
        let line: Vec<u8> = (0..SIDE).flat_map(|x| {
            let gray = (240.0 - 200.0 * there(x)).round() as u8;
            [gray, gray, gray, 255]
        }).collect();
        let mut frame = VideoFrame { width: SIDE as u32, height: SIDE as u32, bgra: line.repeat(SIDE), time: 0.0 };
        let alpha: Vec<u8> = (0..SIDE).map(|x| ((104.0 - x as f32) / 8.0 * 255.0 + 127.0).clamp(0.0, 255.0) as u8).collect();
        cut_out(&mut frame, Matte { alpha: &alpha.repeat(SIDE), width: SIDE, height: SIDE }, &cutout);
        let row = SIDE * 100 * 4;
        frame.bgra[row..row + SIDE * 4].chunks_exact(4).map(|pixel| pixel.try_into().unwrap()).collect()
    }

    fn kept(line: &[[u8; 4]]) -> f32 {
        line.iter().map(|pixel| pixel[3] as f32 / 255.0).sum()
    }

    #[test]
    fn the_edge_goes_where_the_picture_has_it() {
        let line = cut(Cutout::default());
        assert!((kept(&line) - 101.0).abs() < 2.0, "{}", kept(&line));
        assert_eq!((line[80], line[120]), ([40, 40, 40, 255], [0; 4]));
    }

    #[test]
    fn nothing_of_the_wall_stays_in_the_edge() {
        for pixel in cut(Cutout { softness: 0.5, ..Cutout::default() }) {
            // Premultiplied: a dark person is dark however thin.
            let most = 40.0 + 45.0 * (pixel[3] as f32 / 255.0);
            assert!(pixel[0] as f32 <= most && pixel[0] <= pixel[3], "{pixel:?}");
        }
    }

    #[test]
    fn the_edge_moves_and_softens() {
        let with = |edge, softness| cut(Cutout { edge, softness, ..Cutout::default() });
        let (tight, plain, loose) = (kept(&with(-1.0, 0.3)), kept(&with(0.0, 0.3)), kept(&with(1.0, 0.3)));
        assert!(tight + 1.0 < plain && plain + 2.0 < loose, "{tight} {plain} {loose}");
        let half = |softness| with(0.0, softness).iter().filter(|pixel| (10..245).contains(&pixel[3])).count();
        // What a looser edge adds is not the wall.
        let loose = with(1.0, 0.3);
        assert!(loose.iter().all(|pixel| pixel[0] <= 150));
        assert!(half(0.0) <= half(0.5) && half(0.5) + 4 < half(1.0), "{} {} {}", half(0.0), half(0.5), half(1.0));
    }

    #[test]
    fn someone_in_a_corner_is_cut_out_where_they_are() {
        let (width, height) = (400, 300);
        let inside = |x: usize, y: usize| (300..340).contains(&x) && (200..260).contains(&y);
        let points = || (0..width * height).map(|n| inside(n % width, n / width));
        let bgra = points().flat_map(|dark| if dark { [40, 40, 40, 255] } else { [240, 240, 240, 255] }).collect();
        let alpha: Vec<u8> = points().map(|dark| dark as u8 * 255).collect();
        let mut frame = VideoFrame { width: width as u32, height: height as u32, bgra, time: 0.0 };
        cut_out(&mut frame, Matte { alpha: &alpha, width, height }, &Cutout::default());
        for (at, pixel) in frame.bgra.chunks_exact(4).enumerate() {
            let (x, y) = (at % width, at / width);
            let near = inside(x + 2, y + 2) || inside(x.saturating_sub(2), y.saturating_sub(2));
            if near && !(inside(x + 2, y + 2) && inside(x.saturating_sub(2), y.saturating_sub(2))) {
                continue;
            }
            let corner = (x.abs_diff(300).min(x.abs_diff(340)) < 4) && (y.abs_diff(200).min(y.abs_diff(260)) < 4);
            assert!(corner || (pixel[3] > 250) == inside(x, y), "{x}, {y}: {pixel:?}");
        }
        // Nobody at all.
        cut_out(&mut frame, Matte { alpha: &vec![0; width * height], width, height }, &Cutout::default());
        assert!(frame.bgra.iter().all(|value| *value == 0));
    }
}
