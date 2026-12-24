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
mod tidy;

pub(crate) use matte::{Found, Looks, Mattes, Small};
pub(crate) use refine::{Room, cut_out};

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
pub(crate) mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    use super::*;
    use crate::look::{Crop, Look};
    use crate::mask::Mask;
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

    pub(crate) fn person() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/person.jpg")
    }

    const SIZE: (usize, usize) = (640, 360);

    fn render(source: FrameSource) -> Vec<u8> {
        let mut decoders = Decoders::new((SIZE.0 as u32, SIZE.1 as u32), true);
        let canvas = decoders.render(&FramePlan::Single(source));
        assert_eq!(decoders.take_trouble(), None);
        canvas
    }

    /// Whether the color put behind shows at a point (0 to 1).
    fn empty(canvas: &[u8], x: f32, y: f32) -> bool {
        let (x, y) = ((x * SIZE.0 as f32) as usize, (y * SIZE.1 as f32) as usize);
        let at = (y.min(SIZE.1 - 1) * SIZE.0 + x.min(SIZE.0 - 1)) * 4;
        canvas[at..at + 3] == [0x50, 0xC8, 0]
    }

    /// The share of points where two pictures disagree on what is empty;
    /// `find` says where a point of the first is in the second.
    fn apart(a: &[u8], b: &[u8], find: impl Fn(f32, f32) -> (f32, f32)) -> f32 {
        let points = (0..160 * 90).map(|n| ((n % 160) as f32 + 0.5, (n / 160) as f32 + 0.5));
        let differ = points.filter(|&(x, y)| {
            let (x, y) = (x / 160.0, y / 90.0);
            let (there_x, there_y) = find(x, y);
            empty(a, x, y) != empty(b, there_x, there_y)
        });
        differ.count() as f32 / (160.0 * 90.0)
    }

    #[test]
    fn people_stay_and_the_rest_goes() {
        let canvas = render(source(&person(), 0.0, Cutout::default()));
        for (x, y) in [(0.48, 0.3), (0.48, 0.75), (0.3, 0.85)] {
            assert!(!empty(&canvas, x, y), "the person at {x}, {y}");
        }
        for (x, y) in [(0.05, 0.05), (0.1, 0.6), (0.5, 0.05), (0.9, 0.2), (0.95, 0.95)] {
            assert!(empty(&canvas, x, y), "the background at {x}, {y}");
        }
    }

    #[test]
    fn the_cut_follows_the_picture_wherever_it_goes() {
        let with = |change: &dyn Fn(&mut Look)| {
            let mut source = source(&person(), 0.0, Cutout::default());
            change(&mut source.look);
            render(source)
        };
        let plain = with(&|_| {});
        let mirrored = with(&|look| look.flip_h = true);
        assert!(apart(&mirrored, &plain, |x, y| (1.0 - x, y)) < 0.005);
        let turned = with(&|look| look.rotation = 180.0);
        assert!(apart(&turned, &plain, |x, y| (1.0 - x, 1.0 - y)) < 0.01);
        let zoomed = with(&|look| look.zoom = 2.0);
        assert!(apart(&zoomed, &plain, |x, y| (0.25 + x / 2.0, 0.25 + y / 2.0)) < 0.02);
        // The network still sees the whole picture.
        let crop = Crop { left: 0.3, right: 0.2, top: 0.1, bottom: 0.4 };
        let cropped = with(&|look| look.crop = crop);
        assert!(apart(&cropped, &plain, |x, y| (0.3 + x / 2.0, 0.1 + y / 2.0)) < 0.02);
        // Another color for the person changes nothing about the cut.
        let gray = with(&|look| look.color.saturation = 0.0);
        assert!(apart(&gray, &plain, |x, y| (x, y)) < 0.005);
    }

    #[test]
    fn masks_and_opacity_work_on_what_is_left() {
        let mut half = source(&person(), 0.0, Cutout::default());
        half.look.mask = Some(Mask { invert: true, ..Mask::default() });
        let masked = render(half);
        assert!(empty(&masked, 0.48, 0.5), "the mask takes the person's middle");
        assert!(!empty(&masked, 0.48, 0.98) && empty(&masked, 0.05, 0.05));
        let mut faint = source(&person(), 0.0, Cutout::default());
        faint.look.opacity = 0.0;
        assert!(empty(&render(faint), 0.48, 0.5));
    }

    /// Twenty frames of the person moving to the right.
    pub(crate) fn moving(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("opencut-cutout-{}-{name}.mp4", std::process::id()));
        let (width, height) = (SIZE.0 as u32, SIZE.1 as u32);
        let still = media::VideoDecoder::open(&person(), width, height).unwrap().frame_at(0.0).unwrap().unwrap();
        let settings =
            media::EncodeSettings { width, height, frame_rate: 25, sample_rate: 48_000, bits_per_pixel: 0.3 };
        let mut encoder = media::Encoder::create(&path, settings).unwrap();
        for n in 0..20 {
            let mut bgra = still.bgra.clone();
            for (out, from) in bgra.chunks_exact_mut(SIZE.0 * 4).zip(still.bgra.chunks_exact(SIZE.0 * 4)) {
                out[n * 2 * 4..].copy_from_slice(&from[..(SIZE.0 - n * 2) * 4]);
            }
            encoder.write_video(&bgra).unwrap();
            encoder.write_audio(&[0.0; 48_000 / 25 * 2]).unwrap();
        }
        encoder.finish().unwrap();
        path
    }

    #[test]
    fn jumping_playing_and_reverse_look_the_same() {
        let video = moving("ways");
        let (width, height) = (SIZE.0 as u32, SIZE.1 as u32);
        let at = |n: usize, reversed: bool| FrameSource {
            reversed,
            ..source(&video, (n as f64 + 0.5) / 25.0, Cutout::default())
        };
        let play = |frames: &mut dyn Iterator<Item = usize>, reversed| {
            let mut decoders = Decoders::new((width, height), true);
            frames.map(|n| decoders.render(&FramePlan::Single(at(n, reversed)))).last().unwrap()
        };
        let same = |x, y| (x, y);
        let jumped = render(at(10, false));
        let played = play(&mut (6..=10), false);
        assert!(apart(&jumped, &played, same) < 0.005, "{}", apart(&jumped, &played, same));
        let backwards = play(&mut (10..15).rev(), true);
        assert!(apart(&jumped, &backwards, same) < 0.01, "{}", apart(&jumped, &backwards, same));
        assert!(apart(&render(at(10, true)), &backwards, same) < 0.005);
        // Held, as in a freeze frame, nothing trembles.
        assert_eq!(play(&mut [10; 2].into_iter(), false), jumped);
        // It moved with the person.
        let first = render(at(0, false));
        assert!(apart(&jumped, &first, |x, y| (x - 20.0 / 640.0, y)) < 0.02);
        let _ = std::fs::remove_file(video);
    }

    #[test]
    fn no_picture_is_looked_at_twice() {
        let video = moving("once");
        let mut mattes = Mattes::new(false);
        let mut look = |size: (u32, u32), n: usize| {
            let mut decoder = media::VideoDecoder::open(&video, size.0, size.1).unwrap();
            let frame = decoder.frame_at((n as f64 + 0.5) / 25.0).unwrap().unwrap();
            // The preview never asks the fine one.
            mattes.matte_of(&video, &frame, Quality::Fine).unwrap();
            mattes.runs
        };
        assert_eq!([0, 1, 2, 1, 0].map(|n| look((640, 360), n)), [1, 2, 3, 3, 3]);
        assert_eq!(look((320, 180), 2), 3, "nor at another size");
        let _ = std::fs::remove_file(video);
    }

    #[test]
    fn without_its_model_the_fine_quality_says_so() {
        if Quality::Fine.is_ready() {
            return;
        }
        let fine = Cutout { quality: Quality::Fine, ..Cutout::default() };
        let plan = FramePlan::Single(source(&person(), 0.0, fine));
        let mut decoders = Decoders::new((320, 180), true).with_chosen_cutouts();
        decoders.render(&plan);
        assert_eq!(decoders.take_trouble().as_deref(), Some(FINE_MODEL_MISSING));
        // The preview does without.
        let mut preview = Decoders::new((320, 180), true);
        preview.render(&plan);
        assert_eq!(preview.take_trouble(), None);
    }

    #[test]
    fn looks_without_it_are_saved_as_before() {
        let plain = serde_json::to_value(Look::default()).unwrap();
        assert!(plain.get("cutout").is_none());
        assert_eq!(serde_json::from_value::<Look>(plain).unwrap(), Look::default());
        let look = Look {
            cutout: Some(Cutout { quality: Quality::Fine, edge: -0.5, softness: 0.7 }),
            ..Look::default()
        };
        let json = serde_json::to_string(&look).unwrap();
        assert_eq!(serde_json::from_str::<Look>(&json).unwrap(), look);
        let partial: Look = serde_json::from_str(r#"{"cutout": {}}"#).unwrap();
        assert_eq!(partial.cutout, Some(Cutout::default()));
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
            let (mut mattes, mut room) = (Mattes::new(true), Room::default());
            let (mut looking, mut cutting) = (Vec::new(), Vec::new());
            for n in 0..count {
                let mut frame = decoder.frame_at(from + n as f64 / 25.0).unwrap().unwrap();
                let start = Instant::now();
                let matte = mattes.matte_of(&video, &frame, quality).unwrap();
                looking.push(start.elapsed().as_secs_f64() * 1e3);
                let start = Instant::now();
                cut_out(&mut frame, matte.matte(), &cutout, &mut room);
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

    /// What the preview spends on a frame, with and without a cut-out:
    /// `OPENCUT_CUTOUT_VIDEO=clip.webm cargo test --release -p opencut-editor
    /// preview_times -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn preview_times() {
        let video = PathBuf::from(std::env::var_os("OPENCUT_CUTOUT_VIDEO").expect("a video"));
        let info = media::probe(&video).unwrap().video.unwrap();
        for long in [960, 1280] {
            let short = long * 9 / 16;
            let size = if info.width > info.height { (long, short) } else { (short, long) };
            let mut decoders = [Decoders::new(size, true), Decoders::new(size, true)];
            let mut spent = [Vec::new(), Vec::new()];
            // Side by side, so that other programs slow both down alike.
            for n in 0..150 {
                for (on, (decoders, spent)) in decoders.iter_mut().zip(&mut spent).enumerate() {
                    let mut plan = source(&video, 8.0 + n as f64 / 30.0, Cutout::default());
                    if on == 0 {
                        plan.look.cutout = None;
                    }
                    let start = Instant::now();
                    decoders.render(&FramePlan::Single(plan));
                    spent.push(start.elapsed().as_secs_f64() * 1e3);
                }
            }
            for (name, spent) in ["off", "on"].iter().zip(&mut spent) {
                spent.sort_by(f64::total_cmp);
                println!("{size:?} {name}: calm {:.1} ms, middle {:.1} ms", spent[15], spent[75]);
            }
        }
    }
}
