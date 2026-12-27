//! Where the app keeps its own files: speech models, the recent projects
//! list and the autosave, in the platform's per-user app data folder.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Sets the app data folder, for platforms that hand one to the app
/// (Android's files dir). Call once, before anything else.
pub fn set_app_data_dir(dir: PathBuf) {
    let _ = DATA_DIR.set(dir);
}

pub fn app_data_dir() -> PathBuf {
    if let Some(dir) = DATA_DIR.get() {
        return dir.clone();
    }
    let folder = data_folder().unwrap_or_else(std::env::temp_dir);
    folder.join(if cfg!(any(target_os = "macos", windows)) { "Gume" } else { "gume" })
}

/// Where the apps of this person keep their own files.
fn data_folder() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Application Support"))
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home().map(|home| home.join(".local/share")))
    }
}

/// Gume was called OpenCut. Its first start brings over what that kept: the
/// speech models, the recent projects and unsaved work. Nothing is taken from
/// the old folder, so OpenCut goes on as it was.
pub fn bring_old_data() {
    let new = app_data_dir();
    let old = data_folder().map(|folder| folder.join(if cfg!(any(target_os = "macos", windows)) { "OpenCut" } else { "opencut" }));
    if let Some(old) = old.filter(|old| old.is_dir() && !new.exists()) {
        // Whole or not at all.
        let partial = new.with_extension(format!("new-{}", std::process::id()));
        if bring(&old, &partial).and_then(|()| std::fs::rename(&partial, &new)).is_err() {
            let _ = std::fs::remove_dir_all(&partial);
        }
    }
}

fn bring(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(new)?;
    for entry in std::fs::read_dir(old)? {
        let entry = entry?;
        let (from, to) = (entry.path(), new.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            bring(&from, &to)?;
        } else if kind.is_file() {
            // Models are hundreds of megabytes and never written again: the
            // same file under two names, where the disk can.
            let shared = entry.metadata()?.len() > 1 << 20 && std::fs::hard_link(&from, &to).is_ok();
            if !shared {
                std::fs::copy(&from, &to)?;
            }
        }
    }
    Ok(())
}

/// For a system that only lets the app at the files a person chose, and only
/// until it closes (the Mac App Store's sandbox).
pub struct Access {
    /// Asks to reach a file again after the app was closed. Called for every
    /// file of a project that is saved, so it must be quick the second time.
    pub keep: fn(&Path),
    /// Opens the way to a file kept before, and says where it is now.
    pub reach: fn(&Path) -> Option<PathBuf>,
    /// A folder on the same disk as a file, to write it in until it is whole.
    pub workshop: fn(&Path) -> Option<PathBuf>,
    /// The home folder of the person, not the one the app is given.
    pub home: fn() -> Option<PathBuf>,
}

static ACCESS: OnceLock<Access> = OnceLock::new();

/// Call once, before anything else. Without it every file is simply there.
pub fn set_access(access: Access) {
    let _ = ACCESS.set(access);
}

pub(crate) fn keep(path: &Path) {
    if let Some(access) = ACCESS.get() {
        (access.keep)(path);
    }
}

/// Where a file is that some earlier run of the app used.
pub(crate) fn reach(path: &Path) -> PathBuf {
    ACCESS.get().and_then(|access| (access.reach)(path)).unwrap_or_else(|| path.to_path_buf())
}

/// Where to write what becomes `path` once it is whole: beside it, as moving
/// it from another disk would copy it.
pub(crate) fn unfinished(path: &Path, name: &str) -> PathBuf {
    match ACCESS.get().and_then(|access| (access.workshop)(path)) {
        Some(folder) => folder.join(name),
        None => path.with_file_name(name),
    }
}

/// Puts what was written at `unfinished` in its place.
pub(crate) fn finish(unfinished: &Path, path: &Path) -> std::io::Result<()> {
    let placed = std::fs::rename(unfinished, path);
    if ACCESS.get().is_none() {
        return placed;
    }
    // The way in may be to this one file and not to its folder.
    let placed = placed.or_else(|_| std::fs::copy(unfinished, path).map(|_| ()));
    discard(unfinished);
    placed
}

