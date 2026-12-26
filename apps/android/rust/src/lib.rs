//! JNI entry points for the Android app (`app.opencut.android.Engine`).
//! An open edit is a boxed `Bridge` behind a `jlong` handle; playback
//! audio, filmstrips and recordings have handles of their own, so none of
//! them waits for the edit. Panics never cross into Java.

// The catalog and the state are large pieces of JSON.
#![recursion_limit = "256"]

mod filmstrip;
mod logcat;
mod recording;
mod samples;
pub mod session;

use std::panic::{AssertUnwindSafe, catch_unwind};

use editor::mixer::TrackAudio;
use editor::render::Settle;
use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JFloatArray, JString};
use jni::sys::{jboolean, jbyteArray, jdouble, jfloatArray, jint, jlong, jstring};
use serde_json::json;

use filmstrip::Filmstrip;
use recording::Recording;
use session::Bridge;

fn bridge<'a>(handle: jlong) -> &'a Bridge {
    // SAFETY: handles come from `create` and live until `destroy`.
    unsafe { &*(handle as *const Bridge) }
}

fn boxed<T>(value: T) -> jlong {
    Box::into_raw(Box::new(value)) as jlong
}

/// Takes back what `boxed` gave out.
///
/// # Safety
/// `handle` came from `boxed::<T>`, and nothing uses it any more.
unsafe fn unboxed<T>(handle: jlong) -> Option<Box<T>> {
    // SAFETY: as above.
    (handle != 0).then(|| unsafe { Box::from_raw(handle as *mut T) })
}

fn string(env: &mut JNIEnv, value: &JString) -> String {
    env.get_string(value).map(Into::into).unwrap_or_default()
}

