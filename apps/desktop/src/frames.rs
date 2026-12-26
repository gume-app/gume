//! Renders preview frames off the UI thread. Requests pile up while one is
//! rendering; only the newest is served, so scrubbing never falls behind.

use std::sync::Arc;

use editor::ahead::Stretch;
use editor::caption_render::{CaptionPainter, ItemBox};
use gpui::RenderImage;
use media::VideoFrame;

use crate::captions::{Caption, CaptionId};
use crate::project::TextTrack;
use crate::render::{Decoders, Settle};
use crate::video_track::{FramePlan, Overlay};

/// Pixels in the largest frame the preview normally renders, whatever its
/// shape: 720p.
const PREVIEW_PIXELS: f64 = 1280.0 * 720.0;
/// The same when zoomed in: 1080p.
const LARGE_PIXELS: f64 = 1920.0 * 1080.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FrameRequest {
    pub plan: FramePlan,
    pub overlays: Vec<Overlay>,
    /// What plays around them, where it is worth working ahead.
    pub stretch: Option<Stretch>,
    /// What shows over the video now, in the order it is drawn.
    pub items: Vec<(TextTrack, Caption)>,
    /// Timeline seconds, for the items' animations.
    pub time: f64,
    /// Canvas size, fit to the project's shape.
    pub size: (u32, u32),
}

pub(crate) struct Rendered {
    pub frame: VideoFrame,
    /// Where each text, caption and shape rests in this frame, in its
    /// pixels.
    pub boxes: Vec<(TextTrack, CaptionId, ItemBox)>,
    /// Why a background that should be gone is still there.
    pub trouble: Option<String>,
}

pub(crate) struct FrameServer {
    requests: flume::Sender<FrameRequest>,
}

/// Renders requests one after another, keeping what the next may need.
#[derive(Default)]
struct Renderer {
    decoders: Option<Decoders>,
    painter: CaptionPainter,
    /// The last picture without its texts: moving one over a still picture
    /// needn't render the video again.
    video: Option<(FramePlan, Vec<Overlay>, (u32, u32), Vec<u8>)>,
}

impl Renderer {
    fn render(&mut self, request: &FrameRequest) -> Rendered {
        let (width, height) = request.size;
        let kept = self.video.as_ref().is_some_and(|(plan, overlays, size, _)| {
            *size == request.size && *plan == request.plan && *overlays == request.overlays
        });
        let mut trouble = None;
        let mut bgra = if let (true, Some((.., bgra))) = (kept, &self.video) {
            bgra.clone()
        } else {
            let decoders = self.decoders.get_or_insert_with(|| Decoders::new(request.size, true).for_moving());
            // Keeps what was worked out for the pictures, like where people are.
            decoders.resize(request.size);
            let bgra = match &request.stretch {
                // It keeps the picture itself.
                Some(stretch) => {
                    self.video = None;
                    decoders.play(stretch).to_vec()
                }
                None => {
                    let bgra = decoders.render_soon(&request.plan, &request.overlays);
                    self.video = decoders.is_exact().then(|| {
                        (request.plan.clone(), request.overlays.clone(), request.size, bgra.clone())
                    });
                    bgra
                }
            };
            trouble = decoders.take_trouble();
            bgra
        };
        let mut boxes = Vec::new();
        if !request.items.is_empty() {
            let items = || request.items.iter().map(|(_, item)| item);
            self.painter.draw_at(&mut bgra, width, height, items(), request.time);
            boxes = request
                .items
                .iter()
                .zip(self.painter.boxes(width, height, items()))
                .filter_map(|((track, item), found)| Some((*track, item.id, found?)))
                .collect();
        }
        Rendered { frame: VideoFrame { width, height, bgra, time: 0.0 }, boxes, trouble }
    }

    /// Gets ready for what may be asked for next, until `wanted`. True when
    /// the last picture is to be drawn again, better.
    fn settle(&mut self, wanted: impl Fn() -> bool) -> bool {
        let Some(decoders) = &mut self.decoders else { return false };
        while !wanted() {
            match decoders.settle() {
                Settle::Redraw => return true,
                Settle::More => {}
                Settle::Done => break,
            }
        }
        false
    }
}

impl FrameServer {
    pub(crate) fn start() -> (Self, flume::Receiver<Rendered>) {
        let (requests, incoming) = flume::unbounded::<FrameRequest>();
        let (results, frames) = flume::unbounded();
        std::thread::Builder::new()
            .name("video-frames".into())
            .spawn(move || {
                let mut renderer = Renderer::default();
                while let Ok(mut request) = incoming.recv() {
                    while let Ok(newer) = incoming.try_recv() {
                        request = newer;
                    }
                    loop {
                        if results.send(renderer.render(&request)).is_err() {
                            return;
                        }
                        if !renderer.settle(|| !incoming.is_empty() || incoming.is_disconnected()) {
                            break;
                        }
                    }
                }
            })
            .expect("failed to start the video frame thread");
        (Self { requests }, frames)
    }

    pub(crate) fn request(&self, request: FrameRequest) {
        let _ = self.requests.send(request);
    }
}

/// The preview canvas, in the project's shape. `large` is for looking
/// closer; `half` trades sharpness for speed.
pub(crate) fn preview_size(output: (u32, u32), large: bool, half: bool) -> (u32, u32) {
    let (width, height) = (f64::from(output.0.max(1)), f64::from(output.1.max(1)));
    let most = if large { LARGE_PIXELS } else { PREVIEW_PIXELS } / if half { 4.0 } else { 1.0 };
    let scale = (most / (width * height)).sqrt().min(1.0);
    let side = |length: f64| ((length * scale).round() as u32).max(2) & !1;
    (side(width), side(height))
}

pub(crate) fn to_render_image(frame: VideoFrame) -> Arc<RenderImage> {
    // GPUI wants BGRA, which is what the decoder gives; the buffer's
    // nominal Rgba type is only a container here.
    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
        .expect("frame buffer matches its size");
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::{CaptionStyle, CaptionTrack};

    #[test]
    fn every_shape_gets_as_many_pixels() {
        assert_eq!(preview_size((1920, 1080), false, false), (1280, 720));
        assert_eq!(preview_size((1080, 1920), false, false), (720, 1280));
        assert_eq!(preview_size((1920, 1080), false, true), (640, 360));
        assert_eq!(preview_size((3840, 2160), true, false), (1920, 1080));
        // Never larger than the export.
        assert_eq!(preview_size((640, 480), true, false), (640, 480));
    }

    #[test]
    fn texts_are_drawn_with_the_frame() {
        let mut track = CaptionTrack::default();
        let id = track.add_text(0.0, 3.0, "Hi".into(), CaptionStyle::default(), (0.5, 0.5));
        let mut request = FrameRequest {
            plan: FramePlan::Black,
            overlays: Vec::new(),
            stretch: None,
            items: vec![(TextTrack::Texts, track.get(id).unwrap().clone())],
            time: 1.0,
            size: (640, 360),
        };
        let mut renderer = Renderer::default();
        let lit = |rendered: &Rendered| rendered.frame.bgra.chunks_exact(4).any(|pixel| pixel[0] > 200);
        let first = renderer.render(&request);
        assert!(lit(&first));
        assert_eq!((first.boxes[0].0, first.boxes[0].1), (TextTrack::Texts, id));
        assert!((first.boxes[0].2.center.0 - 320.0).abs() < 1.0);
        // The kept picture has no text left on it.
        request.items.clear();
        assert!(!lit(&renderer.render(&request)));
    }
}
