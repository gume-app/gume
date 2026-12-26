//! The engine for the iPhone and iPad app: the same as the Android one
//! (`apps/android/rust`, whose PROTOCOL.md holds here too), called from Swift
//! over the C functions in `include/gume.h`. An open edit, playback sound,
//! filmstrips and recordings are pointers of their own, so none of them waits
//! for the edit. Panics never cross into Swift.

use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use editor::mixer::TrackAudio;
use editor::paths::Access;
use editor::render::Settle;
use serde_json::json;

// Neither knows of Java, so both apps share them.
#[path = "../../../android/rust/src/filmstrip.rs"]
mod filmstrip;
#[path = "../../../android/rust/src/recording.rs"]
mod recording;
#[path = "../../../android/rust/src/samples.rs"]
mod samples;
mod session {
    pub use gume::session::*;
}

use filmstrip::Filmstrip;
use recording::Recording;
use session::Bridge;

/// Bytes given to Swift, which gives them back with `gume_free`. Null when
/// there is nothing.
#[repr(C)]
pub struct GumeBytes {
    data: *mut u8,
    length: usize,
}

impl GumeBytes {
    const NONE: Self = Self { data: std::ptr::null_mut(), length: 0 };

    fn new(bytes: Vec<u8>) -> Self {
        let mut bytes = bytes.into_boxed_slice();
        let given = Self { data: bytes.as_mut_ptr(), length: bytes.len() };
        std::mem::forget(bytes);
        given
    }

    /// `before`, then width and height (little-endian u32s) and RGBA pixels.
    fn picture(before: &[u8], (width, height, rgba): (u32, u32, Vec<u8>)) -> Self {
        let mut bytes = Vec::with_capacity(before.len() + 8 + rgba.len());
        bytes.extend_from_slice(before);
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(&rgba);
        Self::new(bytes)
    }

    fn floats(values: &[f32]) -> Self {
        Self::new(values.iter().flat_map(|value| value.to_ne_bytes()).collect())
    }
}

/// # Safety
/// `bytes` came from this library and is given back once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_free(bytes: GumeBytes) {
    if !bytes.data.is_null() {
        // SAFETY: as `GumeBytes::new` took it apart.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(bytes.data, bytes.length)) });
    }
}

fn guarded<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

fn boxed<T>(value: T) -> *mut c_void {
    Box::into_raw(Box::new(value)).cast()
}

/// Takes back what `boxed` gave out.
///
/// # Safety
/// `handle` came from `boxed::<T>`, and nothing uses it any more.
unsafe fn unboxed<T>(handle: *mut c_void) -> Option<Box<T>> {
    // SAFETY: as above.
    (!handle.is_null()).then(|| unsafe { Box::from_raw(handle.cast()) })
}

/// # Safety
/// `text` is null or ends in a zero.
unsafe fn string(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: as above.
    unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

/// # Safety
/// `data` is null or has `length` values.
unsafe fn slice<'a, T>(data: *const T, length: usize) -> &'a [T] {
    if data.is_null() {
        return &[];
    }
    // SAFETY: as above.
    unsafe { std::slice::from_raw_parts(data, length) }
}

/// # Safety
/// `edit` came from `gume_create`, and `gume_destroy` comes after this.
unsafe fn bridge<'a>(edit: *const c_void) -> &'a Bridge {
    // SAFETY: as above.
    unsafe { &*edit.cast() }
}

/// iOS moves the app's folder with every update, and projects say where their
/// files were: where a file of the app's is now, when it isn't there any more.
fn reach(path: &Path) -> Option<PathBuf> {
    moved(path, &editor::paths::app_data_dir())
}

fn moved(path: &Path, ours: &Path) -> Option<PathBuf> {
    let inside = path.iter().skip_while(|part| Some(*part) != ours.file_name()).skip(1).collect::<PathBuf>();
    let now = ours.join(&inside);
    (!inside.as_os_str().is_empty() && !path.exists() && now.exists()).then_some(now)
}

/// Call once, before anything else.
///
/// # Safety
/// Both texts end in a zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_init(data_dir: *const c_char, version: *const c_char) {
    // SAFETY: as above.
    let (data_dir, version) = unsafe { (string(data_dir), string(version)) };
    guarded((), || {
        editor::paths::set_app_data_dir(data_dir.into());
        let nothing = |_: &Path| None;
        editor::paths::set_access(Access { keep: |_| {}, reach, workshop: nothing, home: || None });
        editor::set_app_version(&version);
        // SAFETY: only sets a number.
        unsafe { media::ffi::av_log_set_level(media::ffi::AV_LOG_ERROR) };
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gume_create() -> *mut c_void {
    guarded(std::ptr::null_mut(), || boxed(Bridge::default()))
}

/// # Safety
/// `edit` came from `gume_create`, and nothing uses it any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_destroy(edit: *mut c_void) {
    // SAFETY: as above.
    guarded((), || drop(unsafe { unboxed::<Bridge>(edit) }));
}

/// Runs a JSON command; returns its answer, or `{"error": …, "code": …}`.
///
/// # Safety
/// `edit` came from `gume_create`; `command` ends in a zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_command(edit: *const c_void, command: *const c_char) -> GumeBytes {
    // SAFETY: as above.
    let (bridge, command) = unsafe { (bridge(edit), string(command)) };
    let crashed = json!({ "error": "The engine stopped unexpectedly", "code": "crashed" });
    let answer = guarded(crashed, || bridge.command(&command).unwrap_or_else(|problem| problem.to_json()));
    GumeBytes::new(answer.to_string().into_bytes())
}

/// # Safety
/// `edit` came from `gume_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_render_frame(
    edit: *const c_void,
    time: f64,
    max_width: u32,
    max_height: u32,
    playing: bool,
    soon: bool,
) -> GumeBytes {
    // SAFETY: as above.
    let bridge = unsafe { bridge(edit) };
    let (width, height) = (max_width.max(2), max_height.max(2));
    let frame = guarded(None, || {
        Some(if soon {
            bridge.render_soon(time, width, height, playing)
        } else {
            bridge.render_frame(time, width, height, playing)
        })
    });
    frame.map_or(GumeBytes::NONE, |frame| GumeBytes::picture(&[], frame))
}

