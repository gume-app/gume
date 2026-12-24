//! What a network gets wrong in ways the matte itself shows: faint ghosts
//! away from anyone, and people it doubts in the middle.

use std::ops::Range;

use super::Quality;
use super::refine::box_mean;

/// From here on the network has no doubt a pixel is a person.
const SURE: u8 = 217;
/// Up to here it is background.
const BEHIND: u8 = 64;
/// Less than this is nothing.
const TRACE: u8 = 10;

/// Takes the ghosts out of the matte of `bgra`, a picture of the same size,
/// and fills the doubts in.
pub(super) fn tidy(alpha: &mut [u8], bgra: &[u8], width: usize, quality: Quality) {
    // The fast one doubts real fingers as well.
    if quality == Quality::Fine {
        clear_threads(alpha, width);
    }
    clear_ghosts(alpha, width);
    fill_doubts(alpha, bgra, width);
}

/// Clears what is both thin and doubtful: the outlines of things behind,
/// which the fine network takes for hair.
fn clear_threads(alpha: &mut [u8], width: usize) {
    // Whatever is no wider than twice this goes in the first step, and the
    // rest comes back in the second.
    const HALF: usize = 3;
    let thick = extreme(&extreme(alpha, width, HALF, u8::min), width, HALF, u8::max);
    for (alpha, thick) in alpha.iter_mut().zip(thick) {
        let sure = (*alpha as f32 - 128.0) / (SURE as f32 - 128.0);
        *alpha = thick + ((*alpha - thick) as f32 * sure.clamp(0.0, 1.0)) as u8;
    }
}

/// The least or the most, as `pick` says, up to `radius` pixels around each.
fn extreme(alpha: &[u8], width: usize, radius: usize, pick: impl Fn(u8, u8) -> u8) -> Vec<u8> {
    let height = alpha.len() / width;
    let mut rows = vec![0; alpha.len()];
    for (y, out) in rows.chunks_exact_mut(width).enumerate() {
        let line = &alpha[y * width..(y + 1) * width];
        for (x, out) in out.iter_mut().enumerate() {
            let near = &line[x.saturating_sub(radius)..(x + radius + 1).min(width)];
            *out = near.iter().copied().reduce(&pick).unwrap_or(0);
        }
    }
    let mut out = rows.clone();
    for (y, out) in out.chunks_exact_mut(width).enumerate() {
        for line in y.saturating_sub(radius)..(y + radius + 1).min(height) {
            let line = &rows[line * width..(line + 1) * width];
            out.iter_mut().zip(line).for_each(|(out, near)| *out = pick(*out, *near));
        }
    }
    out
}

/// Clears each patch without anything surely a person in it. People far
/// away are small, but the network is sure of them.
fn clear_ghosts(alpha: &mut [u8], width: usize) {
    /// Sure pixels under which a patch is all ghost, and from which on it
    /// is a person: between them it fades, so as not to blink.
    const GHOST: f32 = 4.0;
    const PERSON: f32 = 16.0;
    /// A stretch of a line with something in it, and the patch it is of:
    /// the number of an earlier stretch, or its own.
    struct Stretch {
        pixels: Range<usize>,
        sure: usize,
        patch: usize,
    }
    fn patch_of(stretches: &[Stretch], mut n: usize) -> usize {
        while stretches[n].patch != n {
            n = stretches[n].patch;
        }
        n
    }
    let mut stretches: Vec<Stretch> = Vec::new();
    let (mut above, mut line_start) = (0, 0);
    for line in alpha.chunks_exact(width) {
        let first = stretches.len();
        let mut x = 0;
        while let Some(skipped) = line[x..].iter().position(|alpha| *alpha > TRACE) {
            let start = x + skipped;
            let end = line[start..].iter().position(|alpha| *alpha <= TRACE).map_or(width, |length| start + length);
            x = end;
            let pixels = line_start + start..line_start + end;
            let sure = line[start..end].iter().filter(|alpha| **alpha >= SURE).count();
            let own = stretches.len();
            stretches.push(Stretch { pixels: pixels.clone(), sure, patch: own });
            // One patch with whatever it touches in the line above.
            for n in above..first {
                let other = &stretches[n].pixels;
                if other.start + width < pixels.end && pixels.start < other.end + width {
                    let (a, b) = (patch_of(&stretches, n), patch_of(&stretches, own));
                    stretches[a.max(b)].patch = a.min(b);
                }
            }
        }
        (above, line_start) = (first, line_start + width);
    }
    // The first of each patch counts for all of it.
    for n in (0..stretches.len()).rev() {
        let patch = patch_of(&stretches, n);
        if patch != n {
            stretches[patch].sure += stretches[n].sure;
        }
    }
    for (n, stretch) in stretches.iter().enumerate() {
        let sure = stretches[patch_of(&stretches, n)].sure as f32;
        let kept = ((sure - GHOST) / (PERSON - GHOST)).clamp(0.0, 1.0);
        if kept < 1.0 {
            alpha[stretch.pixels.clone()].iter_mut().for_each(|alpha| *alpha = (*alpha as f32 * kept) as u8);
        }
    }
}

