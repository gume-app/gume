use std::collections::VecDeque;
use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg::format::Pixel;
use ffmpeg::software::scaling::{self, Flags};

use crate::{Error, init, is_still, quarter_turns, seek, still, stream_start};

/// A decoded frame, scaled down to fit the requested size.
#[derive(Clone, Debug)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed BGRA rows, `width * height * 4` bytes. Alpha is
    /// premultiplied.
    pub bgra: Vec<u8>,
    /// Seconds into the file.
    pub time: f64,
}

/// How far ahead decoding forward beats seeking to a keyframe.
const FORWARD_LIMIT: f64 = 2.0;

/// Decoded frames kept to play backwards from: about a second of 1080p.
/// More would mean fewer trips back to a keyframe, but phones run this too.
const BACKWARD_BYTES: usize = 96 << 20;
/// And at least this many, however large.
const BACKWARD_FRAMES: usize = 6;

/// Frames kept to go back to, at most: six of 1440p, three of 4K.
const PAST_BYTES: usize = 40 << 20;

pub struct VideoDecoder {
    file: IdleDecoder,
    scaler: Scaler,
    /// For the frames kept to play backwards.
    shrinker: Scaler,
}

/// A decoder to hand to another thread, which scalers can't go to: they are
/// made anew there, in no time.
pub struct IdleDecoder {
    source: Source,
    max_size: (u32, u32),
    upscale: bool,
    cover: bool,
}

impl IdleDecoder {
    pub fn wake(self) -> VideoDecoder {
        VideoDecoder { file: self, scaler: None, shrinker: None }
    }
}

/// A scaler, and the size of what it takes in.
type Scaler = Option<(scaling::Context, u32, u32)>;

enum Source {
    Stream(Box<Stream>),
    /// A photo, dropped once scaled, and its scaled picture.
    Still(Option<ffmpeg::frame::Video>, Option<VideoFrame>),
}

/// An open video stream, decoded forward from the last request.
struct Stream {
    input: ffmpeg::format::context::Input,
    stream: usize,
    decoder: ffmpeg::decoder::Video,
    time_base: f64,
    start: f64,
    /// Clockwise quarter turns to show it upright.
    turns: u8,
    /// Mirrored left to right before turning.
    mirrored: bool,
    /// Latest decoded frame at or before the last request.
    current: Option<(f64, ffmpeg::frame::Video)>,
    /// A frame decoded past the last request, kept for the next one.
    pending: Option<(f64, ffmpeg::frame::Video)>,
    /// How many of the frames given before `current` to keep, and those:
    /// from when to when each is on screen.
    keeps: usize,
    past: VecDeque<(f64, f64, ffmpeg::frame::Video)>,
    /// The file has been read to its end, though pictures may still come.
    at_end: bool,
    /// The last picture has come.
    drained: bool,
    /// For playing backwards: the frames leading up to the last request,
    /// already scaled down, which keeps more of them.
    backward: Option<VecDeque<(f64, ffmpeg::frame::Video)>>,
}

impl VideoDecoder {
    /// Opens the file's best video stream. Frames come out scaled to fit
    /// within `max_width` x `max_height`, keeping their aspect.
    pub fn open(path: &Path, max_width: u32, max_height: u32) -> Result<Self, Error> {
        init();
        let source = if is_still(path) {
            Source::Still(Some(still::load(path)?), None)
        } else {
            Source::Stream(Box::new(Stream::open(path)?))
        };
        let max_size = (max_width.max(2), max_height.max(2));
        Ok(IdleDecoder { source, max_size, upscale: false, cover: false }.wake())
    }

    /// Keeps the last `count` frames given, to go back to them without
    /// decoding the file anew from a keyframe: for whoever asks before it is
    /// sure what is needed. Fewer if they are large. With 0 it lets go of
    /// those it has once a later one is asked for, not at once: going on
    /// from an earlier frame takes the ones after it.
    pub fn keep_past(&mut self, count: usize) {
        if let Source::Stream(stream) = &mut self.file.source {
            stream.keeps = count;
        }
    }

