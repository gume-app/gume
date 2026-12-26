//! The library: what was imported, to look through and to use.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, ExternalPaths, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, Window, canvas, div, fill, img, point, prelude::*, px, size,
};

use super::cards::CORNER;
use super::{Browser, Edit, GAP, PADDING, Pick, field_box, hint, scrolling, short_time};
use crate::assets::Icon;
use crate::captions::SelectMode;
use crate::components::{
    Button, ButtonSize, ButtonVariant, ContextMenuItem, ContextMenuItemVariant, Tooltip, icon_view, leave_field, one_line, tile,
    tile_action, tile_badge, tile_grid,
};
use crate::drag::drag_preview;
use crate::project::{BrowserTab, DropPlace, ImportTarget, PEAKS_PER_SECOND, Project};
use crate::theme::ActiveTheme;
use crate::video_track::{LaneKind, MediaAsset, MediaId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Added,
    Name,
    Longest,
    Kind,
}

impl Sort {
    const ALL: [(Self, &str); 4] =
        [(Self::Added, "Newest first"), (Self::Name, "Name"), (Self::Longest, "Longest first"), (Self::Kind, "Kind")];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Show {
    #[default]
    All,
    Videos,
    Photos,
    Sounds,
    Unused,
}

impl Show {
    const ALL: [(Self, &str); 5] = [
        (Self::All, "Everything"),
        (Self::Videos, "Videos"),
        (Self::Photos, "Photos"),
        (Self::Sounds, "Sounds"),
        (Self::Unused, "Not on the timeline"),
    ];
}

#[derive(Default)]
pub(super) struct MediaView {
    /// Rows instead of cards.
    rows: bool,
    sort: Sort,
    show: Show,
    pub renaming: Option<Edit<MediaId>>,
    /// The video under the mouse, and how far along it the mouse is.
    scrub: Option<(MediaId, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Video,
    Photo,
    Sound,
}

fn kind(asset: &MediaAsset) -> Kind {
    match asset.info.video {
        None => Kind::Sound,
        Some(_) if asset.info.still => Kind::Photo,
        Some(_) => Kind::Video,
    }
}

/// The library as the tab shows it.
fn arranged<'a>(media: &'a [MediaAsset], query: &str, view: &MediaView, used: impl Fn(MediaId) -> bool) -> Vec<&'a MediaAsset> {
    let query = query.trim().to_lowercase();
    let shown = |asset: &&MediaAsset| {
        asset.name.to_lowercase().contains(&query)
            && match view.show {
                Show::All => true,
                Show::Videos => kind(asset) == Kind::Video,
                Show::Photos => kind(asset) == Kind::Photo,
                Show::Sounds => kind(asset) == Kind::Sound,
                Show::Unused => !used(asset.id),
            }
    };
    let mut found: Vec<&MediaAsset> = media.iter().rev().filter(shown).collect();
    match view.sort {
        Sort::Added => {}
        Sort::Name => found.sort_by_key(|asset| asset.name.to_lowercase()),
        Sort::Longest => found.sort_by(|a, b| b.info.duration.total_cmp(&a.info.duration)),
        Sort::Kind => found.sort_by_key(|asset| (kind(asset), asset.name.to_lowercase())),
    }
    found
}

fn details(asset: &MediaAsset) -> String {
    match asset.info.video {
        Some(video) if asset.info.still => format!("Photo · {}×{}", video.width, video.height),
        Some(video) => format!("{} · {}×{}", short_time(asset.info.duration), video.width, video.height),
        None => format!("{} · Sound", short_time(asset.info.duration)),
    }
}

fn is_project(path: &Path) -> bool {
    crate::project_file::is_project(path)
}

