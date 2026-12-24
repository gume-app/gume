//! From a small matte to a clean cut at the picture's own size: the edge
//! moves to where the picture has one (a guided filter), and the colors of
//! the old background are taken out of its half-transparent pixels.

use media::VideoFrame;

use super::Cutout;
use super::matte::Matte;
use crate::pixels::{Pixels, shrink, spread};

/// Pictures up to this long are worked out on the small copy the network
/// looked at: a preview has to keep up. Larger ones on one this long.
const SMALL: usize = 1280;
const LONGEST: f32 = 512.0;
/// How far from the matte's edge the picture's may be, in pixels of a small
/// copy with the picture's shape.
const RADIUS: f32 = 5.0;
/// Contrast (squared) under which an edge in the picture is only noise.
const NOISE: f32 = 4e-4;
/// How much more person a pixel can be than the matte around it, as a
/// factor, and how much more background. The first is less: things behind
/// have edges the matte would follow.
const REACH: (f32, f32) = (2.0, 3.0);
/// How far around the colors of person and background are looked for, and
/// how far an edge can be moved or softened, in pixels of such a copy.
const AROUND: f32 = 6.0;

/// Phones have four quick cores at best.
const THREADS: usize = 4;

/// One pixel of the small copy: how the matte follows from the picture's
/// colors there (three factors and a constant), the person's color and the
/// background's nearby, how much is person all around, and how much of the
/// matte there was before.
type Cell = [f32; 12];

/// A cell with its own alpha, as it follows the picture and as it is kept.
type Worked = (Cell, [f32; 2]);

/// Where the work on one picture is kept, for the next one to use again:
/// asking for it anew each time takes a tenth as long as all the work.
#[derive(Default)]
pub(crate) struct Room {
    fits: Vec<[f32; 5]>,
    follows: Vec<[f32; 6]>,
    cells: Vec<Worked>,
}

/// Makes everything but the people see-through.
pub(crate) fn cut_out(frame: &mut VideoFrame, matte: Matte, cutout: &Cutout, room: &mut Room) {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let longer = width.max(height);
    let (whole, copy);
    let bgra = if longer > SMALL {
        let small = |side: usize| ((side as f32 * LONGEST / longer as f32).round() as usize).max(1);
        whole = (small(width), small(height));
        copy = shrink(Pixels { bgra: &frame.bgra, width, height }, whole.0, whole.1);
        &copy
    } else {
        whole = (matte.width, matte.height);
        matte.bgra
    };
    // The network's copy is a square whatever the shape of the picture.
    let stretch = ((whole.0 * height) as f32 / (whole.1 * width) as f32).sqrt();
    // It is also coarser: as far in the picture is fewer of its pixels.
    let finer = if longer > SMALL { 1.0 } else { 0.88 };
    let reach = |far: f32| [far * finer * stretch, far * finer / stretch].map(|far| (far.round() as usize).max(1));
    let Some(area) = Area::of(&matte, whole, reach(2.0 * RADIUS + AROUND + 2.0)) else {
        frame.bgra.fill(0);
        return;
    };
    let shape = Shape::new(cutout);
    let kinds = work_out(bgra, matte, &area, reach(RADIUS), reach(AROUND), &shape, room);
    let cells = &room.cells;

    let w = area.w;
    // The pixels between each two cells, and how far across they are.
    let mut columns: Vec<(usize, usize, Vec<f32>)> = Vec::with_capacity(w);
    let mut outside = 0;
    for x in 0..width {
        match within(place(x, width, whole.0), area.left, w) {
            Some((x0, x1, across)) => match columns.last_mut() {
                Some((last, _, acrosses)) if *last == x0 => acrosses.push(across),
                _ => columns.push((x0, x1, vec![across])),
            },
            None if columns.is_empty() => outside += 1,
            None => break,
        }
    }
    let threads = if width * height >= 256 * 256 { THREADS } else { 1 };
    spread(&mut frame.bgra, width * 4, threads, |y, line| {
        let Some((y0, y1, down)) = within(place(y, height, whole.1), area.top, area.h) else {
            return line.fill(0);
        };
        let (top, bottom) = (&cells[y0 * w..(y0 + 1) * w], &cells[y1 * w..(y1 + 1) * w]);
        let (kinds0, kinds1) = (&kinds[y0 * w..(y0 + 1) * w], &kinds[y1 * w..(y1 + 1) * w]);
        let (before, mut line) = line.split_at_mut(outside * 4);
        before.fill(0);
        // The cell last worked out, which mostly is the next one's left.
        let (mut at, mut last) = (usize::MAX, [0.0; 12]);
        for (x0, x1, acrosses) in &columns {
            let pixels;
            (pixels, line) = line.split_at_mut(acrosses.len() * 4);
            match kinds0[*x0] {
                Kind::Person if kinds1[*x1] == Kind::Person => {}
                Kind::Background if kinds1[*x1] == Kind::Background => pixels.fill(0),
                _ => {
                    let left = if at == *x0 { last } else { mixed(&top[*x0].0, &bottom[*x0].0, down) };
                    let right = mixed(&top[*x1].0, &bottom[*x1].0, down);
                    (at, last) = (*x1, right);
                    for (pixel, across) in pixels.chunks_exact_mut(4).zip(acrosses) {
                        cut_pixel(pixel, &mixed(&left, &right, *across), &shape);
                    }
                }
            }
        }
        line.fill(0);
    });
}