    /// For another thread to go on with, right where this one is.
    pub fn rest(self) -> IdleDecoder {
        self.file
    }

    /// Also scales frames up to fill the size, not only down.
    pub fn with_upscale(mut self) -> Self {
        self.file.upscale = true;
        self
    }

    /// Scales frames to cover the whole size instead of fitting inside it
    /// (the caller crops the overflow).
    pub fn with_cover(mut self) -> Self {
        self.file.cover = true;
        self.file.upscale = true;
        self
    }

    /// Never scales frames past their own size, even to cover: for pictures
    /// that are cut and resized afterwards.
    pub fn without_upscale(mut self) -> Self {
        self.file.upscale = false;
        self
    }

    /// Expects ever earlier times: decodes a stretch of frames at once and
    /// shows them last to first, instead of seeking for every one.
    pub fn with_backward(mut self) -> Self {
        if let Source::Stream(stream) = &mut self.file.source {
            stream.backward = Some(VecDeque::new());
        }
        self
    }

    /// Scales frames to another size from now on, without opening the file
    /// again. False for a photo, whose full picture is gone.
    pub fn resize(&mut self, max_width: u32, max_height: u32) -> bool {
        let Source::Stream(stream) = &mut self.file.source else {
            return false;
        };
        let size = (max_width.max(2), max_height.max(2));
        if size.0 > self.file.max_size.0 || size.1 > self.file.max_size.1 {
            // Those kept to play backwards are too small now.
            stream.backward = stream.backward.take().map(|_| VecDeque::new());
        }
        self.file.max_size = size;
        (self.scaler, self.shrinker) = (None, None);
        true
    }

    /// The frame on screen at `time` seconds into the file.
    pub fn frame_at(&mut self, time: f64) -> Result<Option<VideoFrame>, Error> {
        let (max_size, upscale, cover) = (self.file.max_size, self.file.upscale, self.file.cover);
        let size = |width, height| output_size((width, height), max_size, upscale, cover);
        match &mut self.file.source {
            Source::Still(picture, scaled) => {
                if let Some(full) = picture {
                    let size = size(full.width(), full.height());
                    *scaled = Some(convert(&mut self.scaler, full, size, 0, false, 0.0)?);
                    // Full-size photos are big, and this one is done with.
                    *picture = None;
                    self.scaler = None;
                }
                Ok(scaled.clone())
            }
            Source::Stream(stream) => {
                let (turns, mirrored) = (stream.turns, stream.mirrored);
                let shown = if stream.backward.is_some() {
                    stream.frame_backward(time, size, &mut self.shrinker)?
                } else {
                    stream.frame_at(time)?
                };
                let Some((time, frame)) = shown else {
                    return Ok(None);
                };
                finish(&mut self.scaler, frame, size, turns, mirrored, time).map(Some)
            }
        }
    }

    /// The picture at or before `time` that decodes by itself: far quicker
    /// than `frame_at` for scattered times, but it may be seconds early.
    pub fn keyframe_at(&mut self, time: f64) -> Result<Option<VideoFrame>, Error> {
        let (max_size, upscale, cover) = (self.file.max_size, self.file.upscale, self.file.cover);
        let size = |width, height| output_size((width, height), max_size, upscale, cover);
        let Source::Stream(stream) = &mut self.file.source else {
            return self.frame_at(time);
        };
        let Some((time, frame)) = stream.keyframe_at(time)? else {
            return Ok(None);
        };
        finish(&mut self.scaler, &frame, size, stream.turns, stream.mirrored, time).map(Some)
    }
}

