//! The picture plumbing effects, masks and backgrounds share: work spread
//! over threads, resizing and blurring, all in integers on BGRA with
//! premultiplied alpha.

/// Runs `work` on every `row` bytes of `data`, spread over a few threads.
pub fn for_rows(data: &mut [u8], row: usize, work: impl Fn(usize, &mut [u8]) + Sync) {
    // Small pictures aren't worth starting threads for.
    spread(data, row, if data.len() >= 256 * 256 * 4 { 8 } else { 1 }, work);
}

/// `for_rows` for any kind of picture, over `most` threads at most: each
/// makes the others slower, so quick work is better done by few. The last
/// row may be a short one.
pub(crate) fn spread<T: Send>(data: &mut [T], row: usize, most: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let rows = data.len().div_ceil(row);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(most));
    if threads <= 1 || rows == 0 {
        for (y, line) in data.chunks_mut(row).enumerate() {
            work(y, line);
        }
        return;
    }
    let share = rows.div_ceil(threads);
    std::thread::scope(|scope| {
        for (index, part) in data.chunks_mut(share * row).enumerate() {
            let work = &work;
            scope.spawn(move || {
                for (y, line) in part.chunks_mut(row).enumerate() {
                    work(index * share + y, line);
                }
            });
        }
    });
}

const EVEN: u32 = 0x00FF_00FF;

/// `a` to `b` by `weight` 256ths, on all four channels at once.
#[inline(always)]
pub(crate) fn lerp(a: u32, b: u32, weight: u32) -> u32 {
    let mix = |a: u32, b: u32| ((a * (256 - weight) + b * weight + 0x0080_0080) >> 8) & EVEN;
    mix(a & EVEN, b & EVEN) | (mix((a >> 8) & EVEN, (b >> 8) & EVEN) << 8)
}

/// The pixel `index` pixels into `bgra`.
#[inline(always)]
pub(crate) fn pixel(bgra: &[u8], index: usize) -> u32 {
    let at = index * 4;
    u32::from_le_bytes([bgra[at], bgra[at + 1], bgra[at + 2], bgra[at + 3]])
}

/// A picture in memory: BGRA rows and its size.
#[derive(Clone, Copy)]
pub(crate) struct Pixels<'a> {
    pub bgra: &'a [u8],
    pub width: usize,
    pub height: usize,
}

/// Shrinks a picture to `width` x `height` (no larger than it), each new
/// pixel the average of those it covers.
pub(crate) fn shrink(from: Pixels, width: usize, height: usize) -> Vec<u8> {
    let mut out = vec![0; width * height * 4];
    let edges = |parts: usize, size: usize| -> Vec<usize> { (0..=parts).map(|n| n * size / parts).collect() };
    let (columns, lines) = (edges(width, from.width), edges(height, from.height));
    // Each takes about half a millisecond for so many bytes.
    let threads = from.bgra.len().div_ceil(960 * 540 * 2).min(8);
    spread(&mut out, width * 4, threads, |y, out| {
        let lines = lines[y]..lines[y + 1].max(lines[y] + 1);
        // The lines on top of each other first: whole rows at once are quick.
        // So many fit in 16 bits; of more, some will do.
        let lines = lines.clone().step_by(lines.len().div_ceil(257));
        let mut sums = vec![0u16; from.width * 4];
        for line in lines.clone() {
            let row = &from.bgra[line * from.width * 4..(line + 1) * from.width * 4];
            sums.iter_mut().zip(row).for_each(|(sum, value)| *sum += *value as u16);
        }
        // Divides by multiplying: most pixels cover equally many.
        let (mut count, mut share) = (0, 0);
        for (out, span) in out.chunks_exact_mut(4).zip(columns.windows(2)) {
            let columns = span[0]..span[1].max(span[0] + 1);
            if columns.len() * lines.len() != count {
                count = columns.len() * lines.len();
                share = (1 << 40) / count as u64 + 1;
            }
            let mut sum = [count as u32 / 2; 4];
            for pixel in sums[columns.start * 4..columns.end * 4].chunks_exact(4) {
                for (sum, value) in sum.iter_mut().zip(pixel) {
                    *sum += *value as u32;
                }
            }
            for (out, sum) in out.iter_mut().zip(sum) {
                *out = ((sum as u64 * share) >> 40) as u8;
            }
        }
    });
    out
}

