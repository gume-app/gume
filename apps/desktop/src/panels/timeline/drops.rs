//! Dropping things from the browser, or files from elsewhere, on the
//! timeline.

use std::path::{Path, PathBuf};

use gpui::{Context, DragMoveEvent, ExternalPaths, Pixels, Point, Window};

use super::Timeline;
use super::drags::insert_x;
use super::paint::Scene;
use super::scene::{Block, Rect};
use super::view::{self, RowKind, TEXT_LINE, Target, clips_on, is_free, snap};
use crate::drag::{DragItem, Dragged, Landing};
use crate::project::{DropPlace, ImportTarget, Project, TextTrack};
use crate::video_track::{ClipId, LaneKind, TrackId};

/// How the landing place is shown.
#[derive(Clone, Debug, PartialEq)]
enum Shows {
    /// Between main clips, at this index.
    Insert(usize),
    /// On a track: when, for how long, and whether it is only sound.
    Clip {
        target: Target,
        start: f64,
        duration: f64,
        sound: bool,
    },
    /// A text or shape.
    Text {
        start: f64,
        duration: f64,
    },
    /// On a clip.
    On(ClipId),
    /// On the cut at this time.
    Cut(f64),
    /// On every caption.
    Captions,
    Nowhere,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Preview {
    landing: Landing,
    shows: Shows,
    snapped: Option<f64>,
}

/// How long files last isn't known before they are read.
const UNKNOWN: f64 = 5.0;
const TEXT_DURATION: f64 = 3.0;

fn is_sound(path: &Path) -> bool {
    let known = ["mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "aif", "aiff", "wma"];
    path.extension()
        .is_some_and(|ext| known.iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

fn is_project(path: &Path) -> bool {
    crate::project_file::is_project(path)
}

impl Timeline {
    pub(super) fn item_over(&mut self, event: &DragMoveEvent<DragItem>, _: &mut Window, cx: &mut Context<Self>) {
        let inside = event.bounds.contains(&event.event.position);
        let what = event.drag(cx).what;
        self.show(
            inside.then(|| self.landing_for(Some(what), false, event.event.position, cx)),
            cx,
        );
    }

    pub(super) fn files_over(&mut self, event: &DragMoveEvent<ExternalPaths>, _: &mut Window, cx: &mut Context<Self>) {
        let paths = event.drag(cx).paths();
        self.not_ours = paths.iter().any(|path| is_project(path));
        let sound = paths.iter().all(|path| is_sound(path));
        let inside = event.bounds.contains(&event.event.position) && !self.not_ours;
        self.show(
            inside.then(|| self.landing_for(None, sound, event.event.position, cx)),
            cx,
        );
    }

    fn show(&mut self, landing: Option<Preview>, cx: &mut Context<Self>) {
        if self.landing != landing {
            self.landing = landing;
            cx.notify();
        }
    }

    pub(super) fn drop_item(&mut self, item: &DragItem, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        self.landing = None;
        let landing = self
            .landing_for(Some(item.what), false, window.mouse_position(), cx)
            .landing;
        let what = item.what;
        self.project
            .update(cx, |project, cx| project.drop_on_timeline(what, landing, cx));
    }

    pub(super) fn drop_files(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.landing = None;
        let paths: Vec<PathBuf> = files.paths().to_vec();
        if paths.is_empty() {
            return;
        }
        let sound = paths.iter().all(|path| is_sound(path));
        let landing = self.landing_for(None, sound, window.mouse_position(), cx).landing;
        self.project.update(cx, |project, cx| {
            project.import_to(paths, ImportTarget::At(landing.place, landing.time), cx)
        });
    }

    /// Where `what` (`None`: files) would land under the mouse.
    fn landing_for(&self, what: Option<Dragged>, sound_files: bool, at: Point<Pixels>, cx: &gpui::App) -> Preview {
        let project = self.project.read(cx);
        let view = self.view();
        let (x, y) = self.local(at);
        let time = view.time(x);
        let hit = view::hit(project, &view, &self.rows, x, y.max(0.0));
        let with_picture = |id: &ClipId| {
            project
                .video
                .lane_clip(*id)
                .is_none_or(|(lane, _)| lane.kind == LaneKind::Video)
                && !project.video.is_locked(*id)
        };
        let clip = hit.clip().filter(with_picture);
        let main = |shows| Preview {
            landing: Landing {
                place: DropPlace::Main,
                clip,
                time,
            },
            shows,
            snapped: None,
        };
        let snapped = |duration: f64| {
            if !project.ui.snapping {
                return (time, None);
            }
            let points = still_points(project);
            match snap(&points, &[time, time + duration], view.seconds(8.0)) {
                Some((point, shift)) if time + shift >= -1e-9 => (time + shift, Some(point)),
                _ => (time, None),
            }
        };
        match what {
            Some(Dragged::Effect(_) | Dragged::Filter(_)) => main(clip.map_or(Shows::Nowhere, Shows::On)),
            Some(Dragged::Transition(_)) => {
                let cut = project.nearest_cut(time).filter(|_| !project.video.main_track().locked);
                main(cut.map_or(Shows::Nowhere, |(_, time)| Shows::Cut(time)))
            }
            Some(Dragged::Template(_)) if project.captions.captions().is_empty() => main(Shows::Nowhere),
            Some(Dragged::Template(_)) => main(Shows::Captions),
            Some(Dragged::Text(_) | Dragged::Shape(_)) => {
                let (time, point) = snapped(TEXT_DURATION);
                Preview {
                    landing: Landing {
                        place: DropPlace::Main,
                        clip,
                        time,
                    },
                    shows: Shows::Text {
                        start: time,
                        duration: TEXT_DURATION,
                    },
                    snapped: point,
                }
            }
            Some(Dragged::Media(media)) => {
                let info = project.video.asset(media).map(|asset| &asset.info);
                let duration = info.map_or(UNKNOWN, |info| info.duration);
                let picture = info.is_some_and(|info| info.video.is_some());
                let heard = info.is_some_and(|info| info.has_audio);
                self.media_landing(
                    project,
                    clip,
                    y - view.top,
                    time,
                    duration,
                    (picture, heard),
                    snapped(duration),
                )
            }
            None => {
                let start = snapped(0.0);
                self.media_landing(
                    project,
                    clip,
                    y - view.top,
                    time,
                    UNKNOWN,
                    (!sound_files, sound_files),
                    start,
                )
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn media_landing(
        &self,
        project: &Project,
        clip: Option<ClipId>,
        y: f32,
        time: f64,
        duration: f64,
        (picture, heard): (bool, bool),
        (start, snapped): (f64, Option<f64>),
    ) -> Preview {
        let track = self.rows.at(y).map(|row| row.kind);
        // A video dropped among the sounds gives its sound.
        let among_sounds = matches!(track, Some(RowKind::Track(TrackId::Lane(id)))
            if project.video.lanes().iter().any(|lane| lane.id == id && lane.kind == LaneKind::Audio));
        let sound = !picture || (heard && among_sounds);
        let mut target = view::target_at(project, &self.rows, y, sound);
        if target.place == DropPlace::Main {
            if project.video.main_track().locked {
                return Preview {
                    landing: Landing {
                        place: DropPlace::Main,
                        clip,
                        time,
                    },
                    shows: Shows::Nowhere,
                    snapped: None,
                };
            }
            // Insertion goes by the middle of the clips there.
            let index = project.video.drop_index(0, time);
            return Preview {
                landing: Landing {
                    place: DropPlace::Main,
                    clip,
                    time,
                },
                shows: Shows::Insert(index),
                snapped: None,
            };
        }
        let mut shows_nowhere = false;
        if let (DropPlace::Lane(lane), Some(row)) = (target.place, target.row) {
            shows_nowhere = project
                .video
                .lanes()
                .iter()
                .any(|other| other.id == lane && other.locked);
            if !is_free(project, lane, start, start + duration, &[]) {
                target = view::beside_lane(project, row, lane);
            }
        }
        let shows = if shows_nowhere {
            Shows::Nowhere
        } else {
            Shows::Clip {
                target,
                start,
                duration,
                sound,
            }
        };
        Preview {
            landing: Landing {
                place: target.place,
                clip,
                time: start,
            },
            shows,
            snapped,
        }
    }

    pub(super) fn show_landing(&self, scene: &mut Scene, project: &Project) {
        let Some(preview) = &self.landing else {
            return;
        };
        let (view, colors) = (scene.view, scene.colors);
        scene.snap = preview.snapped.map(|time| view.x(time));
        let main = self.rows.find(RowKind::Track(TrackId::Main));
        let wide = |duration: f64| ((duration * view.scale) as f32).max(4.0);
        match &preview.shows {
            Shows::Insert(index) => {
                if let Some(row) = main {
                    scene.insert = Some((insert_x(project, &view, *index, &[]), view.top + row.y, row.height));
                }
            }
            Shows::Clip {
                target,
                start,
                duration,
                sound,
            } => {
                let color = if *sound {
                    colors.track_audio
                } else {
                    colors.track_overlay
                };
                let (y, height) = match target.row {
                    Some(row) => (row.y, row.height),
                    None => (target.line - 13.0, 26.0),
                };
                if target.row.is_none() {
                    scene.new_track = Some(view.top + target.line);
                }
                let rect = Rect::new(view.x(*start), view.top + y, wide(*duration), height);
                scene.ghosts.push(Block::plain(rect, color.opacity(0.8), ""));
            }
            Shows::Text { start, duration } => {
                let row = self.rows.find(RowKind::Texts);
                let y = row.map_or(view.top - TEXT_LINE + 6.0, |row| view.top + row.y).max(2.0);
                let rect = Rect::new(view.x(*start), y, wide(*duration), TEXT_LINE);
                scene.ghosts.push(Block::plain(rect, colors.track_text, ""));
            }
            Shows::On(id) => {
                scene.highlight = project.video.track_of(*id).and_then(|track| {
                    let row = self.rows.find(RowKind::Track(track))?;
                    let clip = clips_on(project, track).into_iter().find(|clip| clip.id == *id)?;
                    Some(Rect::new(
                        view.x(clip.start),
                        view.top + row.y,
                        wide(clip.duration),
                        row.height,
                    ))
                });
            }
            Shows::Cut(time) => {
                if let Some(row) = main {
                    scene.highlight = Some(Rect::new(view.x(*time) - 14.0, view.top + row.y, 28.0, row.height));
                }
            }
            Shows::Captions => {
                scene.highlight = self
                    .rows
                    .find(RowKind::Captions)
                    .map(|row| Rect::new(0.0, view.top + row.y, view.width, row.height));
            }
            Shows::Nowhere => {}
        }
    }

    /// Asks for files to put on the timeline, as if imported.
    pub(super) fn pick_files(&mut self, cx: &mut Context<Self>) {
        self.ask_for_files("Import", true, cx, |project, paths, cx| project.import(paths, cx));
    }

    pub(super) fn pick_replacement(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        self.ask_for_files("Replace", false, cx, move |project, paths, cx| {
            if let Some(path) = paths.into_iter().next() {
                project.replace_with_file(clip, path, cx);
            }
        });
    }

    fn ask_for_files(
        &mut self,
        prompt: &'static str,
        multiple: bool,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Project, Vec<PathBuf>, &mut Context<Project>) + 'static,
    ) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple,
            prompt: Some(prompt.into()),
        });
        let project = self.project.clone();
        cx.spawn(async move |_, cx| {
            let paths = paths.await;
            let _ = project.update(cx, |project, cx| match paths {
                Ok(Ok(Some(paths))) => then(project, paths, cx),
                Ok(Err(error)) => {
                    let text = format!("No file dialog here ({error}): drop the files on the window instead");
                    project.status = Some(text.into());
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }
}

/// Where something from outside may snap: every edge, and the playhead.
fn still_points(project: &Project) -> Vec<f64> {
    let mut points = vec![0.0, project.playhead];
    points.extend(project.beat_times());
    for track in project.video.tracks() {
        points.extend(
            clips_on(project, track)
                .iter()
                .flat_map(|clip| [clip.start, clip.end()]),
        );
    }
    for track in [TextTrack::Captions, TextTrack::Texts] {
        points.extend(
            project
                .track(track)
                .captions()
                .iter()
                .flat_map(|item| [item.start, item.end]),
        );
    }
    points.sort_by(f64::total_cmp);
    points
}