impl Stream {
    fn open(path: &Path) -> Result<Self, Error> {
        let input = ffmpeg::format::input(path)?;
        let stream = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .ok_or(ffmpeg::Error::StreamNotFound)?;
        let index = stream.index();
        let time_base = f64::from(stream.time_base());
        let start = stream_start(&stream);
        let (turns, mirrored) = quarter_turns(&stream);
        let mut context = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
        if let Ok(parallelism) = std::thread::available_parallelism() {
            context.set_threading(ffmpeg::threading::Config {
                kind: ffmpeg::threading::Type::Frame,
                count: parallelism.get().min(8),
            });
        }
        let decoder = context.decoder().video()?;
        Ok(Self {
            input,
            stream: index,
            decoder,
            time_base,
            start,
            turns,
            mirrored,
            current: None,
            pending: None,
            keeps: 0,
            past: VecDeque::new(),
            at_end: false,
            drained: false,
            backward: None,
        })
    }

    /// `frame_at` from the frames kept, decoding the stretch that ends at
    /// `time` when it isn't among them.
    fn frame_backward(
        &mut self,
        time: f64,
        shown_size: impl Fn(u32, u32) -> (u32, u32),
        shrinker: &mut Scaler,
    ) -> Result<Option<(f64, &ffmpeg::frame::Video)>, Error> {
        let time = time.max(0.0);
        // Left in place empty, to go on backwards after an error.
        let mut kept = self.backward.replace(VecDeque::new()).unwrap_or_default();
        let covered = kept.front().is_some_and(|(first, _)| *first <= time + 1e-3)
            && kept.back().is_some_and(|(last, _)| time < *last || self.drained);
        if !covered {
            let near = !self.drained
                && kept.back().is_some_and(|(last, _)| time >= *last && time < last + FORWARD_LIMIT);
            let mut from = f64::NEG_INFINITY;
            if !near {
                // Back to a keyframe about as far as the frames that fit.
                let (room, frame_time) = match (kept.front(), kept.back()) {
                    (Some((first, _)), Some((last, frame))) if kept.len() > 1 => (
                        (BACKWARD_BYTES / frame_bytes(frame).max(1)).clamp(BACKWARD_FRAMES, 90),
                        (last - first) / (kept.len() - 1) as f64,
                    ),
                    _ => (BACKWARD_FRAMES, 1.0 / 30.0),
                };
                kept.clear();
                from = time - room as f64 * frame_time;
                seek(&mut self.input, from.max(0.0) + self.start)?;
                self.decoder.flush();
                (self.at_end, self.drained) = (false, false);
            }
            let mut size: usize = kept.iter().map(|(_, frame)| frame_bytes(frame)).sum();
            // Up to one frame past `time`, to know how long the last lasts.
            // Those on the way from the keyframe wouldn't fit: only the last
            // one is needed, being on screen when the kept ones begin.
            let mut skipped = None;
            loop {
                let next = self.decode_next()?;
                let t = next.as_ref().map(|(t, _)| *t);
                if t.is_some_and(|t| t < from) {
                    skipped = next;
                    continue;
                }
                for (t, frame) in skipped.take().into_iter().chain(next) {
                    let frame = self.shrunk(frame, &shown_size, shrinker);
                    size += frame_bytes(&frame);
                    kept.push_back((t, frame));
                }
                while size > BACKWARD_BYTES && kept.len() > BACKWARD_FRAMES {
                    size -= kept.pop_front().map_or(0, |(_, frame)| frame_bytes(&frame));
                }
                if t.is_none_or(|t| t > time + 1e-3) {
                    break;
                }
            }
        }
        let kept = self.backward.insert(kept);
        let index = kept.partition_point(|(t, _)| *t <= time + 1e-3).saturating_sub(1);
        Ok(kept.get(index).map(|(time, frame)| (*time, frame)))
    }

    /// `frame` in its own format at the size it is shown at, if that is
    /// smaller.
    fn shrunk(
        &self,
        frame: ffmpeg::frame::Video,
        size: impl Fn(u32, u32) -> (u32, u32),
        shrinker: &mut Scaler,
    ) -> ffmpeg::frame::Video {
        let (width, height) = unturned(&frame, size, self.turns);
        if width >= frame.width() || height >= frame.height() {
            return frame;
        }
        let mut small = ffmpeg::frame::Video::empty();
        // Not every format can be scaled to itself; those stay as they are.
        let format = frame.format();
        let done = scaler(shrinker, &frame, format, (width, height))
            .and_then(|scaler| scaler.run(&frame, &mut small));
        if done.is_ok() { small } else { frame }
    }

