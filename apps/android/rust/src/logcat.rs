//! Sends FFmpeg's log to logcat (tag "Gume"); on Android its default
//! stderr output goes nowhere, which hides why a codec failed.

use std::ffi::{c_char, c_int, c_void};

use media::ffi;

/// `va_list` as a C parameter: on x86-64 (the emulator) it is an array,
/// which C passes as a pointer.
#[cfg(target_arch = "x86_64")]
type VaList = *mut ffi::__va_list_tag;
#[cfg(not(target_arch = "x86_64"))]
type VaList = ffi::va_list;

#[cfg(target_os = "android")]
#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

unsafe extern "C" {
    fn vsnprintf(buffer: *mut c_char, size: usize, format: *const c_char, args: VaList) -> c_int;
}

/// Writes one line to logcat (or stderr off Android, for tests).
pub fn write(priority: i32, text: &str) {
    #[cfg(target_os = "android")]
    {
        let tag = c"Gume";
        let text = std::ffi::CString::new(text.replace('\0', "")).unwrap_or_default();
        // SAFETY: both are valid NUL-terminated strings.
        unsafe { __android_log_write(priority, tag.as_ptr(), text.as_ptr()) };
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("[{priority}] {text}");
}

unsafe extern "C" fn callback(_: *mut c_void, level: c_int, format: *const c_char, args: VaList) {
    // SAFETY: plain C call; FFmpeg checks the level itself only for its
    // default callback, so filter here too.
    if level > unsafe { ffi::av_log_get_level() } || format.is_null() {
        return;
    }
    let mut buffer = [0 as c_char; 1024];
    // SAFETY: `format` and `args` come from FFmpeg as a printf pair.
    let written = unsafe { vsnprintf(buffer.as_mut_ptr(), buffer.len(), format, args) };
    if written <= 0 {
        return;
    }
    // SAFETY: vsnprintf NUL-terminates within the buffer.
    let line = unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) }.to_string_lossy();
    // Android priorities: 6 error, 5 warn, 4 info, 3 debug.
    let priority = match level {
        l if l <= ffi::AV_LOG_ERROR => 6,
        l if l <= ffi::AV_LOG_WARNING => 5,
        l if l <= ffi::AV_LOG_INFO => 4,
        _ => 3,
    };
    write(priority, line.trim_end());
}

/// Routes FFmpeg's log to logcat, info and up: codec setup notes are
/// what explains a failed export on some phone.
pub fn route_ffmpeg_log() {
    media::init();
    let level = ffi::AV_LOG_INFO;
    // SAFETY: setting FFmpeg's global log hooks.
    unsafe {
        ffi::av_log_set_level(level);
        ffi::av_log_set_callback(Some(callback));
    }
}