fn to_java(env: &mut JNIEnv, value: &str) -> jstring {
    env.new_string(value).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// `before`, then width and height (little-endian u32s) and RGBA pixels.
fn picture(env: &mut JNIEnv, before: &[u8], width: u32, height: u32, rgba: &[u8]) -> jbyteArray {
    let mut bytes = Vec::with_capacity(before.len() + 8 + rgba.len());
    bytes.extend_from_slice(before);
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(rgba);
    env.byte_array_from_slice(&bytes).map(|a| a.into_raw()).unwrap_or(std::ptr::null_mut())
}

fn floats(env: &mut JNIEnv, values: &[f32]) -> jfloatArray {
    let Ok(array) = env.new_float_array(values.len() as i32) else {
        return std::ptr::null_mut();
    };
    let _ = env.set_float_array_region(&array, 0, values);
    array.into_raw()
}

fn guarded<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_init(
    mut env: JNIEnv,
    _: JClass,
    data_dir: JString,
    version: JString,
) {
    let data_dir = string(&mut env, &data_dir);
    let version = string(&mut env, &version);
    guarded((), || {
        editor::paths::set_app_data_dir(data_dir.into());
        editor::set_app_version(&version);
        logcat::route_ffmpeg_log();
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_create(_: JNIEnv, _: JClass) -> jlong {
    guarded(0, || boxed(Bridge::default()))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_destroy(_: JNIEnv, _: JClass, handle: jlong) {
    // SAFETY: made by `create`, destroyed once.
    guarded((), || drop(unsafe { unboxed::<Bridge>(handle) }));
}

/// Runs a JSON command; returns its answer, or `{"error": …, "code": …}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_command(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    command: JString,
) -> jstring {
    let command = string(&mut env, &command);
    let crashed = json!({ "error": "The engine stopped unexpectedly", "code": "crashed" });
    let answer = guarded(crashed, || {
        bridge(handle).command(&command).unwrap_or_else(|problem| problem.to_json())
    });
    to_java(&mut env, &answer.to_string())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_renderFrame(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    time: jdouble,
    max_width: jint,
    max_height: jint,
    playing: jboolean,
    soon: jboolean,
) -> jbyteArray {
    let (width, height) = (max_width.max(2) as u32, max_height.max(2) as u32);
    let frame = guarded(None, || {
        let (bridge, playing) = (bridge(handle), playing != 0);
        Some(if soon != 0 {
            bridge.render_soon(time, width, height, playing)
        } else {
            bridge.render_frame(time, width, height, playing)
        })
    });
    match frame {
        Some((w, h, rgba)) => picture(&mut env, &[], w, h, &rgba),
        None => std::ptr::null_mut(),
    }
}

/// 0 when there is nothing left to do, 1 when there is, 2 when the last
/// picture is to be drawn again.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_settleFrame(_: JNIEnv, _: JClass, handle: jlong) -> jint {
    guarded(0, || match bridge(handle).settle() {
        Settle::Done => 0,
        Settle::More => 1,
        Settle::Redraw => 2,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_thumbnail(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    media: jlong,
    width: jint,
    height: jint,
) -> jbyteArray {
    let small = guarded(None, || bridge(handle).thumbnail(media as u64, width.max(2) as u32, height.max(2) as u32));
    match small {
        Some((w, h, rgba)) => picture(&mut env, &[], w, h, &rgba),
        None => std::ptr::null_mut(),
    }
}

/// A filter, effect or transition shown on a picture `thumbnail` gave.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_sample(
    mut env: JNIEnv,
    _: JClass,
    list: JString,
    value: JString,
    from: JByteArray,
    to: JByteArray,
) -> jbyteArray {
    let (list, value) = (string(&mut env, &list), string(&mut env, &value));
    let from = env.convert_byte_array(&from).unwrap_or_default();
    let to = env.convert_byte_array(&to).unwrap_or_default();
    match guarded(None, || samples::sample(&list, &value, &from, &to)) {
        Some((w, h, rgba)) => picture(&mut env, &[], w, h, &rgba),
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_waveform(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    media: jlong,
) -> jfloatArray {
    let peaks = guarded(Vec::new(), || bridge(handle).waveform(media as u64));
    floats(&mut env, &peaks)
}

/// How a text looks in some style, see `session::text_picture`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_textPicture(
    mut env: JNIEnv,
    _: JClass,
    request: JString,
    width: jint,
    height: jint,
) -> jbyteArray {
    let request = string(&mut env, &request);
    let (width, height) = (width.clamp(2, 1024) as u32, height.clamp(2, 1024) as u32);
    match guarded(None, || session::text_picture(&request, width, height).ok()) {
        Some(rgba) => picture(&mut env, &[], width, height, &rgba),
        None => std::ptr::null_mut(),
    }
}

/// Starts reading pictures along a video; 0 when it has none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_filmstripStart(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    media: jlong,
    height: jint,
) -> jlong {
    guarded(0, || Filmstrip::start(bridge(handle), media as u64, height.max(2) as u32).map_or(0, boxed))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_filmstripStep(_: JNIEnv, _: JClass, strip: jlong) -> jdouble {
    // SAFETY: made by `filmstripStart`, until `filmstripStop`.
    unsafe { &*(strip as *const Filmstrip) }.step
}

/// Waits for the next picture: its place, then as `renderFrame`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_filmstripNext(
    mut env: JNIEnv,
    _: JClass,
    strip: jlong,
) -> jbyteArray {
    // SAFETY: made by `filmstripStart`, until `filmstripStop`.
    let strip = unsafe { &*(strip as *const Filmstrip) };
    match guarded(None, || strip.next()) {
        Some((index, w, h, rgba)) => picture(&mut env, &(index as u32).to_le_bytes(), w, h, &rgba),
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_filmstripStop(_: JNIEnv, _: JClass, strip: jlong) {
    // SAFETY: made by `filmstripStart`, stopped once.
    guarded((), || drop(unsafe { unboxed::<Filmstrip>(strip) }));
}

/// Starts a playback mix from `time`; returns its own handle.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_audioStart(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    time: jdouble,
    rate: jint,
) -> jlong {
    guarded(0, || boxed(TrackAudio::new(bridge(handle).audio_plan(time), rate as u32)))
}

/// The next stretch of stereo samples; empty at the end.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_audioNext(
    mut env: JNIEnv,
    _: JClass,
    audio: jlong,
) -> jfloatArray {
    let chunk = guarded(Vec::new(), || {
        // SAFETY: made by `audioStart`, used from one thread, until `audioStop`.
        let track = unsafe { (audio as *mut TrackAudio).as_mut() };
        track.and_then(|track| track.next_chunk()).unwrap_or_default()
    });
    floats(&mut env, &chunk)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_audioStop(_: JNIEnv, _: JClass, audio: jlong) {
    // SAFETY: made by `audioStart`, stopped once.
    guarded((), || drop(unsafe { unboxed::<TrackAudio>(audio) }));
}

/// Opens a new WAV for a voice-over; 0 if it can't.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_recordStart(
    _: JNIEnv,
    _: JClass,
    rate: jint,
    channels: jint,
) -> jlong {
    guarded(0, || Recording::start(rate as u32, channels as u16).map_or(0, boxed))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_recordWrite(
    env: JNIEnv,
    _: JClass,
    recording: jlong,
    samples: JFloatArray,
    count: jint,
) -> jboolean {
    let mut chunk = vec![0.0; count.max(0) as usize];
    if env.get_float_array_region(&samples, 0, &mut chunk).is_err() {
        return 0;
    }
    // SAFETY: made by `recordStart`, used from one thread, until `recordStop`.
    let recording = unsafe { &mut *(recording as *mut Recording) };
    guarded(false, || recording.write(&chunk)) as jboolean
}

/// Closes the file. Its path, or "" when nothing was kept.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_recordStop(
    mut env: JNIEnv,
    _: JClass,
    recording: jlong,
    keep: jboolean,
) -> jstring {
    let path = guarded(None, || {
        // SAFETY: made by `recordStart`, stopped once.
        unsafe { unboxed::<Recording>(recording) }.and_then(|recording| recording.stop(keep != 0))
    });
    to_java(&mut env, &path.map(|path| path.display().to_string()).unwrap_or_default())
}

/// Whether captions of "fast", "better" or "best" quality need no download.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_opencut_android_Engine_modelDownloaded(
    mut env: JNIEnv,
    _: JClass,
    quality: JString,
) -> jboolean {
    let quality = match string(&mut env, &quality).to_lowercase().as_str() {
        "fast" => editor::autocaption::Quality::Fast,
        "best" => editor::autocaption::Quality::Best,
        _ => editor::autocaption::Quality::Better,
    };
    guarded(false, || quality.is_downloaded()) as jboolean
}
