//! The media library: adding, naming and clearing out.

use super::*;

/// Pictures along each video, for its clips on the timeline.
#[derive(Default)]
pub(super) struct Filmstrips {
    strips: HashMap<MediaId, Filmstrip>,
    /// Read one file at a time: scrubbing needs the processor too.
    waiting: Vec<(MediaId, PathBuf, f64)>,
    reading: Option<Arc<AtomicBool>>,
}

struct Filmstrip {
    /// Seconds between pictures.
    step: f64,
    pictures: Vec<Option<Arc<RenderImage>>>,
}

/// Most pictures kept of one video, and how high they are.
const MAX_PICTURES: f64 = 160.0;
const PICTURE_HEIGHT: u32 = 80;

impl Filmstrips {
    /// Gives the pictures there were back, to be released.
    pub(super) fn clear(&mut self) -> Vec<Arc<RenderImage>> {
        if let Some(cancel) = self.reading.take() {
            cancel.store(true, Ordering::SeqCst);
        }
        self.waiting.clear();
        self.strips.drain().flat_map(|(_, strip)| strip.pictures).flatten().collect()
    }

    pub(super) fn forget(&mut self, id: MediaId) -> Vec<Arc<RenderImage>> {
        self.waiting.retain(|(waiting, ..)| *waiting != id);
        self.strips.remove(&id).into_iter().flat_map(|strip| strip.pictures).flatten().collect()
    }
}

impl Filmstrip {
    fn new(duration: f64) -> Self {
        let step = (duration / MAX_PICTURES).max(1.0);
        Self { step, pictures: vec![None; (duration / step).ceil().max(1.0) as usize] }
    }

    /// The picture nearest to `time` of those read so far.
    fn at(&self, time: f64) -> Option<&Arc<RenderImage>> {
        let wanted = ((time / self.step).max(0.0) as usize).min(self.pictures.len() - 1);
        let before = self.pictures[..=wanted].iter().rev();
        before.chain(&self.pictures[wanted..]).flatten().next()
    }
}

impl Project {
    pub(super) fn queue_filmstrip(&mut self, id: MediaId, path: PathBuf, duration: f64, cx: &mut Context<Self>) {
        self.filmstrips.waiting.push((id, path, duration));
        if self.filmstrips.reading.is_none() {
            self.read_filmstrips(cx);
        }
    }