/// Deletes what was not finished, and the folder made for it.
pub(crate) fn discard(unfinished: &Path) {
    let _ = std::fs::remove_file(unfinished);
    if let (Some(_), Some(folder)) = (ACCESS.get(), unfinished.parent()) {
        // Only if it is empty.
        let _ = std::fs::remove_dir(folder);
    }
}

fn home_dir() -> Option<PathBuf> {
    match ACCESS.get() {
        Some(access) => (access.home)(),
        None => std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from),
    }
}

/// The user's videos folder, whatever it is called ("Vídeos"), or their
/// home folder.
pub fn videos_dir() -> PathBuf {
    let home = home_dir().unwrap_or_else(|| PathBuf::from("."));
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    std::fs::read_to_string(config.join("user-dirs.dirs"))
        .ok()
        .and_then(|dirs| xdg_videos(&dirs, &home))
        .into_iter()
        .chain(["Movies", "Videos"].map(|name| home.join(name)))
        .find(|dir| dir.is_dir())
        .unwrap_or(home)
}

/// `path`, or "name 2.mp4", "name 3.mp4"… if that is taken.
pub fn unused(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let extension = path.extension().map(|ext| format!(".{}", ext.to_string_lossy())).unwrap_or_default();
    (2..)
        .map(|number| path.with_file_name(format!("{stem} {number}{extension}")))
        .find(|path| !path.exists())
        .expect("some number is free")
}

/// Reads `XDG_VIDEOS_DIR="$HOME/Vídeos"` out of user-dirs.dirs.
fn xdg_videos(dirs: &str, home: &std::path::Path) -> Option<PathBuf> {
    let value = dirs
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_VIDEOS_DIR="))?
        .trim_matches('"');
    Some(match value.strip_prefix("$HOME/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(value),
    })
}

/// Unsaved work, written every little while; offered back after a crash
/// or a close without saving.
pub fn autosave_file() -> PathBuf {
    app_data_dir().join("autosave.gume")
}

fn recent_file() -> PathBuf {
    app_data_dir().join("recent.json")
}

const MAX_RECENT: usize = 10;

/// Recently opened or saved projects that still exist, newest first.
pub fn recent_projects() -> Vec<PathBuf> {
    std::fs::read_to_string(recent_file())
        .ok()
        .and_then(|json| serde_json::from_str::<Vec<PathBuf>>(&json).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|path| reach(&path))
        .filter(|path| path.exists())
        .collect()
}

pub fn remember_project(path: &std::path::Path) {
    keep(path);
    let mut recent = recent_projects();
    recent.retain(|existing| existing != path);
    recent.insert(0, path.to_path_buf());
    recent.truncate(MAX_RECENT);
    let _ = std::fs::create_dir_all(app_data_dir());
    if let Ok(json) = serde_json::to_string_pretty(&recent) {
        let _ = std::fs::write(recent_file(), json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brings_what_the_old_name_kept() {
        let folder = std::env::temp_dir().join(format!("gume-old-data-{}", std::process::id()));
        let (old, new) = (folder.join("old"), folder.join("new"));
        std::fs::create_dir_all(old.join("models")).unwrap();
        std::fs::write(old.join("models/big.bin"), vec![7; 2 << 20]).unwrap();
        std::fs::write(old.join("recent.json"), "[]").unwrap();
        bring(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("models/big.bin")).unwrap().len(), 2 << 20);
        // Written to in one, small files don't change in the other.
        std::fs::write(new.join("recent.json"), "[1]").unwrap();
        assert_eq!(std::fs::read_to_string(old.join("recent.json")).unwrap(), "[]");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_the_videos_folder_in_any_language() {
        let dirs = "# comment\nXDG_MUSIC_DIR=\"$HOME/Músicas\"\nXDG_VIDEOS_DIR=\"$HOME/Vídeos\"\n";
        let home = std::path::Path::new("/home/ana");
        assert_eq!(xdg_videos(dirs, home), Some("/home/ana/Vídeos".into()));
        assert_eq!(xdg_videos("XDG_VIDEOS_DIR=\"/data/v\"", home), Some("/data/v".into()));
        assert_eq!(xdg_videos("", home), None);
    }
}
