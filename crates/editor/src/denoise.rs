//! Noise reduction by spectral subtraction: a steady hiss or hum is
//! measured from the quietest moments of the clip, and every frequency is
//! turned down while it carries little more than that.

use crate::fft::{Complex, Fft, hann};
use crate::video_track::AudioSource;

/// Window length, in seconds (rounded to a power of two samples).
const WINDOW: f64 = 0.04;
/// The clip is sampled in this many pieces of this length to learn its
/// noise, so even an hour-long recording starts at once.
const PIECES: usize = 10;
const PIECE: f64 = 0.8;
/// The share of moments, for each frequency, taken as "only noise".
const QUIET: f64 = 0.2;
/// The mean level of random noise next to its 20 % quietest.
const QUIET_TO_MEAN: f32 = 1.876;
/// Below this the file is silent, which says nothing about its noise.
const SILENCE: f32 = 1e-6;

fn window_size(rate: u32) -> usize {
    ((f64::from(rate) * WINDOW) as usize).next_power_of_two().max(64)
}

/// The noise in the whole clip `source` belongs to, by frequency. It is
/// the same wherever playback started, so preview and export match.
pub(crate) fn noise_profile(source: &AudioSource, rate: u32) -> Option<Vec<f32>> {
    let size = window_size(rate);
    let (fft, window) = (Fft::new(size), hann(size));
    let mut decoder = media::AudioDecoder::open(&source.path, rate).ok()?;
    let length = source.clip_length * source.speed;
    let before = source.clip_offset * source.speed;
    let begin = if source.reversed {
        source.source_start + before - length
    } else {
        source.source_start - before
    };
    let begin = begin.max(0.0);
    let pieces = ((length / PIECE).ceil() as usize).clamp(1, PIECES);
    let samples_wanted = (length.min(PIECE) * f64::from(rate)) as usize * 2;

    let mut moments: Vec<Vec<f32>> = Vec::new();
    let mut data = vec![(0.0, 0.0); size];
    for piece in 0..pieces {
        let spare = (length - PIECE).max(0.0);
        let at = begin + spare * piece as f64 / (pieces - 1).max(1) as f64;
        if decoder.seek(at).is_err() {
            continue;
        }
        let mut samples = Vec::with_capacity(samples_wanted);
        while samples.len() < samples_wanted {
            match decoder.next_samples() {
                Ok(Some(more)) => samples.extend(more),
                _ => break,
            }
        }
        samples.truncate(samples_wanted);
        for start in (0..(samples.len() / 2).saturating_sub(size)).step_by(size / 2) {
            let part = &samples[start * 2..(start + size) * 2];
            if part.iter().all(|s| s.abs() < SILENCE) {
                continue;
            }
            load(&mut data, part, &window);
            fft.forward(&mut data);
            moments.push((0..=size / 2).map(|bin| level(&data, bin)).collect());
        }
    }
    if moments.is_empty() {
        return None;
    }
    let quiet = (moments.len() as f64 * QUIET) as usize;
    let mut levels = vec![0.0; moments.len()];
    Some(
        (0..=size / 2)
            .map(|bin| {
                for (level, moment) in levels.iter_mut().zip(&moments) {
                    *level = moment[bin];
                }
                *levels.select_nth_unstable_by(quiet, f32::total_cmp).1 * QUIET_TO_MEAN
            })
            .collect(),
    )
}

/// Both channels at once: left as the real part, right as the imaginary.
fn load(data: &mut [Complex], samples: &[f32], window: &[f32]) {
    for ((value, pair), weight) in data.iter_mut().zip(samples.chunks_exact(2)).zip(window) {
        *value = (pair[0] * weight, pair[1] * weight);
    }
}

/// The two channels' joint level at `bin`.
fn level(data: &[Complex], bin: usize) -> f32 {
    let mirror = data[(data.len() - bin) % data.len()];
    let value = data[bin];
    ((value.0 * value.0 + value.1 * value.1 + mirror.0 * mirror.0 + mirror.1 * mirror.1) * 0.5).sqrt()
}

pub(crate) struct Denoise {
    fft: Fft,
    window: Vec<f32>,
    noise: Vec<f32>,
    strength: f32,
    /// Interleaved stereo waiting for a full window.
    input: Vec<f32>,
    /// Overlapping windows being summed.
    output: Vec<f32>,
    data: Vec<Complex>,
    wanted: Vec<f32>,
    /// Each frequency's level, eased so that leftovers don't chirp.
    gains: Vec<f32>,
    /// Output samples still to drop: the lead-in.
    skip: usize,
}