#[inline(always)]
fn mixed(a: &Cell, b: &Cell, weight: f32) -> Cell {
    let mut cell = *a;
    for (value, other) in cell.iter_mut().zip(b) {
        *value += (other - *value) * weight;
    }
    cell
}

#[inline(always)]
fn cut_pixel(pixel: &mut [u8], cell: &Cell, shape: &Shape) {
    let color = [0, 1, 2].map(|c| pixel[c] as f32 * (1.0 / 255.0));
    let alpha = settle(follow(cell, &color, cell[11]), cell, &color);
    let kept = shape.of(alpha, cell[10]);
    if kept <= 0.0 {
        return pixel.copy_from_slice(&[0; 4]);
    }
    if alpha.min(kept) >= 1.0 {
        return;
    }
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
    ((alpha - 0.2) * (1.0 / 0.74)).clamp(0.0, 1.0)
}

/// The matte in the end, given how it follows the picture there: along its
/// edge, a pixel that is partly the color
/// of the background is no more person than its color says. Without this
/// a thin line of old background stays around people.
fn settle(alpha: f32, cell: &Cell, color: &[f32; 3]) -> f32 {
    // Well inside, a pixel like the background is only a light or a dark spot.
    let edge = ((0.95 - cell[11]) * (1.0 / 0.15)).clamp(0.0, 1.0);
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
    let sure = ((apart - 0.01) * (1.0 / 0.05)).clamp(0.0, 1.0);
    let seen = (along / apart.max(1e-4)).clamp(0.0, 1.0);
    alpha - (alpha - seen).max(0.0) * edge * sure
}

/// What the settings do to the edge.
struct Shape {
    /// Makes the edge crisper.
    gain: f32,
    /// How much of the edge is a wide, even one.
    feather: f32,
    /// Kept only what is so near the person, or with `looser` cut only what
    /// is so near the background. 0 for an edge that stays.
    near_enough: f32,
    looser: bool,
}

impl Shape {
    fn new(cutout: &Cutout) -> Self {
        let cutout = cutout.clamped();
        Self {
            gain: 2.2 - 1.2 * (cutout.softness * 2.0).min(1.0),
            feather: (cutout.softness * 2.0 - 1.0).max(0.0),
            // Even right at the edge half of what is around is on the other
            // side, so the first steps are the longest.
            near_enough: cutout.edge.abs().sqrt() * 0.9,
            looser: cutout.edge > 0.0,
        }
    }