    /// Decodes only the keyframe at or before `time`.
    fn keyframe_at(&mut self, time: f64) -> Result<Option<(f64, ffmpeg::frame::Video)>, Error> {
        self.current = None;
        self.pending = None;
        self.past.clear();
        self.backward = self.backward.take().map(|_| VecDeque::new());
        // Just past it, to find a keyframe right there.
        seek(&mut self.input, time.max(0.0) + 1e-3 + self.start)?;
        self.decoder.flush();
        let key = |(stream, packet): &(ffmpeg::Stream, ffmpeg::Packet)| stream.index() == self.stream && packet.is_key();
        let Some((_, packet)) = self.input.packets().find(key) else {
            return Ok(None);
        };
        self.decoder.send_packet(&packet)?;
        // Nothing more is coming: it gives the picture out at once.
        self.decoder.send_eof()?;
        (self.at_end, self.drained) = (true, false);
        self.decode_next()
    }

    /// The frame on screen at `time` seconds into the file.
    fn frame_at(&mut self, time: f64) -> Result<Option<(f64, &ffmpeg::frame::Video)>, Error> {
        let time = time.max(0.0);
        if self.keeps == 0 {
            self.past.retain(|(_, to, _)| *to > time + 1e-3);
        }
        let behind = self.current.as_ref().is_some_and(|(t, _)| time + 1e-3 < *t);
        if behind {
            let shown = |(from, to, _): &(f64, f64, _)| (*from..*to).contains(&(time + 1e-3));
            if let Some(at) = self.past.iter().position(shown) {
                let (time, _, frame) = &self.past[at];
                return Ok(Some((*time, frame)));
            }
        }
        let far_ahead = self
            .current
            .as_ref()
            .or(self.pending.as_ref())
            .is_none_or(|(t, _)| time > t + FORWARD_LIMIT);
        if behind || far_ahead {
            seek(&mut self.input, time + self.start)?;
            self.decoder.flush();
            self.current = None;
            self.pending = None;
            self.past.clear();
            (self.at_end, self.drained) = (false, false);
        }
        if let (1.., Some((next, _))) = (self.keeps, &self.pending) {
            if *next <= time + 1e-3 {
                let given = self.current.take().map(|(from, frame)| (from, *next, frame));
                given.into_iter().for_each(|given| self.past.push_front(given));
                self.past.truncate(self.keeps);
                let mut size = 0;
                self.past.retain(|(.., frame)| {
                    size += frame_bytes(frame);
                    size <= PAST_BYTES
                });
            }
        }

        loop {
            if let Some((t, _)) = &self.pending {
                if *t <= time + 1e-3 || self.current.is_none() {
                    self.current = self.pending.take();
                } else {
                    break;
                }
            }
            match self.decode_next()? {
                Some(next) => self.pending = Some(next),
                None => break,
            }
        }

        Ok(self.current.as_ref().map(|(time, frame)| (*time, frame)))
    }

    fn decode_next(&mut self) -> Result<Option<(f64, ffmpeg::frame::Video)>, Error> {
        let mut frame = ffmpeg::frame::Video::empty();
        loop {
            if self.decoder.receive_frame(&mut frame).is_ok() {
                let pts = frame.timestamp().or(frame.pts()).unwrap_or(0);
                return Ok(Some((pts as f64 * self.time_base - self.start, frame)));
            }
            if self.at_end {
                self.drained = true;
                return Ok(None);
            }
            match self.input.packets().find(|(stream, _)| stream.index() == self.stream) {
                Some((_, packet)) => {
                    // A bad packet only loses its frame.
                    let _ = self.decoder.send_packet(&packet);
                }
                None => {
                    self.at_end = true;
                    let _ = self.decoder.send_eof();
                }
            }
        }
    }
}

