//! Decoding for Gume, on the FFmpeg build that `setup/setup.ts` makes.
//!
//! [`probe`] reads what a file holds, [`VideoDecoder`] gives the frame
//! shown at any time (decoding forward while playing, seeking otherwise),
//! [`AudioDecoder`] gives interleaved stereo `f32` samples from any time,
//! and [`Encoder`] writes an MP4 (or just its sound) back out.

use std::path::Path;
use std::sync::Once;

use ffmpeg_next as ffmpeg;

mod audio;
mod encode;
mod gif;
mod scale;
mod still;
mod video;

pub use audio::AudioDecoder;
pub use encode::{EncodeSettings, Encoder, Streams, VideoCodec, hevc_available};
pub use gif::GifEncoder;
#[cfg(target_os = "linux")]
pub use encode::set_openh264;
pub use still::{STILL_DURATION, is_still};
pub use video::{IdleDecoder, VideoDecoder, VideoFrame};

pub type Error = ffmpeg::Error;

/// FFmpeg's C API, for platform glue such as routing its log.
pub use ffmpeg::ffi;

/// Sets FFmpeg up once; every entry point calls it.
pub fn init() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = ffmpeg::init();
        ffmpeg::util::log::set_level(ffmpeg::util::log::Level::Error);
    });
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MediaInfo {
    /// Seconds.
    pub duration: f64,
    /// Present when the file has a video stream.
    pub video: Option<VideoInfo>,
    pub has_audio: bool,
    /// A photo: `duration` is only how long it shows at first; a clip of
    /// it can be made any length.
    #[serde(default)]
    pub still: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
}

/// Reads a file's duration and streams without decoding it.
pub fn probe(path: &Path) -> Result<MediaInfo, Error> {
    init();
    if is_still(path) {
        let (width, height) = still::dimensions(path)?;
        return Ok(MediaInfo {
            duration: STILL_DURATION,
            video: Some(VideoInfo { width, height, frame_rate: 30.0 }),
            has_audio: false,
            still: true,
        });
    }
    let input = ffmpeg::format::input(path)?;
    let mut duration = if input.duration() > 0 {
        input.duration() as f64 / f64::from(ffmpeg::ffi::AV_TIME_BASE)
    } else {
        0.0
    };

    let video = match input.streams().best(ffmpeg::media::Type::Video) {
        Some(stream) => {
            let decoder = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?
                .decoder()
                .video()?;
            if duration <= 0.0 && stream.duration() > 0 {
                duration = stream.duration() as f64 * f64::from(stream.time_base());
            }
            let rate = stream.avg_frame_rate();
            // Phones record sideways and note how to turn the picture.
            let (width, height) = match quarter_turns(&stream).0 % 2 {
                1 => (decoder.height(), decoder.width()),
                _ => (decoder.width(), decoder.height()),
            };
            Some(VideoInfo {
                width,
                height,
                frame_rate: if rate.denominator() != 0 && rate.numerator() > 0 {
                    f64::from(rate)
                } else {
                    30.0
                },
            })
        }
        None => None,
    };
    let has_audio = input.streams().best(ffmpeg::media::Type::Audio).is_some();
    if video.is_none() && !has_audio {
        return Err(ffmpeg::Error::StreamNotFound);
    }
    Ok(MediaInfo {
        duration,
        video,
        has_audio,
        still: false,
    })
}

/// Saves one tightly packed BGRA frame as an opaque PNG.
pub fn save_png(path: &Path, width: u32, height: u32, bgra: &[u8]) -> Result<(), String> {
    let rgb: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    image::save_buffer_with_format(path, &rgb, width, height, image::ColorType::Rgb8, image::ImageFormat::Png)
        .map_err(|error| error.to_string())
}

/// The loudness outline of a file's sound: the peak level (0..1) of each
/// `1/per_second` of a second, for drawing waveforms.
pub fn peaks(path: &Path, per_second: u32) -> Result<Vec<f32>, Error> {
    const RATE: u32 = 8_000;
    let mut decoder = AudioDecoder::open(path, RATE)?;
    let bucket = (RATE / per_second.max(1)).max(1) as usize;
    let mut peaks = Vec::new();
    let (mut peak, mut count) = (0.0f32, 0usize);
    while let Some(samples) = decoder.next_samples()? {
        for frame in samples.chunks_exact(2) {
            peak = peak.max(frame[0].abs().max(frame[1].abs()));
            count += 1;
            if count == bucket {
                peaks.push(peak.min(1.0));
                (peak, count) = (0.0, 0);
            }
        }
    }
    if count > 0 {
        peaks.push(peak.min(1.0));
    }
    Ok(peaks)
}

/// Seconds of a stream's own start, which timestamps are measured from.
fn stream_start(stream: &ffmpeg::format::stream::Stream) -> f64 {
    let start = stream.start_time();
    if start == ffmpeg::ffi::AV_NOPTS_VALUE {
        0.0
    } else {
        start as f64 * f64::from(stream.time_base())
    }
}

/// Clockwise quarter turns the file asks for when showing the stream
/// (the display matrix phones write for portrait video), and whether to
/// mirror it left to right before turning.
fn quarter_turns(stream: &ffmpeg::format::stream::Stream) -> (u8, bool) {
    use ffmpeg::ffi::{AVPacketSideDataType, av_packet_side_data_get};
    // SAFETY: the stream outlives the call, and the matrix is nine i32s,
    // checked by its size.
    let matrix = unsafe {
        let parameters = (*stream.as_ptr()).codecpar;
        let data = av_packet_side_data_get(
            (*parameters).coded_side_data,
            (*parameters).nb_coded_side_data,
            AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
        );
        if data.is_null() || (*data).size < 9 * 4 {
            return (0, false);
        }
        std::ptr::read_unaligned((*data).data as *const [i32; 9])
    };
    let [a, b, _, c, d, ..] = matrix.map(f64::from);
    let mirrored = a * d < b * c;
    let (a, b) = if mirrored { (-a, -b) } else { (a, b) };
    let angle = b.atan2(a).to_degrees();
    ((angle / 90.0).round().rem_euclid(4.0) as u8, mirrored)
}

/// Seeks the whole file to the keyframe at or before `seconds`.
fn seek(input: &mut ffmpeg::format::context::Input, seconds: f64) -> Result<(), Error> {
    let ts = (seconds.max(0.0) * f64::from(ffmpeg::ffi::AV_TIME_BASE)) as i64;
    input.seek(ts, ..ts)
}