    fn read_filmstrips(&mut self, cx: &mut Context<Self>) {
        self.filmstrips.reading = None;
        if self.filmstrips.waiting.is_empty() {
            return;
        }
        let (id, path, duration) = self.filmstrips.waiting.remove(0);
        let strip = Filmstrip::new(duration);
        let times: Vec<f64> = (0..strip.pictures.len()).map(|index| index as f64 * strip.step).collect();
        self.filmstrips.strips.insert(id, strip);
        let cancel = Arc::new(AtomicBool::new(false));
        self.filmstrips.reading = Some(cancel.clone());
        let (pictures, ready) = flume::unbounded();
        let reading = std::thread::Builder::new().name("filmstrip".into()).spawn({
            let (path, cancel) = (path.clone(), cancel.clone());
            move || {
                let _ = editor::filmstrip::filmstrip(&path, &times, PICTURE_HEIGHT, &cancel, |index, frame| {
                    let _ = pictures.send((index, to_render_image(frame)));
                });
            }
        });
        if reading.is_err() {
            self.filmstrips.reading = None;
            return;
        }
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            while let Ok(first) = ready.recv_async().await {
                let batch: Vec<_> = std::iter::once(first).chain(ready.drain()).collect();
                let wanted = this.update(cx, |project, cx| {
                    if !project.is_current(generation, id, &path) {
                        return false;
                    }
                    if let Some(strip) = project.filmstrips.strips.get_mut(&id) {
                        for (index, picture) in batch {
                            strip.pictures[index] = Some(picture);
                        }
                    }
                    cx.notify();
                    true
                });
                if !matches!(wanted, Ok(true)) {
                    cancel.store(true, Ordering::SeqCst);
                    break;
                }
            }
            let _ = this.update(cx, |project, cx| {
                if project.generation == generation {
                    project.read_filmstrips(cx);
                }
            });
        })
        .detach();
    }

    /// The picture of a media item near `time`, in seconds into its file:
    /// from its filmstrip, or its thumbnail until that is read.
    pub(crate) fn picture_at(&self, media: MediaId, time: f64) -> Option<&Arc<RenderImage>> {
        let strip = self.filmstrips.strips.get(&media).and_then(|strip| strip.at(time));
        strip.or_else(|| self.thumbnails.get(&media))
    }

    /// The library's item for a file, adding it unless it is there already.
    /// Whether it is new comes second.
    pub(super) fn library_item(&mut self, path: PathBuf, info: media::MediaInfo) -> (MediaId, bool) {
        let known = self.video.media().iter().find(|asset| asset.path == path && asset.info == info);
        match known.map(|asset| asset.id).filter(|id| !self.missing.contains(id)) {
            Some(id) => (id, false),
            None => (self.video.add_media(path, info), true),
        }
    }

    /// Whether any clip shows or plays it.
    pub(crate) fn is_media_used(&self, media: MediaId) -> bool {
        let lanes = self.video.lanes().iter().flat_map(|lane| &lane.clips);
        self.video.placed().any(|placed| placed.clip.media == media) || lanes.into_iter().any(|clip| clip.media == media)
    }

    /// Names a media item in the library; its file keeps its own name.
    pub(crate) fn rename_media(&mut self, media: MediaId, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        if name.is_empty() || self.video.asset(media).is_none_or(|asset| asset.name == name) {
            return;
        }
        self.edit(cx, |project| {
            project.change_library(|item| {
                if item["id"] == media {
                    item["name"] = name.into();
                }
                true
            })
        });
    }

    /// Takes media out of the library along with their clips. The files stay
    /// where they are.
    pub(crate) fn remove_media(&mut self, media: &[MediaId], cx: &mut Context<Self>) {
        if media.is_empty() {
            return;
        }
        let clips = self.clips_of(media).len();
        self.edit(cx, |project| project.drop_media_items(media));
        let kept = media.iter().filter(|id| self.video.asset(**id).is_some()).count();
        let (gone, clips) = (counted(media.len() - kept, "file"), clips - self.clips_of(media).len());
        let undo = crate::shell::with_command("Z");
        self.say(
            match (kept, clips) {
                (0, 0) => format!("Removed {gone} from the library"),
                (0, _) => format!("Removed {gone} and {} from the timeline. {undo} brings them back", counted(clips, "clip")),
                _ => format!("Removed {gone}. {} still in use on a locked track", counted(kept, "file")),
            },
            cx,
        );
    }

    /// The clips that show or play any of `media`.
    fn clips_of(&self, media: &[MediaId]) -> Vec<ClipId> {
        let lanes = self.video.lanes().iter().flat_map(|lane| lane.clips.iter().map(|clip| (clip.id, clip.media)));
        let clips = self.video.placed().map(|placed| (placed.clip.id, placed.clip.media)).chain(lanes);
        clips.filter(|(_, used)| media.contains(used)).map(|(id, _)| id).collect()
    }

    /// Takes what no clip uses out of the library.
    pub(crate) fn remove_unused_media(&mut self, cx: &mut Context<Self>) {
        let unused = self.unused_media();
        if unused.is_empty() {
            return self.say("Everything in the library is used", cx);
        }
        self.edit(cx, |project| project.drop_media_items(&unused));
        self.say(format!("Removed {} from the library", counted(unused.len(), "unused item")), cx);
    }

    pub(crate) fn unused_media(&self) -> Vec<MediaId> {
        let ids = self.video.media().iter().map(|asset| asset.id);
        ids.filter(|id| !self.is_media_used(*id)).collect()
    }

    fn drop_media_items(&mut self, media: &[MediaId]) {
        let selected = self.video.selection().to_vec();
        let gone = self.clips_of(media);
        self.video.select(None);
        for clip in &gone {
            self.video.toggle_selected(*clip);
        }
        self.video.delete_selected();
        // Those left are on locked tracks, and still need their media.
        let kept: Vec<MediaId> = media.iter().copied().filter(|id| self.is_media_used(*id)).collect();
        self.change_library(|item| !media.iter().any(|id| item["id"] == *id && !kept.contains(id)));
        self.video.select(None);
        for clip in selected.iter().filter(|clip| !gone.contains(clip)) {
            self.video.toggle_selected(*clip);
        }
        let video = &self.video;
        self.ui.selected_media.retain(|id| video.asset(*id).is_some());
    }

    /// Edits the media list the way the project file holds it: the engine
    /// only adds to it. `keep` may change an item, and says whether it stays.
    fn change_library(&mut self, mut keep: impl FnMut(&mut serde_json::Value) -> bool) {
        let selected = self.video.selection().to_vec();
        let changed = serde_json::to_value(&self.video).ok().and_then(|mut video| {
            video["media"].as_array_mut()?.retain_mut(|item| keep(item));
            serde_json::from_value::<VideoTrack>(video).ok()
        });
        if let Some(video) = changed {
            self.video = video;
            for clip in selected {
                self.video.toggle_selected(clip);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{info, with_clip};

    #[test]
    fn the_library_keeps_what_is_used() {
        let mut project = with_clip("a.mp4");
        let clip = project.video.selected().unwrap();
        let used = project.video.media()[0].id;
        let unused = project.video.add_media("b.mp4".into(), info());
        assert_eq!(project.unused_media(), [unused]);
        let before = project.video.clone();
        project.drop_media_items(&[unused]);
        assert_eq!(project.video.media().len(), 1);
        assert_eq!(project.video.selected(), Some(clip));
        // Nothing else changed on the way.
        assert!(before.placed().eq(project.video.placed()));

        project.change_library(|item| {
            item["name"] = "Beach".into();
            true
        });
        assert_eq!((project.video.media()[0].id, project.video.media()[0].name.as_str()), (used, "Beach"));

        // With its clips, unless they are locked.
        project.video.set_locked(crate::video_track::TrackId::Main, true);
        project.drop_media_items(&[used]);
        assert_eq!((project.video.media().len(), project.video.placed().count()), (1, 1));
        project.video.set_locked(crate::video_track::TrackId::Main, false);
        project.drop_media_items(&[used]);
        assert_eq!((project.video.media().len(), project.video.placed().count()), (0, 0));
    }

    #[test]
    fn several_media_go_and_leave_the_selection() {
        let mut project = with_clip("a.mp4");
        let used = project.video.media()[0].id;
        let [b, c] = ["b.mp4", "c.mp4"].map(|path| project.video.add_media(path.into(), info()));
        project.ui.pick_media(vec![c, used, b]);
        assert_eq!(project.clips_of(&[used, b]).len(), 1);
        project.drop_media_items(&[used, b]);
        assert_eq!(project.video.media().iter().map(|asset| asset.id).collect::<Vec<_>>(), [c]);
        assert_eq!(project.ui.selected_media, [c]);
        assert_eq!(project.video.placed().count(), 0);
    }

    #[test]
    fn a_file_joins_the_library_once() {
        let mut project = with_clip("a.mp4");
        let known = project.video.media()[0].id;
        assert_eq!(project.library_item("a.mp4".into(), info()), (known, false));
        assert!(project.library_item("b.mp4".into(), info()).1);
        // One whose file was lost is not it.
        project.missing.push(known);
        assert!(project.library_item("a.mp4".into(), info()).1);
    }
}