/// The size a `source`-sized picture is shown at within `max`.
fn output_size(source: (u32, u32), max: (u32, u32), upscale: bool, cover: bool) -> (u32, u32) {
    let (across, down) = (max.0 as f64 / source.0 as f64, max.1 as f64 / source.1 as f64);
    let scale = if cover { across.max(down) } else { across.min(down) };
    let scale = if upscale { scale } else { scale.min(1.0) };
    // The nearest even size, so a picture that fills `max` isn't cut short.
    let even = |side: u32| ((side as f64 * scale / 2.0).round() as u32 * 2).max(2);
    (even(source.0), even(source.1))
}

/// The size `frame` is scaled to before it is turned upright.
fn unturned(frame: &ffmpeg::frame::Video, size: impl Fn(u32, u32) -> (u32, u32), turns: u8) -> (u32, u32) {
    if turns % 2 == 1 {
        let (width, height) = size(frame.height(), frame.width());
        (height, width)
    } else {
        size(frame.width(), frame.height())
    }
}

/// The scaler for `frame`, kept for as long as frames stay alike.
fn scaler<'a>(
    slot: &'a mut Scaler,
    frame: &ffmpeg::frame::Video,
    format: Pixel,
    size: (u32, u32),
) -> Result<&'a mut scaling::Context, Error> {
    let (width, height) = (frame.width(), frame.height());
    let kept = matches!(slot, Some((s, w, h)) if *w == width && *h == height && s.input().format == frame.format());
    if !kept {
        *slot = None;
        let context =
            scaling::Context::get(frame.format(), width, height, format, size.0, size.1, Flags::BILINEAR)?;
        *slot = Some((context, width, height));
    }
    Ok(&mut slot.as_mut().expect("just built").0)
}

/// A decoded frame as it is shown.
fn finish(
    slot: &mut Scaler,
    frame: &ffmpeg::frame::Video,
    size: impl Fn(u32, u32) -> (u32, u32),
    turns: u8,
    mirrored: bool,
    time: f64,
) -> Result<VideoFrame, Error> {
    let (width, height) = unturned(frame, size, turns);
    let size = if turns % 2 == 1 { (height, width) } else { (width, height) };
    let mut shown = convert(slot, frame, size, turns, mirrored, time)?;
    if has_alpha(frame.format()) {
        premultiply(&mut shown.bgra);
    }
    Ok(shown)
}

fn frame_bytes(frame: &ffmpeg::frame::Video) -> usize {
    (0..frame.planes()).map(|plane| frame.data(plane).len()).sum()
}

fn has_alpha(format: Pixel) -> bool {
    // SAFETY: descriptors are FFmpeg's own static data.
    format
        .descriptor()
        .is_some_and(|format| unsafe { (*format.as_ptr()).flags } & ffmpeg::ffi::AV_PIX_FMT_FLAG_ALPHA as u64 != 0)
}

/// Multiplies the colors of BGRA pixels by their alpha.
fn premultiply(bgra: &mut [u8]) {
    for pixel in bgra.chunks_exact_mut(4) {
        let alpha = pixel[3] as u32;
        for value in &mut pixel[..3] {
            *value = ((*value as u32 * alpha + 127) / 255) as u8;
        }
    }
}

/// `frame` as BGRA, `size` big once mirrored (if asked) and turned `turns`
/// quarters clockwise.
fn convert(
    slot: &mut Scaler,
    frame: &ffmpeg::frame::Video,
    size: (u32, u32),
    turns: u8,
    mirrored: bool,
    time: f64,
) -> Result<VideoFrame, Error> {
    let (width, height) = if turns % 2 == 1 { (size.1, size.0) } else { size };
    let mut output = ffmpeg::frame::Video::empty();
    scaler(slot, frame, Pixel::BGRA, (width, height))?.run(frame, &mut output)?;

    let stride = output.stride(0);
    let row = width as usize * 4;
    let data = output.data(0);
    let mut bgra = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        bgra.extend_from_slice(&data[y * stride..y * stride + row]);
    }
    Ok(VideoFrame {
        width: size.0,
        height: size.1,
        bgra: turned(bgra, width as usize, height as usize, turns, mirrored),
        time,
    })
}

