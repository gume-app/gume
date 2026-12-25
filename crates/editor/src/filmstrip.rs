//! Small pictures along a video, for the timeline's clips. Quick rather than
//! exact: a picture that decodes by itself is taken when one is near enough.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use media::{VideoDecoder, VideoFrame};

/// Times this far apart always take the picture that decodes by itself:
/// getting to the exact one would mean decoding hundreds.
const SPARSE: f64 = 2.0;

/// Decodes the pictures at `times` (seconds into the file), `height` pixels
/// high at most, and hands each to `picture` as soon as it is ready, with its
/// index in `times`. Neighbors may get the same one, and those that can't be
/// read are left out. Takes a while, so call it on a background thread;
/// setting `cancel` stops it before the next picture.
pub fn filmstrip(
    path: &Path,
    times: &[f64],
    height: u32,
    cancel: &AtomicBool,
    mut picture: impl FnMut(usize, VideoFrame),
) -> Result<(), String> {
    let open = || {
        VideoDecoder::open(path, height.saturating_mul(16), height)
            .map_err(|error| format!("Could not read the video: {error}"))
    };
    let apart = times.windows(2).map(|pair| (pair[1] - pair[0]).abs()).filter(|gap| *gap > 0.0);
    let apart = apart.fold(f64::INFINITY, f64::min);
    // A picture is never as early as the one before it.
    let near = if apart.is_infinite() { 0.5 } else if apart >= SPARSE { f64::INFINITY } else { apart / 2.0 };
    let mut keys = open()?;
    // Goes through the pictures in between; apart, to keep its place.
    let mut every: Option<VideoDecoder> = None;
    let mut reached = f64::NEG_INFINITY;
    for (index, &time) in times.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        // Going on from the last exact one beats looking for another.
        let going_on = time >= reached && time - reached < SPARSE;
        let key = if going_on { None } else { keys.keyframe_at(time).ok().flatten() };
        let frame = match key {
            Some(key) if media::is_still(path) || time - key.time <= near => Some(key),
            key => {
                if every.is_none() {
                    every = Some(open()?);
                }
                let exact = every.as_mut().and_then(|every| every.frame_at(time).ok().flatten());
                reached = time;
                exact.or(key)
            }
        };
        if let Some(frame) = frame {
            picture(index, frame);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/fixtures/rgb-3s.mp4")
    }

    fn strip(times: &[f64]) -> Vec<(usize, VideoFrame)> {
        let mut pictures = Vec::new();
        filmstrip(&fixture(), times, 36, &AtomicBool::new(false), |index, frame| pictures.push((index, frame))).unwrap();
        pictures
    }

    #[test]
    fn close_times_get_their_own_pictures() {
        // Out of order, as after a scroll back.
        let times = [0.5, 1.5, 2.5, 1.2, 0.2];
        let pictures = strip(&times);
        for ((index, frame), channel) in pictures.iter().zip([2, 1, 0, 1, 2]) {
            assert_eq!((frame.width, frame.height), (64, 36));
            let middle = &frame.bgra[(18 * 64 + 32) * 4..][..3];
            assert!((0..3).all(|c| (middle[c] > 130) == (c == channel)), "{}: {middle:?}", times[*index]);
        }
        assert_eq!(pictures.len(), 5);
    }

    #[test]
    fn far_times_take_what_is_near() {
        let pictures = strip(&[0.0, 2.5]);
        assert_eq!(pictures.iter().map(|(index, _)| *index).collect::<Vec<_>>(), [0, 1]);
        assert!(pictures.iter().zip([0.0, 2.5]).all(|((_, frame), time)| frame.time <= time));
    }

    #[test]
    fn it_stops_when_told_to_and_reports_what_it_cannot_open() {
        let cancel = AtomicBool::new(false);
        let mut count = 0;
        filmstrip(&fixture(), &[0.0, 1.0, 2.0], 36, &cancel, |_, _| {
            count += 1;
            cancel.store(true, Ordering::SeqCst);
        })
        .unwrap();
        assert_eq!(count, 1);
        assert!(filmstrip(Path::new("none.mp4"), &[0.0], 36, &cancel, |_, _| ()).is_err());
    }

    /// `GUME_FILMSTRIP=video.mp4 cargo test --release -p gume-editor
    /// strip_times -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn strip_times() {
        let path = std::path::PathBuf::from(std::env::var_os("GUME_FILMSTRIP").unwrap());
        let duration = media::probe(&path).unwrap().duration;
        for count in [2, 10, 40, 200] {
            let times: Vec<f64> = (0..count).map(|n| duration * n as f64 / count as f64).collect();
            let start = std::time::Instant::now();
            let mut got = 0;
            filmstrip(&path, &times, 64, &AtomicBool::new(false), |_, _| got += 1).unwrap();
            println!("{count} over {duration:.1} s: {got} in {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);
        }
    }
}