/// The files under `folder` with one of these names.
fn find_files(folder: PathBuf, mut wanted: Vec<(MediaId, std::ffi::OsString)>) -> Vec<(MediaId, PathBuf)> {
    let (mut found, mut folders, mut seen) = (Vec::new(), vec![(folder, 0)], 0);
    while let Some((folder, depth)) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            seen += 1;
            // Someone picked their whole disk.
            if wanted.is_empty() || seen > 200_000 {
                return found;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && depth < 8 => folders.push((entry.path(), depth + 1)),
                Ok(kind) if !kind.is_dir() => wanted.retain(|(id, name)| {
                    let same = *name == entry.file_name();
                    if same {
                        found.push((*id, entry.path()));
                    }
                    !same
                }),
                _ => {}
            }
        }
    }
    found
}

/// A sound's outline over all of its length, `played` of it in `color` and
/// the rest softer.
pub(super) fn outline(peaks: Arc<Vec<f32>>, duration: f64, played: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let bars = (width / 3.).floor().max(1.) as usize;
            let length = duration * f64::from(PEAKS_PER_SECOND);
            for bar in 0..bars {
                let at = |bar: usize| (length * bar as f64 / bars as f64) as usize;
                let (from, to) = (at(bar), at(bar + 1).max(at(bar) + 1).min(peaks.len()));
                let peak = peaks.get(from..to).into_iter().flatten().copied().fold(0.0f32, f32::max);
                let tall = (peak * height).clamp(2., height);
                let corner = bounds.origin + point(px(bar as f32 * 3.), px((height - tall) / 2.));
                let heard = (bar as f32) < played * bars as f32;
                let color = if heard { color } else { color.opacity(0.5) };
                window.paint_quad(fill(Bounds::new(corner, size(px(2.), px(tall))), color).corner_radii(px(1.)));
            }
        },
    )
    .size_full()
}

impl Browser {
    /// The media in the open tab, as arranged there; none in the tabs that
    /// show something else. In the Audio tab the videos come last, after as
    /// many sounds as the number says.
    fn shown_media(&self, cx: &App) -> (Vec<MediaId>, usize) {
        let project = self.project.read(cx);
        let query = self.search.read(cx).content().to_string();
        let ids = match project.ui.browser_tab {
            BrowserTab::Media => {
                let found = arranged(project.video.media(), &query, &self.media, |id| project.is_media_used(id));
                found.into_iter().map(|asset| asset.id).collect::<Vec<_>>()
            }
            BrowserTab::Audio => {
                let (videos, sounds) = super::sounds::heard(project.video.media(), &query);
                let first = sounds.len();
                return (sounds.iter().chain(&videos).map(|asset| asset.id).collect(), first);
            }
            _ => Vec::new(),
        };
        let all = ids.len();
        (ids, all)
    }

    fn in_library(&self, cx: &App) -> bool {
        matches!(self.project.read(cx).ui.browser_tab, BrowserTab::Media | BrowserTab::Audio)
    }

