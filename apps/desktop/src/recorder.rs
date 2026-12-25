//! Records a voice-over from a microphone to a WAV in the app data folder.
//! The input stream lives on its own thread, which also writes the file:
//! the sound card's callback only hands the samples over.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

use editor::record::{WavWriter, new_recording};

const NO_DEVICE: &str = "No microphone found: connect one and try again";

/// The microphones' names, the system's default first; empty without any.
/// Asks the system each time, so call it when the list opens.
pub(crate) fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|device| device.name().ok());
    let mut names: Vec<String> = default.into_iter().collect();
    for name in host.input_devices().into_iter().flatten().filter_map(|device| device.name().ok()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// The loudest sample since the level was last asked for, as f32 bits.
    peak: AtomicU32,
    /// Samples per channel written so far.
    frames: AtomicU64,
}

/// A recording in progress. Dropping it without `stop` throws it away.
pub(crate) struct Recorder {
    shared: Arc<Shared>,
    rate: u32,
    thread: Option<JoinHandle<Result<PathBuf, String>>>,
}

impl Recorder {
    /// Starts recording from the named microphone, or the default one. May
    /// take a moment, and on macOS the first time asks for permission.
    pub(crate) fn start(device: Option<&str>) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let (ready, opened) = std::sync::mpsc::channel();
        let (device, recording) = (device.map(str::to_string), shared.clone());
        let thread = std::thread::Builder::new()
            .name("voice-over".into())
            .spawn(move || record(device, &recording, &ready))
            .map_err(|error| format!("Could not start recording: {error}"))?;
        match opened.recv_timeout(Duration::from_secs(10)) {
            Ok(rate) => Ok(Self { shared, rate, thread: Some(thread) }),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                shared.stop.store(true, Ordering::SeqCst);
                Err("The microphone did not answer".into())
            }
            // It gave up before starting, and says why.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(match thread.join() {
                Ok(Err(error)) => error,
                _ => "Could not start recording".into(),
            }),
        }
    }

    /// The loudest sample (0..1) since the last call, for a level meter.
    pub(crate) fn level(&self) -> f32 {
        f32::from_bits(self.shared.peak.swap(0, Ordering::Relaxed)).min(1.0)
    }

    /// Seconds recorded so far.
    pub(crate) fn seconds(&self) -> f64 {
        self.shared.frames.load(Ordering::Relaxed) as f64 / f64::from(self.rate)
    }

    /// The recording ended by itself (the microphone was unplugged, or the
    /// disk is full); `stop` gives what was recorded until then.
    pub(crate) fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Ends the recording and returns its file, ready to import.
    pub(crate) fn stop(mut self) -> Result<PathBuf, String> {
        self.shared.stop.store(true, Ordering::SeqCst);
        let thread = self.thread.take().expect("only stopped once");
        thread.join().map_err(|_| "The recording stopped unexpectedly".to_string())?
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(Ok(Ok(path))) = self.thread.take().map(JoinHandle::join) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn record(device: Option<String>, shared: &Arc<Shared>, ready: &std::sync::mpsc::Sender<u32>) -> Result<PathBuf, String> {
    let host = cpal::default_host();
    let device = match device {
        Some(name) => host
            .input_devices()
            .into_iter()
            .flatten()
            .find(|device| device.name().is_ok_and(|found| found == name))
            // The default one may only be listed under another name.
            .or_else(|| host.default_input_device().filter(|device| device.name().is_ok_and(|found| found == name)))
            .ok_or_else(|| format!("The microphone \"{name}\" is not connected"))?,
        None => host.default_input_device().ok_or(NO_DEVICE)?,
    };
    let supported = device
        .default_input_config()
        .map_err(|error| format!("Could not use the microphone: {error}"))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let (samples, incoming) = flume::unbounded::<Vec<f32>>();
    let failed = Arc::new(AtomicBool::new(false));
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&device, &config, samples, failed.clone()),
        cpal::SampleFormat::I16 => build::<i16>(&device, &config, samples, failed.clone()),
        cpal::SampleFormat::U16 => build::<u16>(&device, &config, samples, failed.clone()),
        cpal::SampleFormat::I32 => build::<i32>(&device, &config, samples, failed.clone()),
        cpal::SampleFormat::U8 => build::<u8>(&device, &config, samples, failed.clone()),
        other => Err(format!("The microphone records in a format Gume can't read ({other})")),
    }?;
    stream.play().map_err(|error| format!("Could not start the microphone: {error}"))?;

    let path = new_recording()?;
    let rate = config.sample_rate.0;
    let result = write(&path, rate, &incoming, stream, shared, &failed, ready);
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    result.map(|()| path)
}

