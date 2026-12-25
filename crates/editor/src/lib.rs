//! The OpenCut editing engine, shared by the desktop and Android apps:
//! the timeline model, undo, project files, the audio mixer and time
//! stretch, the frame compositor, caption drawing, export, and automatic
//! captions. No UI here.

use std::sync::OnceLock;

pub mod ahead;
pub mod animation;
pub mod autocaption;
pub mod backward_audio;
pub mod beats;
pub mod caption_render;
pub mod captions;
pub mod cutout;
mod denoise;
mod download;
pub mod effects;
pub mod export;
pub mod fonts;
mod fft;
pub mod filmstrip;
pub mod history;
pub mod keyframes;
pub mod look;
pub mod mask;
pub mod loudness;
pub mod mixer;
#[cfg(target_os = "linux")]
pub mod openh264;
pub mod paths;
pub mod pauses;
mod pixels;
pub mod project_file;
mod raster;
pub mod record;
pub mod render;
pub mod shape;
pub mod sound;
pub mod stretch;
pub mod text_animation;
pub mod text_style;
pub mod video_track;
mod voice;

static APP_VERSION: OnceLock<String> = OnceLock::new();

/// Tells the engine which app version it runs in (written into project
/// files). Defaults to the engine's own version.
pub fn set_app_version(version: &str) {
    let _ = APP_VERSION.set(version.to_string());
}

pub fn app_version() -> &'static str {
    APP_VERSION.get().map_or(env!("CARGO_PKG_VERSION"), String::as_str)
}