    /// The final alpha, given how much is person `around`.
    fn of(&self, alpha: f32, around: f32) -> f32 {
        let crisp = ((alpha - 0.5) * self.gain + 0.5).clamp(0.0, 1.0);
        if self.feather == 0.0 && self.near_enough == 0.0 {
            return crisp;
        }
        let soft = crisp + (around - crisp) * self.feather;
        // Whatever is near the other side goes over to it.
        let less = |part: f32, near: f32| part * ((near - self.near_enough) / 0.2 + 1.0).clamp(0.0, 1.0);
        let moved = if self.looser { 1.0 - less(1.0 - soft, 1.0 - around) } else { less(soft, around) };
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
    /// `room` is as far as anything reaches across and down: the filter's
    /// two steps, the colors around, and the neighbors looked at.
    fn of(matte: &Matte, whole: (usize, usize), room: [usize; 2]) -> Option<Self> {
        // So little comes to nothing in `follow`.
        const TRACE: u8 = 10;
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
        let part = |from: usize, to: usize, of: usize, whole: usize, room: usize| {
            let start = (from * whole / of).saturating_sub(room);
            (start, ((to * whole).div_ceil(of) + room).min(whole) - start)
        };
        let (left, w) = part(left, right, matte.width, whole.0, room[0]);
        let (top, h) = part(top, bottom, matte.height, whole.1, room[1]);
        Some(Self { left, top, w, h, whole })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Background,
    Person,
    Edge,
}

impl Kind {
    fn of(alpha: f32, kept: f32) -> Self {
        // Kept by a looser edge, a pixel still has the wall's color.
        if kept <= 0.004 {
            Kind::Background
        } else if kept.min(alpha) >= 0.996 {
            Kind::Person
        } else {
            Kind::Edge
        }
    }
}

/// Works out the cells of an area of `bgra`, a small copy, and gives which
/// need no work.
fn work_out(
    bgra: &[u8],
    matte: Matte,
    area: &Area,
    radius: [usize; 2],
    around: [usize; 2],
    shape: &Shape,
    room: &mut Room,
) -> Vec<Kind> {
    let (w, h) = (area.w, area.h);
    // Whatever is left in them is written over.
    let Room { fits, follows, cells } = room;
    fits.resize(w * h, Default::default());
    follows.resize(w * h, Default::default());
    cells.resize(w * h, Default::default());
    let (size, radius, around) = ((w, h), (radius[0], radius[1]), (around[0], around[1]));
    let guide = |y: usize| {
        let start = ((area.top + y) * area.whole.0 + area.left) * 4;
        bgra[start..start + w * 4].chunks_exact(4).map(|pixel| [0, 1, 2].map(|c| pixel[c] as f32 * (1.0 / 255.0)))
    };
    let columns: Vec<_> = (0..w).map(|x| place(area.left + x, area.whole.0, matte.width)).collect();
    let sums = |y: usize, out: &mut [[f32; 13]]| {
        let (y0, y1, down) = place(area.top + y, area.whole.1, matte.height);
        let (top, bottom) = (&matte.alpha[y0 * matte.width..], &matte.alpha[y1 * matte.width..]);
        for ((out, &(x0, x1, across)), [b, g, r]) in out.iter_mut().zip(&columns).zip(guide(y)) {
            let along = |line: &[u8]| line[x0] as f32 + (line[x1] as f32 - line[x0] as f32) * across;
            let p = (along(top) + (along(bottom) - along(top)) * down) * (1.0 / 255.0);
            *out = [b, g, r, p, b * b, b * g, b * r, g * g, g * r, r * r, b * p, g * p, r * p];
        }
    };
    // How the matte follows from the colors, and the matte.
    box_mean(size, radius, 0, fits, THREADS, sums, |_, means, out| {
        for (out, mean) in out.iter_mut().zip(means) {
            let [a, b, c, d] = fit(mean);
            *out = [a, b, c, d, mean[3]];
        }
    });

    // The same steadier, and how much of a person that makes each pixel.
    let factors = |y: usize, out: &mut [[f32; 4]]| {
        out.iter_mut().zip(&fits[y * w..]).for_each(|(out, fit)| *out = [fit[0], fit[1], fit[2], fit[3]]);
    };
    box_mean(size, radius, 0, follows, THREADS, factors, |y, means, out| {
        for (((out, factors), fit), color) in out.iter_mut().zip(means).zip(&fits[y * w..]).zip(guide(y)) {
            let [a, b, c, d] = *factors;
            *out = [a, b, c, d, fit[4], follow(factors, &color, fit[4])];
        }
    });

    // The colors of each side, from the pixels that are surely on it.
    let sides = |y: usize, out: &mut [[f32; 9]]| {
        for ((out, follows), [b, g, r]) in out.iter_mut().zip(&follows[y * w..]).zip(guide(y)) {
            let alpha = follows[5];
            let person = ((alpha - 0.7) * (1.0 / 0.3)).max(0.0) + 1e-3;
            let behind = ((0.3 - alpha) * (1.0 / 0.3)).max(0.0) + 1e-3;
            *out = [b * person, g * person, r * person, person, b * behind, g * behind, r * behind, behind, alpha];
        }
    };
    box_mean(size, around, 0, cells, THREADS, sides, |y, means, out| {
        for (((out, mean), follows), color) in out.iter_mut().zip(means).zip(&follows[y * w..]).zip(guide(y)) {
            let [pb, pg, pr, person, bb, bg, br, behind, around] = *mean;
            let [a, b, c, d, matte, alpha] = *follows;
            let (person, behind) = (1.0 / person, 1.0 / behind);
            let cell = [
                a, b, c, d, pb * person, pg * person, pr * person, bb * behind, bg * behind, br * behind, around, matte,
            ];
            let alpha = settle(alpha, &cell, &color);
            *out = (cell, [alpha, shape.of(alpha, around)]);
        }
    });
    alone(cells.iter().map(|(_, [alpha, kept])| Kind::of(*alpha, *kept)).collect(), w, h)
}

/// The guided filter's fit: which mix of the colors around a pixel comes
/// closest to the matte there.
fn fit(mean: &[f32; 13]) -> [f32; 4] {
    let [b, g, r, p, bb, bg, br, gg, gr, rr, bp, gp, rp] = *mean;
    // All of it person or background: no color changes that.
    if p <= 1e-4 || p >= 1.0 - 1e-4 {
        return [0.0, 0.0, 0.0, p];
    }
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

/// All person or all background only where the neighbors are the same: the
/// parts that need no work.
fn alone(mut rows: Vec<Kind>, w: usize, h: usize) -> Vec<Kind> {
    // Across, then down.
    let same = |a: Kind, b: Kind| if a == b { a } else { Kind::Edge };
    for row in rows.chunks_exact_mut(w) {
        let mut before = row[0];
        for x in 0..w {
            let now = row[x];
            row[x] = same(same(before, now), row[(x + 1).min(w - 1)]);
            before = now;
        }
    }
    let mut kinds = rows.clone();
    for (y, out) in kinds.chunks_exact_mut(w).enumerate() {
        for line in [y.saturating_sub(1), (y + 1).min(h - 1)] {
            out.iter_mut().zip(&rows[line * w..]).for_each(|(out, near)| *out = same(*out, *near));
        }
    }
    kinds
}

/// The averages of what `values` gives for each pixel of a picture, over
/// those up to `radius` away across and down, at the same cost for every
/// radius. `values` fills in a line; `make` turns a line of averages into
/// one of `out`, which begins at line `first`. Only the few lines being
/// added up are kept, so that all of it stays in the processor's cache.
pub(super) fn box_mean<const N: usize, T: Send>(
    (w, h): (usize, usize),
    (across, down): (usize, usize),
    first: usize,
    out: &mut [T],
    threads: usize,
    values: impl Fn(usize, &mut [[f32; N]]) + Sync,
    make: impl Fn(usize, &[[f32; N]], &mut [T]) + Sync,
) {
    let shares: Vec<f32> = (0..w).map(|x| 1.0 / ((x + across + 1).min(w) - x.saturating_sub(across)) as f32).collect();
    // In bands, each starting its own sums.
    const BAND: usize = 64;
    spread(out, w * BAND, threads, |band, out| {
        let start = first + band * BAND;
        let kept = 2 * down + 1;
        let mut lines = vec![[0.0f32; N]; w * kept];
        let mut sums = vec![[0.0f32; N]; w];
        let mut means = vec![[0.0f32; N]; w];
        let mut take = |y: usize, sums: &mut [[f32; N]]| {
            let line = &mut lines[y % kept * w..][..w];
            if y >= start.saturating_sub(down) + kept {
                sums.iter_mut().zip(&*line).for_each(|(sum, old)| (0..N).for_each(|n| sum[n] -= old[n]));
            }
            if y < h {
                values(y, line);
                sums.iter_mut().zip(&*line).for_each(|(sum, new)| (0..N).for_each(|n| sum[n] += new[n]));
            }
        };
        (start.saturating_sub(down)..start + down).for_each(|y| take(y, &mut sums));
        for (y, out) in (start..).zip(out.chunks_exact_mut(w)) {
            take(y + down, &mut sums);
            let share = 1.0 / ((y + down + 1).min(h) - y.saturating_sub(down)) as f32;
            let mut sum = [0.0f32; N];
            sums[..across.min(w)].iter().for_each(|value| (0..N).for_each(|n| sum[n] += value[n]));
            for (x, mean) in means.iter_mut().enumerate() {
                if let Some(value) = sums.get(x + across) {
                    (0..N).for_each(|n| sum[n] += value[n]);
                }
                let share = share * shares[x];
                *mean = sum.map(|sum| sum * share);
                if x >= across {
                    let value = &sums[x - across];
                    (0..N).for_each(|n| sum[n] -= value[n]);
                }
            }
            make(y, &means, out);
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
        let (alpha, bgra) = (alpha.repeat(SIDE), frame.bgra.clone());
        cut_out(&mut frame, Matte { alpha: &alpha, bgra: &bgra, width: SIDE, height: SIDE }, &cutout, &mut Room::default());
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
        let bgra = frame.bgra.clone();
        cut_out(&mut frame, Matte { alpha: &alpha, bgra: &bgra, width, height }, &Cutout::default(), &mut Room::default());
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
        cut_out(&mut frame, Matte { alpha: &vec![0; width * height], bgra: &bgra, width, height }, &Cutout::default(), &mut Room::default());
        assert!(frame.bgra.iter().all(|value| *value == 0));
    }
}
