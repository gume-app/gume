//! Removing a clip's background: a small neural network finds the people in
//! each picture, and everything else becomes see-through. The fast model is
//! part of the app; the fine one is downloaded once, on first use.
//!
//! The preview always uses the fast one. An export uses the one the clip
//! asks for, and fails rather than use another.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::download::ModelFile;

mod matte;
mod refine;

pub(crate) use matte::Mattes;
pub(crate) use refine::cut_out;

/// Why an export with fine background removal can't start yet: offer
/// [`spawn_download`].
pub const FINE_MODEL_MISSING: &str =
    "Fine background removal needs its model: download it first, or choose Fast for these clips";

/// How a clip's background is removed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cutout {
    /// For the export: the preview is always `Fast`.
    pub quality: Quality,
    /// -1 (tighter around the person) to 1 (looser).
    pub edge: f32,
    /// 0 (crisp) to 1 (a wide, soft edge).
    pub softness: f32,
}

impl Default for Cutout {
    fn default() -> Self {
        Self { quality: Quality::Fast, edge: 0.0, softness: 0.3 }
    }
}

impl Cutout {
    pub fn clamped(self) -> Self {
        Self { edge: self.edge.clamp(-1.0, 1.0), softness: self.softness.clamp(0.0, 1.0), ..self }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Quality {
    #[default]
    Fast,
    /// Better around hair and fingers, and some twenty times slower.
    Fine,
}

impl Quality {
    pub const ALL: [Self; 2] = [Self::Fast, Self::Fine];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast => "Fast",
            Self::Fine => "Fine",
        }
    }

    /// The download size in MB, for the prompt; 0 for the one in the app.
    pub fn megabytes(self) -> u64 {
        self.download().map_or(0, |model| model.megabytes())
    }

    /// Whether it can be used right away.
    pub fn is_ready(self) -> bool {
        self.download().is_none_or(|model| model.is_downloaded())
    }

    /// The file it needs, if that isn't part of the app.
    fn download(self) -> Option<ModelFile> {
        match self {
            Self::Fast => None,
            // MODNet (Ke et al.), Apache-2.0.
            Self::Fine => Some(ModelFile {
                what: "background removal model",
                url: "https://huggingface.co/Xenova/modnet/resolve/\
                      fa2fa546052fba4c08921230a26cc69a333fca12/onnx/model.onnx"
                    .into(),
                file: "modnet.onnx",
                size: 25_888_640,
                sha256: "07c308cf0fc7e6e8b2065a12ed7fc07e1de8febb7dc7839d7b7f15dd66584df9",
            }),
        }
    }
}

pub enum DownloadEvent {
    /// 0 to 1.
    Progress(f32),
    Done,
    Failed(String),
}

/// Downloads what `quality` needs, unless it is there. Setting `cancel`
/// ends it with `Failed("Cancelled")`.
pub fn spawn_download(quality: Quality, cancel: Arc<AtomicBool>) -> flume::Receiver<DownloadEvent> {
    let (events, receiver) = flume::unbounded();
    std::thread::Builder::new()
        .name("model-download".into())
        .spawn(move || {
            let progress = |fraction| {
                let _ = events.send(DownloadEvent::Progress(fraction));
            };
            let result = match quality.download() {
                Some(model) if !model.is_downloaded() => model.download(&cancel, progress),
                _ => Ok(()),
            };
            let _ = events.send(match result {
                Ok(()) => DownloadEvent::Done,
                Err(error) => DownloadEvent::Failed(error),
            });
        })
        .expect("failed to start the model download thread");
    receiver
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    use super::*;
    use crate::look::Look;
    use crate::render::Decoders;
    use crate::video_track::{Background, FramePlan, FrameSource};

    fn source(path: &Path, time: f64, cutout: Cutout) -> FrameSource {
        FrameSource {
            path: path.into(),
            time,
            fill: false,
            look: Look { cutout: Some(cutout), ..Look::default() },
            reversed: false,
            effects: Vec::new(),
            clip_time: 0.0,
            shown: 1.0,
            background: Background::Color(0x00_C8_50),
        }
    }

    /// Cuts three seconds of a video out in both qualities, for looking at,
    /// and measures: `OPENCUT_CUTOUT_VIDEO=clip.webm OPENCUT_CUTOUT_OUT=dir
    /// cargo test --release -p opencut-editor cuts_out -- --ignored --nocapture`.
    #[test]
    #[ignore = "to look at"]
    fn cuts_out_real_footage() {
        let video = PathBuf::from(std::env::var_os("OPENCUT_CUTOUT_VIDEO").expect("a video"));
        let out = PathBuf::from(std::env::var_os("OPENCUT_CUTOUT_OUT").expect("a folder"));
        let name = video.file_stem().unwrap().to_string_lossy().into_owned();
        let info = media::probe(&video).unwrap().video.unwrap();
        let size = if info.width > info.height { (1920, 1080) } else { (1080, 1920) };
        let (from, count) = (8.0, 75);
        for quality in Quality::ALL.into_iter().filter(|quality| quality.is_ready()) {
            let cutout = Cutout { quality, ..Cutout::default() };
            // The steps by themselves.
            let mut decoder = media::VideoDecoder::open(&video, size.0, size.1).unwrap().with_upscale();
            let mut mattes = Mattes::new(true);
            let (mut looking, mut cutting) = (Vec::new(), Vec::new());
            for n in 0..count {
                let mut frame = decoder.frame_at(from + n as f64 / 25.0).unwrap().unwrap();
                let start = Instant::now();
                let matte = mattes.matte(&video, &frame, false, quality).unwrap();
                looking.push(start.elapsed().as_secs_f64() * 1e3);
                let start = Instant::now();
                cut_out(&mut frame, matte, &cutout);
                cutting.push(start.elapsed().as_secs_f64() * 1e3);
            }
            for times in [&mut looking, &mut cutting] {
                times.sort_by(f64::total_cmp);
            }
            let (matte, cut) = (looking[count / 2], cutting[count / 2]);
            println!("{name} {quality:?} {size:?}: matte {matte:.1} ms, cut {cut:.1} ms, both {:.1} ms", matte + cut);

            let mut decoders = Decoders::new(size, true).with_chosen_cutouts();
            for n in 0..count {
                let canvas = decoders.render(&FramePlan::Single(source(&video, from + n as f64 / 25.0, cutout)));
                assert_eq!(decoders.take_trouble(), None);
                if n % 12 == 0 || (30..34).contains(&n) {
                    media::save_png(&out.join(format!("{name}-{}-{n:02}.png", quality.label())), size.0, size.1, &canvas)
                        .unwrap();
                }
            }
        }
    }
}