/// Makes half-transparent pixels solid where people are all around and no
/// background is near, unless they have its color: a gap between a hand and
/// a face can be as doubtful as an arm.
fn fill_doubts(alpha: &mut [u8], bgra: &[u8], width: usize) {
    const NEAR: usize = 5;
    const AROUND: usize = 16;
    let height = alpha.len() / width;
    let doubtful = |alpha: u8| (BEHIND..SURE).contains(&alpha);
    // How far from any background doubtful pixels are, 0 to 1.
    let mut inside = vec![0.0f32; alpha.len()];
    let behind = |y: usize, out: &mut [[f32; 1]]| {
        out.iter_mut().zip(&alpha[y * width..]).for_each(|(out, alpha)| *out = [(*alpha < BEHIND) as u8 as f32]);
    };
    box_mean((width, height), (NEAR, NEAR), 0, &mut inside, 1, behind, |y, near, out| {
        for ((out, [behind]), alpha) in out.iter_mut().zip(near).zip(&alpha[y * width..]) {
            *out = if doubtful(*alpha) { (1.0 - behind * 20.0).max(0.0) } else { 0.0 };
        }
    });
    let there = |inside: &f32| *inside > 0.0;
    let (Some(first), Some(last)) = (inside.iter().position(there), inside.iter().rposition(there)) else {
        return;
    };
    let color = |at: usize| [0, 1, 2].map(|c| bgra[at * 4 + c] as f32);
    // How much around is surely a person and how much background, each with
    // its colors.
    let sides = |y: usize, out: &mut [[f32; 8]]| {
        for (x, out) in out.iter_mut().enumerate() {
            let at = y * width + x;
            let [b, g, r] = color(at);
            let (sure, behind) = ((alpha[at] >= SURE) as u8 as f32, (alpha[at] < BEHIND) as u8 as f32);
            *out = [sure, b * sure, g * sure, r * sure, behind, b * behind, g * behind, r * behind];
        }
    };
    let (top, bottom) = (first / width, last / width + 1);
    let mut filled = vec![0u8; (bottom - top) * width];
    box_mean((width, height), (AROUND, AROUND), top, &mut filled, 1, sides, |y, around, out| {
        for (x, (out, around)) in out.iter_mut().zip(around).enumerate() {
            let at = y * width + x;
            if inside[at] <= 0.0 {
                continue;
            }
            let color = color(at);
            let (sure, behind) = around.split_at(4);
            let apart =
                |side: &[f32]| (0..3).map(|c| (color[c] - side[c + 1] / side[0].max(1e-3)).powi(2)).sum::<f32>();
            let own = if behind[0] < 1e-3 {
                1.0
            } else {
                let (person, behind) = (apart(sure).sqrt(), apart(behind).sqrt());
                (behind / (person + behind).max(1.0) * 5.0 - 2.0).clamp(0.0, 1.0)
            };
            let share = inside[at] * ((sure[0] - 0.3) / 0.12).clamp(0.0, 1.0) * own;
            *out = ((255 - alpha[at]) as f32 * share) as u8;
        }
    });
    alpha[top * width..].iter_mut().zip(filled).for_each(|(alpha, filled)| *alpha += filled);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 100;

    /// An empty matte with rectangles in it: left, top, right, bottom and
    /// how much of a person.
    fn matte(parts: &[([usize; 4], u8)]) -> Vec<u8> {
        let mut alpha = vec![0; SIDE * SIDE];
        for &([left, top, right, bottom], value) in parts {
            for y in top..bottom {
                alpha[y * SIDE + left..y * SIDE + right].fill(value);
            }
        }
        alpha
    }

    /// Dark people before a light wall, and what is in doubt is dark too.
    fn picture(alpha: &[u8]) -> Vec<u8> {
        alpha.iter().flat_map(|alpha| if *alpha < 50 { [220; 4] } else { [60; 4] }).collect()
    }

    fn tidied(parts: &[([usize; 4], u8)], quality: Quality) -> Vec<u8> {
        let mut alpha = matte(parts);
        let bgra = picture(&alpha);
        tidy(&mut alpha, &bgra, SIDE, quality);
        alpha
    }

    #[test]
    fn outlines_of_things_behind_go() {
        let person = ([10, 20, 50, 100], 255);
        let (outline, finger) = (([50, 30, 80, 34], 110), ([50, 60, 80, 64], 230));
        let parts = [person, outline, finger];
        assert!(tidied(&parts, Quality::Fast) == matte(&parts));
        assert!(tidied(&parts, Quality::Fine) == matte(&[person, finger]));
    }

    #[test]
    fn ghosts_go_and_small_people_stay() {
        let person = ([10, 20, 50, 100], 255);
        let far = ([80, 10, 86, 24], 240);
        // The letter on a wall, and what the network is unsure of but
        // which touches the person.
        let (letter, hair) = (([70, 50, 85, 60], 180), ([20, 15, 40, 20], 120));
        assert!(tidied(&[person, far, letter, hair], Quality::Fast) == matte(&[person, far, hair]));
    }

    #[test]
    fn doubts_inside_a_person_are_filled_and_gaps_are_not() {
        let person = ([10, 10, 90, 100], 255);
        let doubt = ([40, 60, 58, 100], 130);
        assert!(tidied(&[person, doubt], Quality::Fast) == matte(&[person]));
        // Between the fingers the network does see some background.
        let gap = [person, ([40, 60, 46, 90], 90), ([42, 62, 44, 88], 20)];
        assert!(tidied(&gap, Quality::Fast) == matte(&gap));
        // Where it doesn't, the wall's color tells.
        let parts = [person, ([82, 60, 90, 80], 0), ([68, 60, 78, 90], 130)];
        let mut alpha = matte(&parts);
        let mut bgra = picture(&alpha);
        for (pixel, alpha) in bgra.chunks_exact_mut(4).zip(&alpha) {
            if *alpha == 130 {
                pixel.fill(215);
            }
        }
        tidy(&mut alpha, &bgra, SIDE, Quality::Fast);
        assert!(alpha == matte(&parts));
        // The edge stays soft.
        let edge = [person, ([90, 10, 93, 100], 128)];
        assert!(tidied(&edge, Quality::Fast) == matte(&edge));
    }
}
