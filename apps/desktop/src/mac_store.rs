//! What the Mac App Store's version does its own way. It runs in a sandbox:
//! the app reaches its own folder, and the files a person picked, dropped or
//! opened, only until it closes. To open them again later it keeps a
//! "bookmark" of each, that macOS gave it (see `editor::paths::Access`).
//!
//! Only with the feature `mac-store`; every other version has none of this.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_foundation::{
    NSData, NSFileManager, NSHomeDirectoryForUser, NSSearchPathDirectory, NSSearchPathDomainMask, NSString, NSURL,
    NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions, NSUserName,
};

/// Where the files used so far are, by where they were; `None` for those
/// macOS no longer lets the app at.
static REACHED: LazyLock<Mutex<HashMap<PathBuf, Option<PathBuf>>>> = LazyLock::new(Default::default);

/// Call once, before anything looks for a file.
pub(crate) fn set_up() {
    editor::paths::set_access(editor::paths::Access { keep, reach, workshop, home });
}

/// Whether macOS really runs the app in a sandbox: not when it is started
/// from a build folder.
fn is_sandboxed() -> bool {
    std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some()
}

fn url(path: &Path) -> Option<Retained<NSURL>> {
    Some(NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?)))
}

fn path_of(url: &NSURL) -> Option<PathBuf> {
    url.path().map(|path| PathBuf::from(path.to_string()))
}

/// The app's own files need no bookmark.
fn is_ours(path: &Path) -> bool {
    path.starts_with(editor::paths::app_data_dir())
}

fn bookmark_file(path: &Path) -> PathBuf {
    // FNV-1a: the same in every version of the app.
    let hash = path.as_os_str().as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    editor::paths::app_data_dir().join("bookmarks").join(format!("{hash:016x}"))
}

fn keep(path: &Path) {
    if !is_sandboxed() || is_ours(path) {
        return;
    }
    if REACHED.lock().unwrap().get(path).is_some_and(|now| now.as_deref() == Some(path)) {
        return;
    }
    if let Some(bookmark) = bookmark(path) {
        let file = bookmark_file(path);
        let _ = std::fs::create_dir_all(file.parent().expect("in a folder"));
        if std::fs::write(file, bookmark).is_ok() {
            REACHED.lock().unwrap().insert(path.to_path_buf(), Some(path.to_path_buf()));
        }
    }
}

fn bookmark(path: &Path) -> Option<Vec<u8>> {
    let data = url(path)?
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::WithSecurityScope,
            None,
            None,
        )
        .ok()?;
    Some(data.to_vec())
}

/// Screens ask for the recent projects each time they are drawn, so every
/// file is looked up once.
fn reach(path: &Path) -> Option<PathBuf> {
    if !is_sandboxed() || is_ours(path) {
        return None;
    }
    if let Some(known) = REACHED.lock().unwrap().get(path) {
        return known.clone();
    }
    // Picked again since, perhaps: then nothing is to be opened.
    let found = if std::fs::File::open(path).is_ok() { None } else { open_bookmark(path) };
    if let Some(now) = &found {
        REACHED.lock().unwrap().insert(path.to_path_buf(), Some(now.clone()));
        // Moved or renamed: the project will say the new place from now on.
        keep(now);
    }
    found
}

fn open_bookmark(path: &Path) -> Option<PathBuf> {
    let data = NSData::with_bytes(&std::fs::read(bookmark_file(path)).ok()?);
    let mut stale = Bool::NO;
    // SAFETY: `stale` outlives the call. The access is for as long as the app
    // is open, so it is never given back: its projects may want it any time.
    unsafe {
        let url = NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &data,
            NSURLBookmarkResolutionOptions::WithSecurityScope | NSURLBookmarkResolutionOptions::WithoutUI,
            None,
            &mut stale,
        )
        .ok()?;
        url.startAccessingSecurityScopedResource().then(|| path_of(&url))?
    }
}

fn workshop(path: &Path) -> Option<PathBuf> {
    if !is_sandboxed() || is_ours(path) {
        return None;
    }
    let folder = NSFileManager::defaultManager().URLForDirectory_inDomain_appropriateForURL_create_error(
        NSSearchPathDirectory::ItemReplacementDirectory,
        NSSearchPathDomainMask::UserDomainMask,
        Some(&*url(path)?),
        true,
    );
    folder.ok().and_then(|folder| path_of(&folder)).or_else(|| Some(std::env::temp_dir()))
}

/// `HOME` is the sandbox's own folder.
fn home() -> Option<PathBuf> {
    NSHomeDirectoryForUser(Some(&NSUserName())).map(|home| PathBuf::from(home.to_string()))
}

// GPUI calls these two for blurred windows on macOS 11, which Gume doesn't
// have. They are Apple's own, and the App Store refuses apps that name them:
// with these here, the app doesn't.
#[unsafe(no_mangle)]
extern "C" fn CGSMainConnectionID() -> *mut c_void {
    std::ptr::null_mut()
}

#[unsafe(no_mangle)]
extern "C" fn CGSSetWindowBackgroundBlurRadius(_: *mut c_void, _: isize, _: i64) -> i32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_the_persons() {
        assert!(home().is_some_and(|home| home.is_dir() && !home.to_string_lossy().contains("/Containers/")));
    }

    #[test]
    fn outside_a_sandbox_files_are_simply_there() {
        assert_eq!(reach(Path::new("/tmp/a.mp4")), None);
        assert_eq!(workshop(Path::new("/tmp/a.mp4")), None);
    }

    #[test]
    fn each_file_has_its_own_bookmark() {
        assert_ne!(bookmark_file(Path::new("/a/b.mp4")), bookmark_file(Path::new("/a/c.mp4")));
    }
}
