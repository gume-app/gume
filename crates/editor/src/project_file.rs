//! `.gume` project files (`.opencut` before the app changed its name): the edit as readable JSON. Media are stored by
//! absolute path and by path relative to the project, so a project folder
//! moved together with its media still opens; files that can't be found
//! are reported so they can be pointed at again (Kdenlive's "relink").

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::captions::CaptionTrack;
use crate::history::EditState;
use crate::video_track::{MediaId, VideoTrack};

pub const EXTENSION: &str = "gume";
/// Gume was called OpenCut, and its projects still say so inside.
const FORMAT: &str = "opencut-project";
const OLD_EXTENSION: &str = "opencut";
/// 2: looks, freeze frames, photos and more transitions.
/// 3: effects, animations, keyframes, masks, crops, blending, filters,
/// backgrounds, reversed clips, and hidden, locked and named tracks.
const VERSION: u32 = 3;

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    format: String,
    version: u32,
    app_version: String,
    /// For an autosave: the project it was the unsaved state of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original: Option<PathBuf>,
    #[serde(default)]
    relative_paths: HashMap<MediaId, PathBuf>,
    video: VideoTrack,
    captions: CaptionTrack,
    texts: CaptionTrack,
}

/// Whether a file is a project, going by its name.
pub fn is_project(path: &Path) -> bool {
    path.extension().is_some_and(|ext| [EXTENSION, OLD_EXTENSION].iter().any(|own| ext.eq_ignore_ascii_case(own)))
}

/// What says whether this build can read the rest.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Header {
    format: String,
    version: u32,
    app_version: String,
}

/// A project read from disk.
pub struct Loaded {
    pub state: EditState,
    /// Media whose files weren't found.
    pub missing: Vec<MediaId>,
    /// For an autosave, the project file it belongs to.
    pub original: Option<PathBuf>,
}

/// `target` relative to the folder `base`, with `..` where needed; `None`
/// across drives.
fn relative_to(target: &Path, base: &Path) -> Option<PathBuf> {
    let target: Vec<Component> = target.components().collect();
    let base: Vec<Component> = base.components().collect();
    let common = target.iter().zip(&base).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return None;
    }
    let mut relative = PathBuf::new();
    for _ in common..base.len() {
        relative.push("..");
    }
    for part in &target[common..] {
        relative.push(part.as_os_str());
    }
    Some(relative)
}

pub fn save(path: &Path, state: &EditState, original: Option<&Path>) -> Result<(), String> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let relative_paths = state
        .video
        .media()
        .iter()
        .filter_map(|asset| Some((asset.id, relative_to(&asset.path, folder)?)))
        .collect();
    let file = ProjectFile {
        format: FORMAT.into(),
        version: VERSION,
        app_version: crate::app_version().into(),
        original: original.map(Path::to_path_buf),
        relative_paths,
        video: state.video.clone(),
        captions: state.captions.clone(),
        texts: state.texts.clone(),
    };
    let json = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("Could not save: {error}"))?;
    }
    // Write beside, then swap in, so a crash never leaves half a project.
    let name = path.with_extension("gume-partial");
    let partial = crate::paths::unfinished(path, &name.file_name().unwrap_or_default().to_string_lossy());
    std::fs::write(&partial, json).map_err(|error| format!("Could not save: {error}"))?;
    crate::paths::finish(&partial, path).map_err(|error| format!("Could not save: {error}"))?;
    state.video.media().iter().for_each(|asset| crate::paths::keep(&asset.path));
    if let Some(original) = original {
        crate::paths::keep(original);
    }
    Ok(())
}