/// A `width` x `height` picture mirrored left to right (if asked), then
/// turned `turns` quarters clockwise.
fn turned(bgra: Vec<u8>, width: usize, height: usize, turns: u8, mirrored: bool) -> Vec<u8> {
    let turns = turns % 4;
    if turns == 0 && !mirrored {
        return bgra;
    }
    let (out_width, out_height) = if turns % 2 == 1 { (height, width) } else { (width, height) };
    let mut out = Vec::with_capacity(bgra.len());
    for y in 0..out_height {
        for x in 0..out_width {
            let (sx, sy) = match turns {
                0 => (x, y),
                1 => (y, height - 1 - x),
                2 => (width - 1 - x, height - 1 - y),
                _ => (width - 1 - y, x),
            };
            let sx = if mirrored { width - 1 - sx } else { sx };
            let at = (sy * width + sx) * 4;
            out.extend_from_slice(&bgra[at..at + 4]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_clockwise() {
        // 1 2 3      4 1
        // 4 5 6  ->  5 2
        //            6 3
        let picture: Vec<u8> = (1..=6u8).flat_map(|v| [v; 4]).collect();
        let values = |turns, mirrored| -> Vec<u8> {
            turned(picture.clone(), 3, 2, turns, mirrored).chunks(4).map(|p| p[0]).collect()
        };
        assert_eq!(values(1, false), [4, 1, 5, 2, 6, 3]);
        assert_eq!(values(2, false), [6, 5, 4, 3, 2, 1]);
        assert_eq!(values(3, false), [3, 6, 2, 5, 1, 4]);
        assert_eq!(values(0, true), [3, 2, 1, 6, 5, 4]);
        assert_eq!(values(1, true), [6, 3, 5, 2, 4, 1]);
    }

    #[test]
    fn pictures_reach_the_edges() {
        assert_eq!(output_size((854, 480), (1920, 1080), true, false), (1920, 1080));
        assert_eq!(output_size((1170, 2532), (1080, 2336), true, false), (1080, 2336));
        let (width, height) = output_size((854, 480), (1080, 1920), true, true);
        assert!(width >= 1080 && height == 1920);
    }

    #[test]
    fn a_photo_is_freed_once_scaled() {
        let path = std::env::temp_dir().join(format!("opencut-still-{}.png", std::process::id()));
        image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255])).save(&path).unwrap();
        let mut decoder = VideoDecoder::open(&path, 16, 16).unwrap();
        let _ = std::fs::remove_file(&path);
        let first = decoder.frame_at(0.0).unwrap().unwrap();
        assert!(matches!(decoder.file.source, Source::Still(None, Some(_))) && decoder.scaler.is_none());
        assert_eq!(decoder.frame_at(3.0).unwrap().unwrap().bgra, first.bgra);
    }

    #[test]
    fn frames_given_lately_come_back() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rgb-3s.mp4");
        let mut plain = VideoDecoder::open(&path, 160, 90).unwrap();
        let mut keeping = VideoDecoder::open(&path, 160, 90).unwrap();
        keeping.keep_past(2);
        // On, back a little and on again, uneven steps, back too far.
        for n in [20, 21, 22, 23, 21, 22, 20, 23, 24, 27, 24, 28, 2, 3, 70, 71, 80, 71, 89, 88] {
            let time = (n as f64 + 0.5) / 30.0;
            let (a, b) = (plain.frame_at(time).unwrap().unwrap(), keeping.frame_at(time).unwrap().unwrap());
            assert!(a.time == b.time && a.bgra == b.bgra, "frame {n}: {} {}", a.time, b.time);
            let Source::Stream(stream) = &keeping.file.source else { unreachable!() };
            assert!(stream.past.len() <= 2);
        }
    }
}
