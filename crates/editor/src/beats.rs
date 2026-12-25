//! Finds the beats of a song, to cut on: how much new sound starts at each
//! moment, the tempo that repeats best in it, then the evenly spaced
//! moments that fit both (Ellis, "Beat tracking by dynamic programming").

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::fft::{Fft, hann};

const RATE: u32 = 11_025;
const WINDOW: usize = 512;
const HOP: usize = 110;
/// Moments per second.
const STEPS: f64 = RATE as f64 / HOP as f64;
const TEMPOS: (f64, f64) = (60.0, 200.0);
/// How strongly beats keep to the tempo.
const TIGHTNESS: f64 = 100.0;

/// The beats' times, in seconds into the file; empty when nothing repeats
/// (silence, a steady tone). Reads the whole file, so call it off the UI
/// thread. `cancel` stops it with an error.
pub fn detect(path: &Path, cancel: &AtomicBool) -> Result<Vec<f64>, String> {
    let read = |error| format!("Could not read the sound: {error}");
    let mut decoder = media::AudioDecoder::open(path, RATE).map_err(read)?;
    let mut onsets = Onsets::new();
    while let Some(samples) = decoder.next_samples().map_err(read)? {
        if cancel.load(Ordering::SeqCst) {
            return Err("Cancelled".into());
        }
        onsets.push(&samples);
    }
    Ok(track(&onsets.levels))
}

/// How much louder each moment is than the one before, over all
/// frequencies.
struct Onsets {
    fft: Fft,
    window: Vec<f32>,
    pending: Vec<f32>,
    before: Vec<f32>,
    levels: Vec<f32>,
}

impl Onsets {
    fn new() -> Self {
        Self {
            fft: Fft::new(WINDOW),
            window: hann(WINDOW),
            // Half a window of silence, so moment 0 is centered on time 0.
            pending: vec![0.0; WINDOW / 2],
            before: vec![0.0; WINDOW / 2],
            levels: Vec::new(),
        }
    }

    fn push(&mut self, samples: &[f32]) {
        self.pending.extend(samples.chunks_exact(2).map(|pair| (pair[0] + pair[1]) * 0.5));
        let mut start = 0;
        while start + WINDOW <= self.pending.len() {
            let mut data: Vec<_> = self.pending[start..start + WINDOW]
                .iter()
                .zip(&self.window)
                .map(|(sample, weight)| (sample * weight, 0.0))
                .collect();
            self.fft.forward(&mut data);
            let mut rise = 0.0;
            for (value, before) in data.iter().zip(&mut self.before) {
                let level = (1.0 + 10.0 * value.0.hypot(value.1)).ln();
                rise += (level - *before).max(0.0);
                *before = level;
            }
            self.levels.push(rise);
            start += HOP;
        }
        self.pending.drain(..start);
    }
}

fn track(levels: &[f32]) -> Vec<f64> {
    let count = levels.len();
    if (count as f64) < STEPS * 2.0 {
        return Vec::new();
    }
    // What stands out of the second around it, in units of its own spread.
    let around = (STEPS / 2.0) as usize;
    let mut sums = vec![0.0f64];
    for &level in levels {
        sums.push(sums[sums.len() - 1] + f64::from(level));
    }
    let mut onsets: Vec<f64> = (0..count)
        .map(|i| {
            let (from, to) = (i.saturating_sub(around), (i + around).min(count));
            (f64::from(levels[i]) - (sums[to] - sums[from]) / (to - from) as f64).max(0.0)
        })
        .collect();
    let spread = (onsets.iter().map(|v| v * v).sum::<f64>() / count as f64).sqrt();
    // A steady sound only flickers.
    if spread < 0.5 {
        return Vec::new();
    }
    onsets.iter_mut().for_each(|v| *v /= spread);

    let Some(period) = tempo(&onsets) else {
        return Vec::new();
    };
    // The best chain of beats ending at each moment, and the beat before.
    let mut scores = onsets.clone();
    let mut previous = vec![None; count];
    let (nearest, furthest) = ((period / 2.0) as usize, (period * 2.0) as usize);
    for i in nearest..count {
        let mut best = (0.0, None);
        for j in i.saturating_sub(furthest)..=i - nearest.max(1) {
            let off = ((i - j) as f64 / period).ln();
            let score = scores[j] - TIGHTNESS * off * off;
            if score > best.0 {
                best = (score, Some(j));
            }
        }
        scores[i] += best.0;
        previous[i] = best.1;
    }
    let tail = count - (period as usize).clamp(1, count);
    let mut at = (tail..count).max_by(|&a, &b| scores[a].total_cmp(&scores[b]));
    let mut beats = Vec::new();
    while let Some(i) = at {
        beats.push(i);
        at = previous[i];
    }
    beats.reverse();
    // Beats before the music starts or after it ends are only guesses.
    let heard = |&i: &usize| onsets[i.saturating_sub(4)..(i + 5).min(count)].iter().any(|&v| v > 0.5);
    let first = beats.iter().position(heard).unwrap_or(beats.len());
    let last = beats.iter().rposition(heard).map_or(first, |last| last + 1);
    beats[first..last].iter().map(|&i| i as f64 / STEPS).collect()
}