/// 0 when there is nothing left to do, 1 when there is, 2 when the last
/// picture is to be drawn again.
///
/// # Safety
/// `edit` came from `gume_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_settle_frame(edit: *const c_void) -> i32 {
    // SAFETY: as above.
    let bridge = unsafe { bridge(edit) };
    guarded(0, || match bridge.settle() {
        Settle::Done => 0,
        Settle::More => 1,
        Settle::Redraw => 2,
    })
}

/// # Safety
/// `edit` came from `gume_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_thumbnail(edit: *const c_void, media: u64, width: u32, height: u32) -> GumeBytes {
    // SAFETY: as above.
    let bridge = unsafe { bridge(edit) };
    guarded(None, || bridge.thumbnail(media, width.max(2), height.max(2)))
        .map_or(GumeBytes::NONE, |small| GumeBytes::picture(&[], small))
}

/// A filter, effect or transition shown on a picture `gume_thumbnail` gave.
///
/// # Safety
/// The texts end in a zero, and the pictures have the lengths given.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_sample(
    list: *const c_char,
    value: *const c_char,
    from: *const u8,
    from_length: usize,
    to: *const u8,
    to_length: usize,
) -> GumeBytes {
    // SAFETY: as above.
    let (list, value, from, to) =
        unsafe { (string(list), string(value), slice(from, from_length), slice(to, to_length)) };
    guarded(None, || samples::sample(&list, &value, from, to))
        .map_or(GumeBytes::NONE, |made| GumeBytes::picture(&[], made))
}

/// The loudest sample of each fiftieth of a second, as floats.
///
/// # Safety
/// `edit` came from `gume_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_waveform(edit: *const c_void, media: u64) -> GumeBytes {
    // SAFETY: as above.
    let bridge = unsafe { bridge(edit) };
    GumeBytes::floats(&guarded(Vec::new(), || bridge.waveform(media)))
}

/// How a text looks in some style, see `session::text_picture`.
///
/// # Safety
/// `request` ends in a zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_text_picture(request: *const c_char, width: u32, height: u32) -> GumeBytes {
    // SAFETY: as above.
    let request = unsafe { string(request) };
    let (width, height) = (width.clamp(2, 1024), height.clamp(2, 1024));
    guarded(None, || session::text_picture(&request, width, height).ok())
        .map_or(GumeBytes::NONE, |rgba| GumeBytes::picture(&[], (width, height, rgba)))
}

/// Starts reading pictures along a video, and says how many seconds are
/// between them; null when it has none.
///
/// # Safety
/// `edit` came from `gume_create`; `step` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_filmstrip_start(
    edit: *const c_void,
    media: u64,
    height: u32,
    step: *mut f64,
) -> *mut c_void {
    // SAFETY: as above.
    let bridge = unsafe { bridge(edit) };
    let Some(strip) = guarded(None, || Filmstrip::start(bridge, media, height.max(2))) else {
        return std::ptr::null_mut();
    };
    // SAFETY: as above.
    if let Some(step) = unsafe { step.as_mut() } {
        *step = strip.step;
    }
    boxed(strip)
}

/// Waits for the next picture: its place (little-endian u32), then as
/// `gume_render_frame`. Nothing at the end.
///
/// # Safety
/// `strip` came from `gume_filmstrip_start`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_filmstrip_next(strip: *const c_void) -> GumeBytes {
    // SAFETY: as above.
    let strip = unsafe { &*strip.cast::<Filmstrip>() };
    guarded(None, || strip.next()).map_or(GumeBytes::NONE, |(index, width, height, rgba)| {
        GumeBytes::picture(&(index as u32).to_le_bytes(), (width, height, rgba))
    })
}