    /// Whether the library is what was clicked last, so its shortcuts act.
    pub(crate) fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.in_library(cx) && self.focus.contains_focused(window, cx)
    }

    pub(super) fn forget_hidden(&self, cx: &mut Context<Self>) {
        if self.in_library(cx) && !self.project.read(cx).ui.selected_media.is_empty() {
            let (shown, _) = self.shown_media(cx);
            self.project.update(cx, |project, cx| project.forget_hidden_media(&shown, cx));
        }
    }

    /// Ctrl+A with the library in hand, or with nothing on the timeline to
    /// select instead. False if it is not for the library.
    pub(crate) fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let idle = self.in_library(cx) && self.project.read(cx).duration() <= 0.0;
        if !idle && !self.has_keyboard(window, cx) {
            return false;
        }
        let (mut shown, all) = self.shown_media(cx);
        // The sounds of videos may be folded away.
        shown.truncate(all);
        window.focus(&self.focus);
        self.project.update(cx, |project, cx| project.select_all_media(shown, cx));
        true
    }

    /// A key of its own, with the library in hand. False if it does nothing
    /// here.
    pub(crate) fn key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.has_keyboard(window, cx) {
            return false;
        }
        let picked = self.project.read(cx).ui.selected_media.clone();
        match (key, picked.as_slice()) {
            ("backspace" | "delete", [_, ..]) => self.project.update(cx, |project, cx| project.remove_media(&picked, cx)),
            ("f2", [media]) if self.project.read(cx).ui.browser_tab == BrowserTab::Media => {
                self.rename(*media, window, cx)
            }
            _ => return false,
        }
        true
    }

    pub(super) fn press(&self, media: MediaId, event: &ClickEvent, cx: &mut Context<Self>) {
        let (shown, _) = self.shown_media(cx);
        let modifiers = event.modifiers();
        let mode = SelectMode::from_modifiers(modifiers.shift, modifiers.secondary());
        self.project.update(cx, |project, cx| project.press_media(media, mode, &shown, cx));
    }

    /// A right click: on something selected it is about all of it.
    pub(super) fn open_media_menu(&mut self, media: MediaId, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus);
        if !self.project.read(cx).ui.selected_media.contains(&media) {
            self.project.update(cx, |project, cx| project.select_media(Some(media), cx));
        }
        let picked = self.project.read(cx).ui.selected_media.clone();
        let items = if picked.len() > 1 { self.several_menu(picked, cx) } else { self.media_menu(media, cx) };
        self.show_menu(items, event.position, cx);
    }

    /// What one can do with several media items at once.
    fn several_menu(&self, picked: Vec<MediaId>, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        let project = self.project.read(cx);
        let used = picked.iter().any(|id| project.is_media_used(*id));
        let lost = picked.iter().all(|id| project.missing.contains(id));
        let title = format!("{} files", picked.len());
        let (here, end) = (picked.clone(), picked.clone());
        vec![
            ContextMenuItem::label(title),
            Self::entry("Add at the playhead", cx, move |this, window, cx| {
                this.project.update(cx, |project, cx| project.drop_all_media(&here, DropPlace::Main, project.playhead, cx));
                leave_field(window, cx);
            })
            .icon(Icon::Plus)
            .disabled(lost),
            Self::entry("Add at the end", cx, move |this, window, cx| {
                this.project.update(cx, |project, cx| project.append_all_media(&end, cx));
                leave_field(window, cx);
            })
            .icon(Icon::ArrowRightToLine)
            .disabled(lost),
            ContextMenuItem::separator(),
            Self::entry(if used { "Remove with their clips" } else { "Remove from the library" }, cx, move |this, _, cx| {
                this.project.update(cx, |project, cx| project.remove_media(&picked, cx))
            })
            .icon(Icon::Trash2)
            .shortcut("Del")
            .variant(ContextMenuItemVariant::Destructive),
        ]
    }

    pub(super) fn import(&mut self, target: ImportTarget, cx: &mut Context<Self>) {
        self.pick("Import", Pick::Files, cx, move |this, paths, cx| {
            this.project.update(cx, |project, cx| project.import_to(paths, target, cx));
        });
    }

    /// Asks for the file a media item stands for: it was moved, or another
    /// one should take its place.
    fn locate(&mut self, media: MediaId, cx: &mut Context<Self>) {
        self.pick("Use this file", Pick::File, cx, move |this, mut paths, cx| {
            let path = paths.swap_remove(0);
            this.project.update(cx, |project, cx| project.relink(media, path, cx));
        });
    }

    /// Looks for every missing file, by name, in a folder and those in it.
    fn locate_all(&mut self, cx: &mut Context<Self>) {
        self.pick("Look here", Pick::Folder, cx, |this, mut paths, cx| {
            let folder = paths.swap_remove(0);
            let project = this.project.read(cx);
            let generation = project.generation();
            let names = project.missing.iter().filter_map(|id| {
                Some((*id, project.video.asset(*id)?.path.file_name()?.to_os_string()))
            });
            let wanted: Vec<_> = names.collect();
            let looking = cx.background_spawn(async move { find_files(folder, wanted) });
            cx.spawn(async move |this, cx| {
                let found = looking.await;
                let _ = this.update(cx, |this, cx| {
                    if this.project.read(cx).generation() != generation {
                        return;
                    }
                    if found.is_empty() {
                        return this.say("None of the missing files are in that folder", cx);
                    }
                    this.project.update(cx, |project, cx| {
                        for (media, path) in found {
                            project.relink(media, path, cx);
                        }
                    });
                });
            })
            .detach();
        });
    }

    fn rename(&mut self, media: MediaId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.project.read(cx).video.asset(media).map(|asset| asset.name.clone()) else {
            return;
        };
        let edit = Self::edit_in_place(media, &name, window, cx, |this| &mut this.media.renaming, |this, media, name, cx| {
            this.project.update(cx, |project, cx| project.rename_media(media, &name, cx))
        });
        self.media.renaming = Some(edit);
        cx.notify();
    }

    /// Everything one can do with a media item.
    pub(super) fn media_menu(&self, media: MediaId, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        let project = self.project.read(cx);
        let Some(asset) = project.video.asset(media) else {
            return Vec::new();
        };
        let (picture, sound) = (asset.info.video.is_some(), asset.info.has_audio);
        let (missing, used) = (project.missing.contains(&media), project.is_media_used(media));
        let path = asset.path.clone();
        let act = |icon: Icon, label: &str, action: fn(&mut Project, MediaId, &mut Context<Project>)| {
            Self::entry(label.to_string(), cx, move |this, window, cx| {
                this.project.update(cx, |project, cx| action(project, media, cx));
                // What was added is the next thing one works on.
                leave_field(window, cx);
            })
            .icon(icon)
        };
        let mut items = vec![ContextMenuItem::label(details(asset))];
        if !missing {
            items.push(act(Icon::Plus, "Add at the playhead", |project, media, cx| project.insert_media(media, cx)));
            if picture {
                items.push(act(Icon::ArrowRightToLine, "Add at the end", |project, media, cx| project.add_to_timeline(media, cx)));
                items.push(act(Icon::Layers, "Add as an overlay", |project, media, cx| {
                    project.add_to_lane(LaneKind::Video, media, cx)
                }));
            }
            if picture && sound {
                items.push(act(Icon::Music, "Add only the sound", |project, media, cx| {
                    project.add_to_lane(LaneKind::Audio, media, cx)
                }));
            }
            items.push(ContextMenuItem::separator());
        }
        items.push(Self::entry("Rename", cx, move |this, window, cx| this.rename(media, window, cx)).icon(Icon::Pencil).shortcut("F2"));
        let replace = if missing { "Locate file…" } else { "Replace file…" };
        items.push(Self::entry(replace, cx, move |this, _, cx| this.locate(media, cx)).icon(Icon::Replace));
        if !missing {
            items.push(ContextMenuItem::entry("Show in folder").icon(Icon::FolderOpen).on_select(move |_, cx| cx.reveal_path(&path)));
        }
        items.push(ContextMenuItem::separator());
        let remove = if used { "Remove with its clips" } else { "Remove from the library" };
        items.push(
            Self::entry(remove, cx, move |this, _, cx| {
                this.project.update(cx, |project, cx| project.remove_media(&[media], cx))
            })
            .icon(Icon::Trash2)
            .shortcut("Del")
            .variant(ContextMenuItemVariant::Destructive),
        );
        items
    }

    fn import_menu(&self, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        vec![
            Self::entry("Import to the library…", cx, |this, _, cx| this.import(ImportTarget::Library, cx)).icon(Icon::FolderOpen),
            Self::entry("Import to the end of the timeline…", cx, |this, _, cx| this.import(ImportTarget::Main, cx)).icon(Icon::Film),
            Self::entry("Import music or sound at the playhead…", cx, |this, _, cx| {
                this.import(ImportTarget::Audio, cx)
            })
            .icon(Icon::Music),
        ]
    }

    fn arrange_menu(&self, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        let mut items = vec![ContextMenuItem::label("Sort by")];
        items.extend(Sort::ALL.map(|(sort, label)| {
            Self::entry(label, cx, move |this, _, cx| {
                this.media.sort = sort;
                cx.notify();
            })
            .checked(sort == self.media.sort)
        }));
        items.push(ContextMenuItem::separator());
        items.push(ContextMenuItem::label("Show"));
        items.extend(Show::ALL.map(|(show, label)| {
            Self::entry(label, cx, move |this, _, cx| {
                this.media.show = show;
                this.forget_hidden(cx);
                cx.notify();
            })
            .checked(show == self.media.show)
        }));
        items.push(ContextMenuItem::separator());
        let unused = self.project.read(cx).unused_media().len();
        items.push(
            Self::entry("Remove what is not on the timeline", cx, |this, _, cx| {
                this.project.update(cx, |project, cx| project.remove_unused_media(cx))
            })
            .icon(Icon::Eraser)
            .disabled(unused == 0),
        );
        items
    }

    pub(super) fn media_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.project.read(cx).video.media().is_empty() {
            return self.first_import(window, cx);
        }
        let colors = window.theme().colors;
        let project = self.project.clone();
        let project = project.read(cx);
        let query = self.search.read(cx).content().to_string();
        let found: Vec<MediaAsset> =
            arranged(project.video.media(), &query, &self.media, |id| project.is_media_used(id))
                .into_iter()
                .cloned()
                .collect();
        let missing = project.missing.iter().filter(|id| project.video.asset(**id).is_some()).count();
        let arranged = self.media.sort != Sort::Added || self.media.show != Show::All;
        let rows = self.media.rows;

        let toolbar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px(px(PADDING))
            .pt(px(10.))
            .child(
                Button::new("import", if self.width < 330. { "" } else { "Import" })
                    .with_icon(Icon::Plus)
                    .tooltip("Import videos, photos and sounds")
                    .on_click(cx.listener(|this, _, _, cx| this.import(ImportTarget::Library, cx))),
            )
            .child(
                self.menu_button("import-more", Icon::ChevronDown, "Where to import", cx, Self::import_menu)
                    .size(ButtonSize::IconXSmall),
            )
            .child(field_box("clear-search", Icon::Search, &self.search, window, cx))
            .child(
                self.menu_button("arrange", Icon::ListFilter, "Sort and filter", cx, Self::arrange_menu)
                    .selected(arranged),
            )
            .child(
                Button::icon(
                    "view",
                    if rows { Icon::LayoutGrid } else { Icon::List },
                    if rows { "Show as cards" } else { "Show as a list" },
                )
                .size(ButtonSize::IconSmall)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.media.rows = !this.media.rows;
                    cx.notify();
                })),
            );

        let lost = (missing > 0).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .mx(px(PADDING))
                .mt_2()
                .p_2()
                .rounded(px(8.))
                .bg(colors.destructive.opacity(0.12))
                .text_xs()
                .child(icon_view(Icon::TriangleAlert, 15., colors.destructive))
                .child(one_line(match missing {
                    _ if self.width < 300. => format!("{missing} missing"),
                    1 => "1 file is missing".into(),
                    _ => format!("{missing} files are missing"),
                }).flex_1())
                .child(
                    Button::new("locate-all", "Find in folder…")
                        .size(ButtonSize::XSmall)
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(|this, _, _, cx| this.locate_all(cx))),
                )
        });

        let empty = found.is_empty();
        let list = if rows {
            let rows: Vec<_> = found.iter().map(|asset| self.media_row(asset, window, cx)).collect();
            div().flex().flex_col().gap_0p5().children(rows)
        } else {
            let (columns, width) = self.columns(112.);
            let height = width * 9. / 16.;
            let tiles: Vec<_> = found.iter().map(|asset| self.media_tile(asset, height, window, cx)).collect();
            tile_grid(columns).gap(px(GAP)).children(tiles)
        };
        div()
            .id("media")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .map(|this| self.takes_files(this, window, cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let items = this.import_menu(cx);
                    this.show_menu(items, event.position, cx);
                }),
            )
            .child(toolbar)
            .children(lost)
            .child(
                scrolling("media-list")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.project.update(cx, |project, cx| project.select_media(None, cx))
                    }))
                    .child(list)
                    .when(empty, |this| this.child(hint("Nothing here goes by that name or kind.", window).text_center().p_4())),
            )
            .into_any_element()
    }

    /// Files dropped here go to the library only.
    fn takes_files<E: InteractiveElement + Styled>(&self, area: E, window: &Window, cx: &mut Context<Self>) -> E {
        let color = window.theme().colors.primary;
        area.can_drop(|what, _, _| {
            // A project opens instead: the window sees to that.
            what.downcast_ref::<ExternalPaths>()
                .is_some_and(|files| !files.paths().iter().any(|path| is_project(path)))
        })
        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(color.opacity(0.1)))
        .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
            let paths = files.paths().to_vec();
            this.project.update(cx, |project, cx| project.import_to(paths, ImportTarget::Library, cx));
        }))
    }

    fn first_import(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p(px(PADDING))
            .child(
                div()
                    .id("first-import")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .p_3()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .border_2()
                    .border_dashed()
                    .border_color(colors.input)
                    .cursor_pointer()
                    .text_center()
                    .hover(|style| style.border_color(colors.primary).bg(colors.muted.opacity(0.4)))
                    .map(|this| self.takes_files(this, window, cx))
                    .child(icon_view(Icon::ImagePlus, 30., colors.muted_foreground))
                    .child(div().text_sm().font_weight(gpui::FontWeight::MEDIUM).child("Import your footage"))
                    .child(hint("Click here, or drop videos, photos and music", window))
                    .child(
                        div().mt_2().child(
                            Button::new("import", "Import")
                                .with_icon(Icon::Plus)
                                .on_click(cx.listener(|this, _, _, cx| this.import(ImportTarget::Library, cx))),
                        ),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.import(ImportTarget::Library, cx))),
            )
            .into_any_element()
    }

    /// The picture of a media item, filling its place.
    fn media_picture(&self, asset: &MediaAsset, window: &Window, cx: &Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        let project = self.project.read(cx);
        if asset.info.video.is_none() {
            return match project.waveforms.get(&asset.id) {
                Some(peaks) => div()
                    .size_full()
                    .px_2()
                    .py_3()
                    .rounded(CORNER)
                    .bg(colors.track_audio.opacity(0.25))
                    .child(outline(peaks.clone(), asset.info.duration, 1., colors.track_audio))
                    .into_any_element(),
                None => icon_view(Icon::Music, 22., colors.muted_foreground).into_any_element(),
            };
        }
        let scrub = self.media.scrub.filter(|(id, _)| *id == asset.id && !asset.info.still);
        let picture = match scrub {
            Some((_, part)) => project.picture_at(asset.id, f64::from(part) * asset.info.duration),
            None => project.thumbnails.get(&asset.id),
        };
        match picture {
            Some(picture) => img(picture.clone()).size_full().rounded(CORNER).object_fit(ObjectFit::Cover).into_any_element(),
            None => icon_view(if asset.info.still { Icon::Image } else { Icon::Film }, 22., colors.muted_foreground)
                .into_any_element(),
        }
    }

    /// Follows the mouse along a card, to look through its video.
    fn scrubbing(&self, media: MediaId, cx: &Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let shown = bounds.intersect(&window.content_mask().bounds);
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    let part = (event.position.x - bounds.left()) / bounds.size.width;
                    let over = shown.contains(&event.position) && !cx.has_active_drag();
                    // In steps, not to draw again for every pixel.
                    let now = over.then_some((media, (part * 48.).floor() / 48.));
                    let _ = this.update(cx, |this, cx| {
                        let mine = this.media.scrub.is_some_and(|(id, _)| id == media);
                        if (over || mine) && this.media.scrub != now {
                            this.media.scrub = now;
                            cx.notify();
                        }
                    });
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn rename_field(&self, media: MediaId, window: &Window) -> Option<gpui::Div> {
        let theme = *window.theme();
        let edit = self.media.renaming.as_ref().filter(|edit| edit.what == media)?;
        Some(
            div()
                .w_full()
                .px_1()
                .rounded(px(4.))
                .border_1()
                .border_color(theme.colors.ring)
                .bg(theme.colors.background)
                .text_xs()
                // A click in it is not a click on the card.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(edit.input.clone()),
        )
    }

    /// Clicks, dragging and the menu, the same for cards and rows.
    fn media_actions<E>(&self, element: E, asset: &MediaAsset, cx: &mut Context<Self>) -> E
    where
        E: StatefulInteractiveElement + InteractiveElement + FluentBuilder,
    {
        let id = asset.id;
        let missing = self.project.read(cx).missing.contains(&id);
        let item = self.project.read(cx).drag_media(id);
        element
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                // Not also a click on the empty space around it.
                cx.stop_propagation();
                this.press(id, event, cx);
                if event.click_count() == 2 && !event.modifiers().modified() && !missing {
                    this.project.update(cx, |project, cx| project.insert_media(id, cx));
                    // Delete takes the clip away, not the file.
                    leave_field(window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| this.open_media_menu(id, event, window, cx)),
            )
            .when(!missing, |this| this.on_drag(item, drag_preview))
    }

    fn add_button(&self, media: MediaId) -> Button {
        let project = self.project.clone();
        Button::icon(("add", media), Icon::Plus, "Add at the playhead")
            .size(ButtonSize::IconXSmall)
            .variant(ButtonVariant::Default)
            .on_click(move |_, window, cx| {
                project.update(cx, |project, cx| project.insert_media(media, cx));
                leave_field(window, cx);
            })
    }

    fn media_tile(&self, asset: &MediaAsset, height: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let id = asset.id;
        let project = self.project.read(cx);
        let missing = project.missing.contains(&id);
        let (used, selected) = (project.is_media_used(id), project.ui.selected_media.contains(&id));
        let mut overlay = Vec::new();
        if asset.info.video.is_some() && !asset.info.still && !missing {
            overlay.push(self.scrubbing(id, cx).into_any_element());
        }
        if let Some((_, part)) = self.media.scrub.filter(|(over, _)| *over == id) {
            let line = div().absolute().top_0().left(gpui::relative(part)).w(px(1.)).h_full().bg(gpui::white());
            overlay.push(line.into_any_element());
        }
        if !missing {
            let about = if asset.info.still { "Photo".into() } else { short_time(asset.info.duration) };
            overlay.push(tile_badge(about));
        }
        if used && !missing {
            overlay.push(used_mark(id).absolute().top(px(4.)).left(px(4.)).into_any_element());
        }
        if missing {
            overlay.push(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .bg(gpui::black().opacity(0.7))
                    .child(icon_view(Icon::TriangleAlert, 16., gpui::rgb(0xFF8A80).into()))
                    .child(
                        Button::new(("locate", id), "Locate…")
                            .size(ButtonSize::XSmall)
                            .variant(ButtonVariant::Secondary)
                            .on_click(cx.listener(move |this, _, _, cx| this.locate(id, cx))),
                    )
                    .into_any_element(),
            );
        } else {
            let project = self.project.clone();
            overlay.push(tile_action(("add", id), Icon::Plus, "Add at the playhead", move |window, cx| {
                project.update(cx, |project, cx| project.insert_media(id, cx));
                leave_field(window, cx);
            }));
        }
        if let Some(field) = self.rename_field(id, window) {
            overlay.push(field.absolute().bottom_0().left_0().into_any_element());
        }
        let picture = self.media_picture(asset, window, cx);
        let card = tile(("media", id), asset.name.clone(), height, picture, overlay, selected, window);
        self.media_actions(card, asset, cx).into_any_element()
    }

    fn media_row(&self, asset: &MediaAsset, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let id = asset.id;
        let theme = *window.theme();
        let colors = theme.colors;
        let project = self.project.read(cx);
        let missing = project.missing.contains(&id);
        let (used, selected) = (project.is_media_used(id), project.ui.selected_media.contains(&id));
        let name = match self.rename_field(id, window) {
            Some(field) => field,
            None => one_line(asset.name.clone()),
        };
        let row = div()
            .id(("media-row", id))
            .group("media-row")
            .flex()
            .items_center()
            .gap_2()
            .p_1()
            .rounded(theme.radius)
            .cursor_pointer()
            .when(selected, |this| this.bg(colors.accent))
            .when(!selected, |this| this.hover(|style| style.bg(colors.muted.opacity(0.6))))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(56.))
                    .h(px(32.))
                    .rounded(px(5.))
                    .overflow_hidden()
                    .bg(colors.secondary)
                    .child(if asset.info.video.is_none() {
                        icon_view(Icon::Music, 15., colors.track_audio).into_any_element()
                    } else {
                        self.media_picture(asset, window, cx)
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .child(name)
                    .child(one_line(details(asset)).text_size(px(11.)).text_color(colors.muted_foreground)),
            )
            .when(missing, |this| {
                this.child(
                    Button::new(("locate", id), "Locate…")
                        .with_icon(Icon::TriangleAlert)
                        .size(ButtonSize::XSmall)
                        .variant(ButtonVariant::Destructive)
                        .on_click(cx.listener(move |this, _, _, cx| this.locate(id, cx))),
                )
            })
            .when(!missing, |this| {
                this.child(
                    div()
                        .flex_none()
                        .invisible()
                        .group_hover("media-row", |style| style.visible())
                        .child(self.add_button(id)),
                )
            })
            .when(used, |this| this.child(used_mark(id)));
        self.media_actions(row, asset, cx).into_any_element()
    }
}

