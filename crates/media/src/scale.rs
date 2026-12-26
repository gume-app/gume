//! Scales pictures and converts their colors on several cores, which
//! `ffmpeg_next`'s own scaler can't: on one it takes longer than decoding.

use std::ptr;

use ffmpeg_next as ffmpeg;
use ffmpeg::ffi;
use ffmpeg::format::Pixel;
use ffmpeg::frame::Video;

/// More would leave none for decoding.
const THREADS: usize = 4;

pub(crate) struct Scaler {
    context: *mut ffi::SwsContext,
    from: (Pixel, u32, u32),
    to: (Pixel, u32, u32),
}

impl Scaler {
    /// From one format, width and height to another.
    pub fn new(from: (Pixel, u32, u32), to: (Pixel, u32, u32)) -> Result<Self, ffmpeg::Error> {
        let threads = std::thread::available_parallelism().map_or(1, |cores| cores.get().min(THREADS));
        // SAFETY: the context is ours alone, and freed by `drop` whether or
        // not it could be set up.
        unsafe {
            let context = ffi::sws_alloc_context();
            if context.is_null() {
                return Err(ffmpeg::Error::Bug);
            }
            let scaler = Self { context, from, to };
            let set = &mut *context;
            set.flags = ffi::SwsFlags::SWS_BILINEAR as _;
            set.threads = threads as _;
            (set.src_w, set.src_h, set.src_format) = (from.1 as _, from.2 as _, ffi::AVPixelFormat::from(from.0) as _);
            (set.dst_w, set.dst_h, set.dst_format) = (to.1 as _, to.2 as _, ffi::AVPixelFormat::from(to.0) as _);
            match ffi::sws_init_context(context, ptr::null_mut(), ptr::null_mut()) {
                0.. => Ok(scaler),
                error => Err(error.into()),
            }
        }
    }

    /// Whether it is for frames like this one.
    pub fn takes(&self, frame: &Video) -> bool {
        self.from == (frame.format(), frame.width(), frame.height())
    }

    /// `frame` scaled, which has to be one it `takes`.
    pub fn run(&mut self, frame: &Video) -> Result<Video, ffmpeg::Error> {
        if !self.takes(frame) {
            return Err(ffmpeg::Error::InputChanged);
        }
        let mut scaled = Video::new(self.to.0, self.to.1, self.to.2);
        // SAFETY: both frames are as large as the context was told.
        match unsafe { ffi::sws_scale_frame(self.context, scaled.as_mut_ptr(), frame.as_ptr()) } {
            0.. => Ok(scaled),
            error => Err(error.into()),
        }
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: made by `new`, and gone after this.
        unsafe { ffi::sws_free_context(&mut self.context) }
    }
}

#[cfg(test)]
mod tests {
    use ffmpeg::software::scaling::{Context, Flags};

    use super::*;

    /// The very pictures one core gives.
    #[test]
    fn several_cores_change_nothing() {
        let sizes = [(1080, 1920), (270, 480), (720, 1280), (854, 480), (162, 90)];
        for (from, to) in [
            (Pixel::YUV420P, Pixel::BGRA),
            (Pixel::YUV420P, Pixel::YUV420P),
            (Pixel::YUV420P10LE, Pixel::BGRA),
            (Pixel::YUVJ420P, Pixel::BGRA),
            (Pixel::BGRA, Pixel::NV12),
            (Pixel::BGRA, Pixel::YUV420P),
        ] {
            for (a, b) in sizes.iter().zip(sizes.iter().cycle().skip(1)) {
                let mut frame = Video::new(from, a.0, a.1);
                let mut noise = 1u32;
                for plane in 0..frame.planes() {
                    for (at, value) in frame.data_mut(plane).iter_mut().enumerate() {
                        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        // Ten bits leave the upper ones empty.
                        let ten = from == Pixel::YUV420P10LE && at % 2 == 1;
                        *value = (noise >> 24) as u8 & if ten { 3 } else { 255 };
                    }
                }
                let mut one = Video::empty();
                let mut plain = Context::get(from, a.0, a.1, to, b.0, b.1, Flags::BILINEAR).unwrap();
                plain.run(&frame, &mut one).unwrap();
                let many = Scaler::new((from, a.0, a.1), (to, b.0, b.1)).unwrap().run(&frame).unwrap();
                for plane in 0..one.planes() {
                    let across = one.plane_width(plane) as usize * if to == Pixel::BGRA { 4 } else if to == Pixel::NV12 && plane == 1 { 2 } else { 1 };
                    let rows = one.data(plane).chunks(one.stride(plane)).zip(many.data(plane).chunks(many.stride(plane)));
                    let same = rows.take(one.plane_height(plane) as usize).all(|(a, b)| a[..across] == b[..across]);
                    assert!(same, "{from:?} {a:?} to {to:?} {b:?}, plane {plane}");
                }
            }
        }
    }
}