/// # Safety
/// `strip` came from `gume_filmstrip_start`, and nothing uses it any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_filmstrip_stop(strip: *mut c_void) {
    // SAFETY: as above.
    guarded((), || drop(unsafe { unboxed::<Filmstrip>(strip) }));
}

/// Starts a playback mix from `time`.
///
/// # Safety
/// `edit` came from `gume_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_audio_start(edit: *const c_void, time: f64, rate: u32) -> *mut c_void {
    // SAFETY: as above.
    let bridge = unsafe { bridge(edit) };
    guarded(std::ptr::null_mut(), || boxed(TrackAudio::new(bridge.audio_plan(time), rate)))
}

/// The next stretch of stereo samples, as floats; nothing at the end.
///
/// # Safety
/// `audio` came from `gume_audio_start` and is used from one thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_audio_next(audio: *mut c_void) -> GumeBytes {
    // SAFETY: as above.
    let track = unsafe { &mut *audio.cast::<TrackAudio>() };
    guarded(None, || track.next_chunk()).map_or(GumeBytes::NONE, |chunk| GumeBytes::floats(&chunk))
}

/// # Safety
/// `audio` came from `gume_audio_start`, and nothing uses it any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_audio_stop(audio: *mut c_void) {
    // SAFETY: as above.
    guarded((), || drop(unsafe { unboxed::<TrackAudio>(audio) }));
}

/// Opens a new WAV for a voice-over; null if it can't.
#[unsafe(no_mangle)]
pub extern "C" fn gume_record_start(rate: u32, channels: u16) -> *mut c_void {
    guarded(std::ptr::null_mut(), || Recording::start(rate, channels).map_or(std::ptr::null_mut(), boxed))
}

/// False when the disk is full.
///
/// # Safety
/// `recording` came from `gume_record_start` and is used from one thread;
/// `samples` has `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_record_write(recording: *mut c_void, samples: *const f32, count: usize) -> bool {
    // SAFETY: as above.
    let (recording, samples) = unsafe { (&mut *recording.cast::<Recording>(), slice(samples, count)) };
    guarded(false, || recording.write(samples))
}

/// Closes the file. Its path, or nothing when nothing was kept.
///
/// # Safety
/// `recording` came from `gume_record_start`, and nothing uses it any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gume_record_stop(recording: *mut c_void, keep: bool) -> GumeBytes {
    // SAFETY: as above.
    let path = guarded(None, || unsafe { unboxed::<Recording>(recording) }.and_then(|recording| recording.stop(keep)));
    path.map_or(GumeBytes::NONE, |path| GumeBytes::new(path.display().to_string().into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: GumeBytes) -> String {
        // SAFETY: just made, and given back once.
        unsafe {
            let text = String::from_utf8(slice(bytes.data, bytes.length).to_vec()).unwrap();
            gume_free(bytes);
            text
        }
    }

    #[test]
    fn files_are_found_after_the_app_moved() {
        let folder = std::env::temp_dir().join(format!("ios-reach-{}", std::process::id())).join("Gume");
        let reach = |path: &Path| moved(path, &folder);
        let now = folder.join("media/1/a.mp4");
        std::fs::create_dir_all(now.parent().unwrap()).unwrap();
        std::fs::write(&now, "").unwrap();
        let old = |rest: &str| PathBuf::from("/var/old/Library/Application Support/Gume").join(rest);
        assert_eq!(reach(&old("media/1/a.mp4")), Some(now.clone()));
        assert_eq!(reach(&old("media/2/a.mp4")), None);
        assert_eq!(reach(&now), None);
        assert_eq!(reach(Path::new("/elsewhere/a.mp4")), None);
        let _ = std::fs::remove_dir_all(folder.parent().unwrap());
    }

    #[test]
    fn an_edit_is_made_asked_and_closed() {
        // SAFETY: used as each function says.
        unsafe {
            let edit = gume_create();
            assert!(text(gume_command(edit, c"{\"op\":\"catalog\"}".as_ptr())).contains("TealOrange"));
            assert!(text(gume_command(edit, c"nonsense".as_ptr())).contains("\"error\""));
            for soon in [false, true] {
                let frame = gume_render_frame(edit, 0.0, 64, 64, false, soon);
                let bytes = slice(frame.data, frame.length);
                let side = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
                assert_eq!(bytes.len(), 8 + side(0) * side(4) * 4);
                gume_free(frame);
            }
            assert_eq!(gume_settle_frame(edit), 0);
            assert!(gume_filmstrip_start(edit, 1, 40, std::ptr::null_mut()).is_null());
            let audio = gume_audio_start(edit, 0.0, 48_000);
            assert!(gume_audio_next(audio).data.is_null());
            gume_audio_stop(audio);
            gume_destroy(edit);
            gume_free(GumeBytes::NONE);
        }
    }
}