/// Says that a media item is on the timeline.
fn used_mark(media: MediaId) -> gpui::Stateful<gpui::Div> {
    div()
        .id(("used", media))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded_full()
        .bg(gpui::black().opacity(0.6))
        .child(icon_view(Icon::Check, 10., gpui::white()))
        .tooltip(|_, cx| Tooltip::view("On the timeline".into(), None, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(id: MediaId, name: &str, duration: f64, video: bool, still: bool) -> MediaAsset {
        let video = video.then_some(media::VideoInfo { width: 16, height: 9, frame_rate: 30.0 });
        MediaAsset {
            id,
            path: name.into(),
            name: name.into(),
            info: media::MediaInfo { duration, video, has_audio: !still, still },
        }
    }

    #[test]
    fn the_library_sorts_and_filters() {
        let media =
            [asset(1, "beach.mp4", 5.0, true, false), asset(2, "Song.wav", 90.0, false, false), asset(3, "a.png", 5.0, true, true)];
        let ids = |query: &str, sort, show| -> Vec<MediaId> {
            let view = MediaView { sort, show, ..MediaView::default() };
            arranged(&media, query, &view, |id| id == 1).iter().map(|asset| asset.id).collect()
        };
        assert_eq!(ids("", Sort::Added, Show::All), [3, 2, 1]);
        assert_eq!(ids("", Sort::Name, Show::All), [3, 1, 2]);
        assert_eq!(ids("", Sort::Kind, Show::All), [1, 3, 2]);
        assert_eq!(ids("", Sort::Longest, Show::All)[0], 2);
        assert_eq!(ids(" SONG", Sort::Added, Show::All), [2]);
        assert_eq!(ids("", Sort::Added, Show::Photos), [3]);
        assert_eq!(ids("", Sort::Added, Show::Unused), [3, 2]);
    }

    #[test]
    fn missing_files_are_found_in_folders_below() {
        let folder = std::env::temp_dir().join(format!("gume-find-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("a/b")).unwrap();
        std::fs::write(folder.join("a/b/clip.mp4"), "").unwrap();
        let found = find_files(folder.clone(), vec![(1, "clip.mp4".into()), (2, "other.mp4".into())]);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [(1, folder.join("a/b/clip.mp4"))]);
    }
}