/// Writes what comes in until told to stop.
fn write(
    path: &std::path::Path,
    rate: u32,
    incoming: &flume::Receiver<Vec<f32>>,
    stream: cpal::Stream,
    shared: &Shared,
    failed: &AtomicBool,
    ready: &std::sync::mpsc::Sender<u32>,
) -> Result<(), String> {
    let unwritten = |error| format!("Could not save the recording: {error}");
    let mut wav = WavWriter::create(path, rate, 1).map_err(unwritten)?;
    // Nobody is waiting any more: the microphone took too long.
    ready.send(rate).map_err(|_| "The microphone did not answer")?;
    let mut save = |samples: Vec<f32>| {
        let peak = samples.iter().fold(0f32, |peak, sample| peak.max(sample.abs()));
        // Positive floats sort like their bits.
        shared.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        shared.frames.fetch_add(samples.len() as u64, Ordering::Relaxed);
        wav.write(&samples)
    };
    let mut saved = Ok(());
    while saved.is_ok() && !shared.stop.load(Ordering::SeqCst) && !failed.load(Ordering::SeqCst) {
        if let Ok(samples) = incoming.recv_timeout(Duration::from_millis(50)) {
            saved = save(samples);
        }
    }
    drop(stream);
    // What arrived just before the end.
    for samples in incoming.drain() {
        saved = saved.and_then(|()| save(samples));
    }
    if let Err(error) = saved {
        // The disk is full: a take can't be repeated, so keep what fit.
        return match wav.rescue() {
            Ok(size) if size > 0 => Ok(()),
            _ => Err(unwritten(error)),
        };
    }
    if shared.frames.load(Ordering::Relaxed) == 0 {
        return Err("Nothing was recorded: check that Gume may use the microphone".into());
    }
    wav.finish().map_err(unwritten)
}

/// Opens the stream, mixing the channels down to one: a voice on one side
/// of a stereo input should be heard on both.
fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    samples: flume::Sender<Vec<f32>>,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let mut live = vec![false; channels];
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                let _ = samples.send(data.chunks_exact(channels).map(|frame| mono(frame, &mut live)).collect());
            },
            move |error| {
                eprintln!("microphone error: {error}");
                if matches!(error, cpal::StreamError::DeviceNotAvailable) {
                    failed.store(true, Ordering::SeqCst);
                }
            },
            None,
        )
        .map_err(|error| format!("Could not open the microphone: {error}"))
}

/// One frame's channels as one: the average of those that ever had sound,
/// so a microphone on one side alone isn't halved.
fn mono<T>(frame: &[T], live: &mut [bool]) -> f32
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let (mut sum, mut count) = (0.0, 0.0);
    for (&sample, live) in frame.iter().zip(live) {
        let value = <f32 as FromSample<T>>::from_sample_(sample);
        *live |= value != 0.0;
        if *live {
            sum += value;
            count += 1.0;
        }
    }
    if count > 0.0 { sum / count } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_one_sided_microphone_keeps_its_level() {
        let mut live = [false; 2];
        assert_eq!(mono(&[0.5f32, 0.0], &mut live), 0.5);
        assert_eq!(mono(&[0.5f32, 0.25], &mut live), 0.375);
        // The second side crossing zero is still sound.
        assert_eq!(mono(&[0.5f32, 0.0], &mut live), 0.25);
    }

    #[test]
    fn a_missing_microphone_is_named() {
        let error = Recorder::start(Some("no such microphone")).err().unwrap();
        assert!(error.contains("no such microphone"), "{error}");
    }
}