impl Denoise {
    pub fn new(noise: Vec<f32>, strength: f32) -> Self {
        let size = (noise.len() - 1) * 2;
        let lead = (size - size / 4) * 2;
        Self {
            fft: Fft::new(size),
            window: hann(size),
            strength,
            input: vec![0.0; lead],
            output: vec![0.0; size * 2],
            data: vec![(0.0, 0.0); size],
            wanted: vec![0.0; noise.len()],
            gains: vec![1.0; noise.len()],
            noise,
            skip: lead,
        }
    }

    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        self.input.extend_from_slice(samples);
        let size = self.window.len();
        let hop = size / 4 * 2;
        let mut start = 0;
        while start + size * 2 <= self.input.len() {
            load(&mut self.data, &self.input[start..start + size * 2], &self.window);
            start += hop;
            self.fft.forward(&mut self.data);
            self.reduce();
            self.fft.inverse(&mut self.data);
            for ((pair, value), weight) in
                self.output.chunks_exact_mut(2).zip(&self.data).zip(&self.window)
            {
                // Four overlapping squared Hann windows add up to 1.5.
                pair[0] += value.0 * weight / 1.5;
                pair[1] += value.1 * weight / 1.5;
            }
            let dropped = self.skip.min(hop);
            self.skip -= dropped;
            out.extend_from_slice(&self.output[dropped..hop]);
            self.output.copy_within(hop.., 0);
            let end = self.output.len() - hop;
            self.output[end..].fill(0.0);
        }
        self.input.drain(..start);
    }

    /// The last samples, still inside the overlap.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let silence = vec![0.0; self.window.len() * 2];
        self.push(&silence, out);
    }

    fn reduce(&mut self) {
        let floor = 1.0 - 0.95 * self.strength;
        let subtract = 1.0 + 1.5 * self.strength;
        let last = self.noise.len() - 1;
        for bin in 0..=last {
            let level = level(&self.data, bin).max(1e-9);
            self.wanted[bin] = (1.0 - subtract * self.noise[bin] / level).max(floor);
        }
        for bin in 0..=last {
            let around = &self.wanted[bin.saturating_sub(1)..(bin + 2).min(last + 1)];
            let wanted = around.iter().sum::<f32>() / around.len() as f32;
            // Opens at once for speech, closes slowly behind it.
            let ease = if wanted > self.gains[bin] { 0.7 } else { 0.25 };
            self.gains[bin] += (wanted - self.gains[bin]) * ease;
            let gain = self.gains[bin];
            let mirror = (self.data.len() - bin) % self.data.len();
            for index in [bin, mirror].into_iter().take(if mirror == bin { 1 } else { 2 }) {
                self.data[index].0 *= gain;
                self.data[index].1 *= gain;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::WavWriter;

    const RATE: u32 = 48_000;

    fn source(path: std::path::PathBuf, seconds: f64) -> AudioSource {
        AudioSource {
            path,
            has_audio: true,
            start: 0.0,
            source_start: 0.0,
            duration: seconds,
            volume: 1.0,
            volume_keys: Default::default(),
            master: 1.0,
            speed: 1.0,
            reversed: false,
            fade_in: 0.0,
            fade_out: 0.0,
            clip_offset: 0.0,
            clip_length: seconds,
            duck: false,
            sound: Default::default(),
        }
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn hiss_goes_down_and_the_voice_stays() {
        // Hiss throughout; a tone in the second half of every second.
        let mut seed = 1u32;
        let samples: Vec<f32> = (0..RATE as usize * 4)
            .flat_map(|n| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = (seed >> 16) as f32 / 65_536.0 * 0.04 - 0.02;
                let on = n % RATE as usize >= RATE as usize / 2;
                let tone = (n as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.3;
                [hiss + if on { tone } else { 0.0 }; 2]
            })
            .collect();
        let path = std::env::temp_dir().join(format!("gume-hiss-{}.wav", std::process::id()));
        let mut wav = WavWriter::create(&path, RATE, 2).unwrap();
        wav.write(&samples).unwrap();
        wav.finish().unwrap();
        let noise = noise_profile(&source(path.clone(), 4.0), RATE).unwrap();
        let _ = std::fs::remove_file(path);

        let mut denoise = Denoise::new(noise.clone(), 1.0);
        let mut out = Vec::new();
        for chunk in samples.chunks(2 * 1031) {
            denoise.push(chunk, &mut out);
        }
        denoise.finish(&mut out);
        assert!(out.len() >= samples.len(), "nothing lost at the end");
        let part = |samples: &[f32], from: f64, to: f64| {
            rms(&samples[(from * 96_000.0) as usize..(to * 96_000.0) as usize])
        };
        assert!(part(&out, 2.25, 2.45) < part(&samples, 2.25, 2.45) * 0.2, "hiss");
        let (before, after) = (part(&samples, 2.6, 2.9), part(&out, 2.6, 2.9));
        assert!((after / before - 1.0).abs() < 0.1, "tone: {before} → {after}");

        // At no strength it gives back what it got, in place.
        let mut same = Denoise::new(noise, 0.0);
        let mut out = Vec::new();
        same.push(&samples, &mut out);
        assert!(out.iter().zip(&samples).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}