/// Fills `out`, `width` pixels across, with the part of a picture that
/// starts at `origin` (in its pixels) and goes on by `step` per pixel out.
/// Smooth, and holding the edges past the picture.
pub(crate) fn resample(from: Pixels, out: &mut [u8], width: usize, origin: (f32, f32), step: (f32, f32)) {
    // Neighbors and the weight between them, for one coordinate.
    let place = |at: usize, origin: f32, step: f32, size: usize| {
        let at = origin + (at as f32 + 0.5) * step - 0.5;
        let fixed = (at.clamp(0.0, (size - 1) as f32) * 256.0 + 0.5) as usize;
        (fixed >> 8, ((fixed >> 8) + 1).min(size - 1), (fixed & 255) as u32)
    };
    let columns: Vec<_> = (0..width).map(|x| place(x, origin.0, step.0, from.width)).collect();
    for_rows(out, width * 4, |y, out| {
        let (y0, y1, down) = place(y, origin.1, step.1, from.height);
        let (top, bottom) = (y0 * from.width, y1 * from.width);
        for (out, &(x0, x1, across)) in out.chunks_exact_mut(4).zip(&columns) {
            let a = lerp(pixel(from.bgra, top + x0), pixel(from.bgra, top + x1), across);
            let b = lerp(pixel(from.bgra, bottom + x0), pixel(from.bgra, bottom + x1), across);
            out.copy_from_slice(&lerp(a, b, down).to_le_bytes());
        }
    });
}

/// Averages each pixel with those up to `radius` away in a square, twice,
/// which comes close to a round blur. For small radii.
fn box_blur(bgra: &mut Vec<u8>, width: usize, height: usize, radius: usize) {
    let mut other = vec![0u8; bgra.len()];
    let count = (radius * 2 + 1) as u32;
    // Divides by `count` by multiplying, rounded.
    let scale = (1 << 16) / count + 1;
    let share = |sum: u32| ((sum * scale + (1 << 15)) >> 16).min(255) as u8;
    for _ in 0..2 {
        let from = &*bgra;
        for_rows(&mut other, width * 4, |y, out| {
            let line = &from[y * width * 4..(y + 1) * width * 4];
            let at = |x: isize, c: usize| line[x.clamp(0, width as isize - 1) as usize * 4 + c] as u32;
            let r = radius as isize;
            let mut sums: [u32; 4] = std::array::from_fn(|c| (-r..=r).map(|x| at(x, c)).sum());
            for (x, out) in out.chunks_exact_mut(4).enumerate() {
                let x = x as isize;
                for c in 0..4 {
                    out[c] = share(sums[c]);
                    sums[c] = sums[c] + at(x + r + 1, c) - at(x - r, c);
                }
            }
        });
        let from = &other;
        for_rows(bgra, width * 4, |y, out| {
            let mut sums = vec![0u32; width * 4];
            for dy in 0..=radius * 2 {
                let line = (y + dy).saturating_sub(radius).min(height - 1) * width * 4;
                for (sum, value) in sums.iter_mut().zip(&from[line..line + width * 4]) {
                    *sum += *value as u32;
                }
            }
            for (out, sum) in out.iter_mut().zip(&sums) {
                *out = share(*sum);
            }
        });
    }
}

/// Blurs a picture over about `radius` pixels. Large blurs work on a
/// smaller copy, so they cost no more than small ones.
pub(crate) fn blur(bgra: &mut Vec<u8>, width: usize, height: usize, radius: f32) {
    if radius < 0.5 {
        return;
    }
    let times = (radius / 4.0).ceil().max(1.0) as usize;
    if times == 1 {
        return box_blur(bgra, width, height, (radius.round() as usize).max(1));
    }
    let (w, h) = (width.div_ceil(times), height.div_ceil(times));
    let mut small = shrink(Pixels { bgra, width, height }, w, h);
    box_blur(&mut small, w, h, ((radius / times as f32).round() as usize).max(1));
    let step = (w as f32 / width as f32, h as f32 / height as f32);
    resample(Pixels { bgra: &small, width: w, height: h }, bgra, width, (0.0, 0.0), step);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_picture_survives_everything() {
        let plain = [10u8, 120, 250, 255].repeat(300 * 280);
        for radius in [1.0, 3.0, 20.0, 90.0] {
            let mut blurred = plain.clone();
            blur(&mut blurred, 300, 280, radius);
            assert!(blurred.iter().zip(&plain).all(|(a, b)| a.abs_diff(*b) <= 1), "{radius}");
        }
        let small = shrink(Pixels { bgra: &plain, width: 300, height: 280 }, 7, 3);
        assert_eq!(small, [10u8, 120, 250, 255].repeat(21));
    }

    #[test]
    fn a_blur_spreads_an_edge_evenly() {
        // Black, then white from the middle.
        let row: Vec<u8> = (0..200).flat_map(|x| [if x < 100 { 0 } else { 255 }; 4]).collect();
        let mut bgra = row.repeat(100);
        blur(&mut bgra, 200, 100, 12.0);
        let at = |x: usize| bgra[(50 * 200 + x) * 4];
        assert!(at(60) == 0 && at(140) == 255);
        assert!((90..110).all(|x| at(x) <= at(x + 1)) && at(100).abs_diff(128) < 24, "{}", at(100));
    }
}