pub fn load(path: &Path) -> Result<Loaded, String> {
    let json = std::fs::read_to_string(path).map_err(|error| format!("Could not open: {error}"))?;
    let unreadable = |error| format!("Not a Gume project: {error}");
    let header: Header = serde_json::from_str(&json).map_err(unreadable)?;
    if header.format != FORMAT {
        return Err("Not a Gume project".into());
    }
    if header.version > VERSION {
        return Err(format!(
            "This project was made by a newer Gume ({}); update to open it",
            header.app_version
        ));
    }
    let file: ProjectFile = serde_json::from_str(&json).map_err(unreadable)?;
    let mut video = file.video;
    let folder = path.parent().unwrap_or(Path::new("."));
    let reached: Vec<(MediaId, PathBuf)> = video
        .media()
        .iter()
        .map(|asset| (asset.id, crate::paths::reach(&asset.path), &asset.path))
        .filter(|(_, now, before)| now != *before)
        .map(|(id, now, _)| (id, now))
        .collect();
    for (id, path) in reached {
        video.set_media_path(id, path);
    }
    // A file not at its old place may have moved along with the project.
    let mut missing = Vec::new();
    let moved: Vec<(MediaId, PathBuf)> = video
        .media()
        .iter()
        .filter(|asset| !asset.path.exists())
        .filter_map(|asset| {
            let found = file
                .relative_paths
                .get(&asset.id)
                .map(|relative| folder.join(relative))
                .filter(|candidate| candidate.exists());
            if found.is_none() {
                missing.push(asset.id);
            }
            found.map(|path| (asset.id, path))
        })
        .collect();
    for (id, path) in moved {
        video.set_media_path(id, path);
    }
    Ok(Loaded {
        state: EditState {
            captions: file.captions,
            texts: file.texts,
            video,
        },
        missing,
        original: file.original.map(|original| crate::paths::reach(&original)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::SelectMode;
    use crate::video_track::{LaneKind, Transition, TransitionKind};

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../media/tests/fixtures/rgb-3s.mp4")
            .canonicalize()
            .unwrap()
    }

    fn sample(media: &Path) -> EditState {
        let info = media::MediaInfo {
            duration: 3.0,
            video: Some(media::VideoInfo { width: 160, height: 90, frame_rate: 30.0 }),
            has_audio: true,
            still: false,
        };
        let mut video = VideoTrack::default();
        let id = video.add_media(media.to_path_buf(), info);
        let first = video.append(id).unwrap();
        video.append(id);
        video.set_transition(first, Some(Transition { kind: TransitionKind::WipeLeft, duration: 0.8 }));
        let music = video.add_to_lane(LaneKind::Audio, id, 1.0).unwrap();
        video.set_volume(music, 0.4);
        let mut captions = CaptionTrack::demo();
        captions.select(1, SelectMode::Replace);
        captions.apply_style(crate::captions::StyleChange::Bold(true));
        let mut texts = CaptionTrack::default();
        texts.add_text(0.5, 2.0, "Título".into(), Default::default(), (0.3, 0.7));
        EditState { captions, texts, video }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gume-project-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_project_round_trips() {
        let dir = temp("roundtrip");
        let state = sample(&fixture());
        let path = dir.join("edit.gume");
        save(&path, &state, None).unwrap();
        let loaded = load(&path).unwrap();
        assert!(loaded.missing.is_empty());
        assert!(loaded.state.video.content_eq(&state.video));
        assert!(loaded.state.captions.content_eq(&state.captions));
        assert!(loaded.state.texts.content_eq(&state.texts));
        // New items after loading don't reuse saved ids.
        let mut captions = loaded.state.captions;
        let id = captions.add_caption(30.0);
        assert!(state.captions.get(id).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A project as version 2 wrote it opens looking and sounding the same.
    #[test]
    fn version_2_projects_open_unchanged() {
        let dir = temp("version-2");
        let path = dir.join("old.gume");
        let state = sample(&fixture());
        save(&path, &state, None).unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        json["version"] = 2.into();
        json["video"].as_object_mut().unwrap().remove("main");
        assert!(json["video"].as_object_mut().unwrap().remove("master_volume").is_some());
        let forget = |value: &mut serde_json::Value, names: &[&str]| {
            for name in names {
                assert!(value.as_object_mut().unwrap().remove(*name).is_some(), "{name}");
            }
        };
        let clip = |value: &mut serde_json::Value| {
            forget(value, &["reversed", "effects", "animations", "keyframes", "sound", "phase"]);
            forget(&mut value["look"], &["filter", "crop", "mask", "blend"]);
            forget(&mut value["look"]["color"], &["hue", "highlights", "shadows", "tint"]);
        };
        for value in json["video"]["clips"].as_array_mut().unwrap() {
            forget(value, &["background"]);
            clip(value);
        }
        for lane in json["video"]["lanes"].as_array_mut().unwrap() {
            forget(lane, &["hidden", "locked", "name", "volume"]);
            for value in lane["clips"].as_array_mut().unwrap() {
                forget(value, &["frozen"]);
                clip(value);
            }
        }
        for track in ["captions", "texts"] {
            for item in json[track]["captions"].as_array_mut().unwrap() {
                forget(item, &["phase"]);
            }
        }
        std::fs::write(&path, json.to_string()).unwrap();
        let loaded = load(&path).unwrap();
        assert!(loaded.state.same_content(&state));
        // A version 3 file from before tracks had a volume.
        json["version"] = 3.into();
        json["video"]["main"] = serde_json::json!({"hidden": false, "muted": false, "locked": false, "name": ""});
        std::fs::write(&path, json.to_string()).unwrap();
        assert!(load(&path).unwrap().state.same_content(&state));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn media_moved_with_the_project_are_found() {
        let dir = temp("moved");
        let original = dir.join("before");
        std::fs::create_dir_all(original.join("media")).unwrap();
        let clip = original.join("media/clip.mp4");
        std::fs::copy(fixture(), &clip).unwrap();
        save(&original.join("edit.gume"), &sample(&clip), None).unwrap();

        // Move the whole folder.
        let moved = dir.join("after");
        std::fs::rename(&original, &moved).unwrap();
        let loaded = load(&moved.join("edit.gume")).unwrap();
        assert!(loaded.missing.is_empty());
        assert_eq!(loaded.state.video.media()[0].path, moved.join("media/clip.mp4"));

        // Delete the media: it is reported missing.
        std::fs::remove_file(moved.join("media/clip.mp4")).unwrap();
        let loaded = load(&moved.join("edit.gume")).unwrap();
        assert_eq!(loaded.missing.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_other_files() {
        let dir = temp("reject");
        let path = dir.join("other.gume");
        std::fs::write(&path, "{\"hello\": 1}").unwrap();
        assert!(load(&path).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_newer_project_asks_for_an_update() {
        let dir = temp("newer");
        let path = dir.join("newer.gume");
        let json = r#"{"format": "opencut-project", "version": 99, "app_version": "9.0", "video": "changed"}"#;
        std::fs::write(&path, json).unwrap();
        assert!(load(&path).err().unwrap().contains("newer Gume (9.0)"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative_to(Path::new("/a/b/media/x.mp4"), Path::new("/a/b")),
            Some(PathBuf::from("media/x.mp4"))
        );
        assert_eq!(
            relative_to(Path::new("/a/media/x.mp4"), Path::new("/a/b")),
            Some(PathBuf::from("../media/x.mp4"))
        );
    }
}