/// The moments between beats: the shift at which the onsets best match
/// themselves, preferring everyday tempos (around 120 a minute). `None`
/// when they hardly do: a lone bang, or speech.
fn tempo(onsets: &[f64]) -> Option<f64> {
    let lag = |bpm: f64| STEPS * 60.0 / bpm;
    let (from, to) = (lag(TEMPOS.1) as usize, lag(TEMPOS.0).ceil() as usize);
    let same = |lag: usize| -> f64 {
        onsets.iter().zip(&onsets[lag.min(onsets.len())..]).map(|(a, b)| a * b).sum()
    };
    let score = |lag: usize| {
        let octaves = (STEPS * 60.0 / lag as f64 / 120.0).log2();
        same(lag) * (-0.5 * (octaves / 0.9).powi(2)).exp()
    };
    let best = (from..=to).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(from);
    // How alike the onsets and their shifted selves are, their average left
    // out: any two hisses share that. Must be more than chance gives.
    let count = onsets.len() as f64;
    let mean = onsets.iter().sum::<f64>() / count;
    let alike = (same(best) / (count - best as f64) - mean * mean) / (same(0) / count - mean * mean);
    if alike.is_nan() || alike < (4.0 / count.sqrt()).max(0.05) {
        return None;
    }
    // Between whole moments: the top of the curve through its neighbors.
    let (a, b, c) = (score(best - 1), score(best), score(best + 1));
    let bend = a - 2.0 * b + c;
    Some(best as f64 + if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::WavWriter;

    fn detect_in(name: &str, sound: impl Fn(f64) -> f64) -> Vec<f64> {
        let path = std::env::temp_dir().join(format!("gume-{name}-{}.wav", std::process::id()));
        let samples: Vec<f32> = (0..44_100 * 12).map(|n| sound(f64::from(n) / 44_100.0) as f32).collect();
        let mut wav = WavWriter::create(&path, 44_100, 1).unwrap();
        wav.write(&samples).unwrap();
        wav.finish().unwrap();
        let beats = detect(&path, &AtomicBool::new(false)).unwrap();
        let _ = std::fs::remove_file(path);
        beats
    }

    #[test]
    fn finds_the_beats_of_a_drum() {
        for bpm in [90.0, 128.0] {
            let period = 60.0 / bpm;
            // A drum on each beat from 1 s on, over a quiet tone swelling up.
            let beats = detect_in(&format!("drum{bpm}"), |t| {
                let into = (t - 1.0).rem_euclid(period);
                let drum = if t >= 1.0 { (-into * 30.0).exp() * (into * 180.0 * 6.283).sin() } else { 0.0 };
                drum * 0.7 + (t * 330.0 * 6.283).sin() * 0.05 * t.min(1.0)
            });
            assert!((beats[0] - 1.0).abs() < 0.04, "{bpm}: {beats:?}");
            let expected = (11.0 / period) as usize;
            assert!(beats.len().abs_diff(expected) <= 1, "{bpm}: {} beats", beats.len());
            for beat in beats {
                let off = (beat - 1.0 + period / 2.0).rem_euclid(period) - period / 2.0;
                assert!(off.abs() < 0.04, "{bpm}: {beat} is {off} off");
            }
        }
    }

    #[test]
    fn silence_and_steady_tones_have_none() {
        assert!(detect_in("silence", |_| 0.0).is_empty());
        assert!(detect_in("tone", |t| (t * 440.0 * 6.283).sin() * 0.5).is_empty());
    }

    #[test]
    fn a_hiss_has_none() {
        let seed = std::cell::Cell::new(1u32);
        let hiss = |level: f64| {
            seed.set(seed.get().wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
            (f64::from(seed.get() >> 16) / 32_768.0 - 1.0) * level
        };
        for level in [0.02, 0.3] {
            assert!(detect_in("only-hiss", |_| hiss(level)).is_empty(), "{level}");
        }
        // A drum under it is still found.
        let beats = detect_in("hissy-drum", |t| {
            let into = t.rem_euclid(0.5);
            (-into * 30.0).exp() * (into * 180.0 * 6.283).sin() * 0.7 + hiss(0.02)
        });
        assert!((22..=25).contains(&beats.len()), "{beats:?}");
    }
}
