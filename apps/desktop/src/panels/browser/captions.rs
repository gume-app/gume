//! The Captions tab: a list to correct them in, automatic captions, and
//! looks for them.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, ListState, MouseButton, MouseDownEvent, SharedString, Window,
    div, list, prelude::*, px,
};

use super::{
    Browser, Edit, GAP, PADDING, Pick, field_box, heading, hint, new_rows, scrolling,
};
use crate::assets::Icon;
use crate::autocaption::{Language, Quality};
use crate::captions::{CaptionId, CaptionTemplate, SelectMode, StyleChange, TextPreset, format_timestamp, srt};
use crate::components::{
    Button, ButtonSize, ButtonVariant, ContextMenuItem, ContextMenuItemVariant, Select, SelectOption, TextInput,
    empty_state, icon_view, progress_bar, text_tabs, tile_grid,
};
use crate::drag::Dragged;
use crate::panels::on_project;
use crate::project::{Project, TextTrack};
use crate::theme::ActiveTheme;
use crate::video_track::{CaptionSource, LaneKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    List,
    Automatic,
    Styles,
}

impl Page {
    const ALL: [(Self, &str); 3] = [(Self::List, "Captions"), (Self::Automatic, "Automatic"), (Self::Styles, "Styles")];
}

/// What of a caption is being typed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Text,
    Start,
    End,
}

pub(super) struct CaptionView {
    page: Page,
    finding: bool,
    find: Entity<TextInput>,
    replace: Entity<TextInput>,
    match_case: bool,
    quality: Quality,
    languages: Rc<[SelectOption]>,
    pub editing: Option<Edit<(CaptionId, Part)>>,
    rows: ListState,
    /// The captions listed, each with a mark of what its height depends on.
    shown: Vec<(CaptionId, u64)>,
    /// The one being said, to scroll along while playing.
    said: Option<CaptionId>,
}

impl CaptionView {
    pub(super) fn new(cx: &mut Context<Browser>) -> Self {
        // One already here beats one to download.
        let ready = [Quality::Better, Quality::Best, Quality::Fast].into_iter().find(|quality| quality.is_downloaded());
        Self {
            page: Page::List,
            finding: false,
            find: cx.new(|cx| TextInput::new("Find", cx).bare()),
            replace: cx.new(|cx| TextInput::new("Replace with", cx).bare()),
            match_case: false,
            quality: ready.unwrap_or(Quality::Better),
            languages: Language::ALL.map(|language| SelectOption::from(language.label())).into(),
            editing: None,
            rows: new_rows(),
            shown: Vec::new(),
            said: None,
        }
    }

    pub(super) fn fields(&self) -> [&Entity<TextInput>; 2] {
        [&self.find, &self.replace]
    }
}

/// Seconds from "75", "1:15.5", "01:15,500" or "1:02:03".
fn parse_time(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() || text.split(':').count() > 3 {
        return None;
    }
    text.split(':').try_fold(0.0, |total, part| {
        let part: f64 = part.trim().parse().ok()?;
        (part.is_finite() && part >= 0.0).then_some(total * 60.0 + part)
    })
}

/// The caption the buttons over the list split: the one at the playhead.
fn at_playhead(project: &Project) -> Option<CaptionId> {
    project.captions.active_at(project.playhead).next().map(|caption| caption.id)
}

impl Browser {
    fn import_srt(&mut self, cx: &mut Context<Self>) {
        self.pick("Import", Pick::File, cx, |this, mut paths, cx| {
            let path = paths.swap_remove(0);
            this.project.update(cx, |project, cx| {
                project.status = Some(match std::fs::read(&path) {
                    Ok(contents) => {
                        // Old files are often not in UTF-8: keep what can be read.
                        let cues = srt::parse(&String::from_utf8_lossy(&contents));
                        let count = cues.len();
                        if count > 0 {
                            project.replace_captions(cues, cx);
                        }
                        match count {
                            0 => "There are no captions in that file".into(),
                            _ => format!("Imported {count} captions").into(),
                        }
                    }
                    Err(error) => format!("Could not read file: {error}").into(),
                });
                cx.notify();
            });
        });
    }

    fn export_srt(&mut self, cx: &mut Context<Self>) {
        let contents = self.project.read(cx).captions.to_srt();
        let directory = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let path = cx.prompt_for_new_path(&directory, Some("captions.srt"));
        let project = self.project.clone();
        cx.spawn(async move |_, cx| {
            let path = path.await;
            let _ = project.update(cx, |project, cx| {
                project.status = Some(match path {
                    Ok(Ok(Some(path))) if project.uses_file(&path) => crate::project::FILE_IN_USE.into(),
                    Ok(Ok(Some(path))) => match std::fs::write(&path, contents) {
                        Ok(()) => format!("Saved {}", path.display()).into(),
                        Err(error) => format!("Could not save file: {error}").into(),
                    },
                    Ok(Err(error)) => format!("No file dialog here: {error}").into(),
                    _ => return,
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// While playing, keeps the caption being said in sight.
    pub(super) fn follow_playhead(&mut self, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        let said = at_playhead(project);
        let moved = std::mem::replace(&mut self.captions.said, said) != said;
        if moved && project.is_playing() && self.captions.editing.is_none() {
            let row = self.captions.shown.iter().position(|(id, _)| Some(*id) == said);
            if let Some(row) = row {
                self.captions.rows.scroll_to_reveal_item(row);
            }
        }
    }

    pub(super) fn captions_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = self.captions.page;
        let labels = Page::ALL.map(|(_, label)| SharedString::from(label));
        let selected = Page::ALL.iter().position(|(which, _)| *which == page).unwrap_or(0);
        let this = cx.entity();
        let pages = text_tabs("caption-pages", &labels, selected, window, move |index, _, cx| {
            this.update(cx, |this, cx| this.open_page(Page::ALL[index].0, cx))
        });
        let content = match page {
            Page::List => self.caption_list(window, cx),
            Page::Automatic => self.automatic(window, cx),
            Page::Styles => self.caption_styles(window, cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(pages)
            // Also seen from the other pages: it takes a while.
            .children((page != Page::Automatic).then(|| self.caption_progress(window, cx)).flatten().map(|progress| {
                div().flex_none().px(px(PADDING)).pt_2().child(progress)
            }))
            .child(content)
            .into_any_element()
    }

    fn open_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.captions.page = page;
        cx.notify();
    }

    fn caption_progress(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let part = self.project.read(cx).autocaption_progress()?;
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(progress_bar(part, window))
                .child(format!("{:.0}%", part * 100.0))
                .child(
                    Button::new("cancel-captions", "Cancel")
                        .size(ButtonSize::XSmall)
                        .variant(ButtonVariant::Ghost)
                        .on_click(on_project(&self.project, |project, cx| project.cancel_autocaption(cx))),
                ),
        )
    }

    // --- The list -------------------------------------------------------

    fn caption_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        let project = self.project.read(cx);
        let track = &project.captions;
        let total = track.captions().len();
        if total == 0 {
            self.captions.shown.clear();
            self.captions.rows.reset(0);
            return self.no_captions(window, cx);
        }
        let (selected, at_playhead) = (track.selection_len(), at_playhead(project));
        let playhead = project.playhead;
        let find = if self.captions.finding { self.captions.find.read(cx).content() } else { "" };
        let found = (!find.is_empty()).then(|| project.find_text(find, self.captions.match_case));
        self.list_captions(found.as_deref(), cx);

        let toolbar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px(px(PADDING))
            .pt_2()
            .child(
                Button::new("add-caption", "Add")
                    .with_icon(Icon::Plus)
                    .size(ButtonSize::Small)
                    .variant(ButtonVariant::Secondary)
                    .tooltip("Add a caption at the playhead")
                    .on_click(on_project(&self.project, |project, cx| project.add_caption(cx))),
            )
            .child(
                Button::icon("split-caption", Icon::Scissors, "Split the caption at the playhead")
                    .size(ButtonSize::IconSmall)
                    .disabled(at_playhead.is_none())
                    .on_click(on_project(&self.project, move |project, cx| {
                        if let Some(id) = at_playhead {
                            project.split_item(TextTrack::Captions, id, cx)
                        }
                    })),
            )
            .child(
                Button::icon(
                    "join-captions",
                    Icon::FoldHorizontal,
                    if selected > 1 { "Join the selected captions" } else { "Join with the next caption" },
                )
                .size(ButtonSize::IconSmall)
                .disabled(selected == 0)
                .on_click(on_project(&self.project, |project, cx| {
                    let ids: Vec<_> = project.captions.selected_captions().map(|caption| caption.id).collect();
                    match ids[..] {
                        [] => {}
                        [id] => project.merge_with_next(TextTrack::Captions, id, cx),
                        _ => project.merge_selected(cx),
                    }
                })),
            )
            .child(
                Button::icon("find-text", Icon::Search, "Find and replace")
                    .size(ButtonSize::IconSmall)
                    .selected(self.captions.finding)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.captions.finding = !this.captions.finding;
                        if this.captions.finding {
                            window.focus(&gpui::Focusable::focus_handle(this.captions.find.read(cx), cx));
                        } else {
                            crate::components::leave_field(window, cx);
                        }
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(self.menu_button("caption-more", Icon::Ellipsis, "Import, export and more", cx, Self::list_menu));
        let finder = self.captions.finding.then(|| self.finder(found.as_deref(), window, cx));
        let status = match selected {
            0 if total == 1 => "1 caption".into(),
            0 => format!("{total} captions"),
            _ => format!("{selected} of {total} selected"),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(toolbar)
            .children(finder)
            .child(if self.captions.shown.is_empty() {
                div().flex_1().child(hint("No caption has that.", window).text_center().p_4()).into_any_element()
            } else {
                let rows = cx.processor(move |this: &mut Self, row: usize, window, cx| {
                    this.caption_row(row, playhead, window, cx)
                });
                list(self.captions.rows.clone(), rows).flex_1().min_h_0().mt_2().into_any_element()
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px(px(PADDING))
                    .py_1p5()
                    .border_t_1()
                    .border_color(colors.border)
                    .text_size(px(11.))
                    .text_color(colors.muted_foreground)
                    .child(div().flex_none().child(status))
                    .when(self.width > 330., |this| this.child("Double click to edit")),
            )
            .into_any_element()
    }

    /// Works out which captions the list shows, and has those measured anew
    /// whose height may have changed.
    fn list_captions(&mut self, found: Option<&[(TextTrack, CaptionId)]>, cx: &App) {
        let editing = self.captions.editing.as_ref().map(|edit| edit.what);
        let captions = self.project.read(cx).captions.captions().iter();
        let shown: Vec<(CaptionId, u64)> = captions
            .filter(|caption| {
                found.is_none_or(|found| found.contains(&(TextTrack::Captions, caption.id)))
                    || editing.is_some_and(|(id, _)| id == caption.id)
            })
            .map(|caption| {
                let mut mark = DefaultHasher::new();
                caption.text.hash(&mut mark);
                editing.is_some_and(|what| what == (caption.id, Part::Text)).hash(&mut mark);
                (caption.id, mark.finish())
            })
            .collect();
        if shown == self.captions.shown {
            return;
        }
        let rows = &self.captions.rows;
        if shown.len() == self.captions.shown.len() {
            for (row, (new, old)) in shown.iter().zip(&self.captions.shown).enumerate() {
                if new != old {
                    rows.splice(row..row + 1, 1);
                }
            }
        } else {
            let top = rows.logical_scroll_top();
            rows.reset(shown.len());
            rows.scroll_to(top);
        }
        self.captions.shown = shown;
    }

    fn no_captions(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        scrolling("no-captions")
            .items_center()
            .child(
                empty_state(
                    Icon::Captions,
                    "No captions yet",
                    "OpenCut can listen to the sound and write them, with their timing",
                    window,
                )
                .p_3(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .w_full()
                    .max_w(px(260.))
                    .child(
                        Button::new("automatic", "Automatic captions")
                            .with_icon(Icon::WandSparkles)
                            .full_width()
                            .on_click(cx.listener(|this, _, _, cx| this.open_page(Page::Automatic, cx))),
                    )
                    .child(
                        Button::new("import-srt", "Import an SRT file")
                            .with_icon(Icon::FolderOpen)
                            .variant(ButtonVariant::Secondary)
                            .full_width()
                            .on_click(cx.listener(|this, _, _, cx| this.import_srt(cx))),
                    )
                    .child(
                        Button::new("add-caption", "Write one at the playhead")
                            .with_icon(Icon::Plus)
                            .variant(ButtonVariant::Secondary)
                            .full_width()
                            .on_click(on_project(&self.project, |project, cx| project.add_caption(cx))),
                    ),
            )
            .into_any_element()
    }

    fn list_menu(&self, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        let project = self.project.clone();
        vec![
            Self::entry("Import SRT…", cx, |this, _, cx| this.import_srt(cx)).icon(Icon::Download),
            Self::entry("Export SRT…", cx, |this, _, cx| this.export_srt(cx)).icon(Icon::Upload),
            ContextMenuItem::separator(),
            Self::entry("Select all captions", cx, |this, _, cx| {
                this.project.update(cx, |project, cx| {
                    project.clear_selection(cx);
                    project.captions.select_all();
                    cx.notify();
                })
            })
            .icon(Icon::SquareDashed),
            ContextMenuItem::entry("Delete all captions").icon(Icon::Trash2).variant(ContextMenuItemVariant::Destructive).on_select(
                move |_, cx| {
                    project.update(cx, |project, cx| {
                        project.checkpoint();
                        project.captions.select_all();
                        project.captions.delete_selected();
                        cx.notify();
                    })
                },
            ),
        ]
    }

    fn finder(&self, found: Option<&[(TextTrack, CaptionId)]>, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = window.theme().colors;
        let result = found.map(|found| {
            let captions = found.iter().filter(|(track, _)| *track == TextTrack::Captions).count();
            let many = |count: usize, what: &str| format!("{count} {what}{}", if count == 1 { "" } else { "s" });
            match (captions, found.len() - captions) {
                (0, 0) => "Nothing found".into(),
                (0, texts) => format!("In {}", many(texts, "text")),
                (captions, 0) => format!("In {}", many(captions, "caption")),
                (captions, texts) => format!("In {} and {}", many(captions, "caption"), many(texts, "text")),
            }
        });
        let nothing = found.is_none_or(<[_]>::is_empty);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1p5()
            .mx(px(PADDING))
            .mt_2()
            .p_2()
            .rounded(px(8.))
            .bg(colors.secondary.opacity(0.5))
            .child(
                div().flex().gap_1().child(field_box("clear-find", Icon::Search, &self.captions.find, window, cx)).child(
                    Button::icon("match-case", Icon::CaseUpper, "Match upper and lower case")
                        .selected(self.captions.match_case)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.captions.match_case = !this.captions.match_case;
                            cx.notify();
                        })),
                ),
            )
            .child(div().flex().child(field_box("clear-replace", Icon::Replace, &self.captions.replace, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(hint(result.unwrap_or_else(|| "Captions and texts".into()), window))
                    .child(
                        Button::new("replace-all", "Replace all")
                            .size(ButtonSize::XSmall)
                            .disabled(nothing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let find = this.captions.find.read(cx).content().to_string();
                                let with = this.captions.replace.read(cx).content().to_string();
                                let match_case = this.captions.match_case;
                                this.project.update(cx, |project, cx| {
                                    project.replace_text(&find, &with, match_case, cx);
                                })
                            })),
                    ),
            )
    }

    fn caption_row(&mut self, row: usize, playhead: f64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        let project = self.project.read(cx);
        // The list may be a frame behind the captions.
        let caption = self.captions.shown.get(row).and_then(|(id, _)| project.captions.get(*id));
        let Some(caption) = caption else {
            return div().into_any_element();
        };
        let id = caption.id;
        let selected = project.captions.is_selected(id);
        let said = caption.start <= playhead && playhead < caption.end;
        let (start, end, text) = (caption.start, caption.end, caption.text.clone());
        let editing = self.captions.editing.as_ref().filter(|edit| edit.what.0 == id);
        let field = |part: Part| editing.filter(|edit| edit.what.1 == part).map(|edit| edit.input.clone());
        let boxed = |input: Entity<TextInput>| {
            div()
                .px_1()
                .rounded(px(4.))
                .border_1()
                .border_color(colors.ring)
                .bg(colors.background)
                .text_color(colors.foreground)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(input)
        };
        let time = |part: Part, seconds: f64| match field(part) {
            Some(input) => boxed(input).w(px(64.)).into_any_element(),
            None => div()
                .id(if part == Part::Start { "start" } else { "end" })
                .px_1()
                .rounded(px(4.))
                .hover(|style| style.bg(colors.background).text_color(colors.foreground))
                .child(format_timestamp(seconds))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.edit_caption(id, part, window, cx);
                }))
                .into_any_element(),
        };
        let tool = |name: &'static str, icon: Icon, help: &'static str| {
            Button::icon(name, icon, help).size(ButtonSize::IconXSmall).icon_color(colors.muted_foreground)
        };
        let times = div()
            .flex()
            .items_center()
            .h(px(22.))
            .ml(px(-4.))
            .text_size(px(11.))
            .text_color(if said { colors.primary } else { colors.muted_foreground })
            .child(time(Part::Start, start))
            .child("–")
            .child(time(Part::End, end))
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .invisible()
                    .group_hover("caption", |style| style.visible())
                    .child(tool("edit", Icon::Pencil, "Edit the words").on_click(cx.listener(
                        move |this, _, window, cx| this.edit_caption(id, Part::Text, window, cx),
                    )))
                    .child(tool("join", Icon::FoldHorizontal, "Join with the next").on_click(on_project(
                        &self.project,
                        move |project, cx| project.merge_with_next(TextTrack::Captions, id, cx),
                    )))
                    .child(
                        tool("delete", Icon::Trash2, "Delete")
                            .on_click(on_project(&self.project, move |project, cx| delete(project, id, cx))),
                    ),
            );
        let words = match field(Part::Text) {
            Some(input) => boxed(input).ml(px(-5.)),
            None if text.trim().is_empty() => div().text_color(colors.muted_foreground).child("Empty"),
            None => div().line_clamp(4).text_ellipsis().child(text),
        };
        div()
            .px(px(PADDING - 6.))
            .pb(px(2.))
            .child(
                div()
                    .id(("caption", id))
                    .group("caption")
                    .flex()
                    .flex_col()
                    .px_2()
                    .pt_0p5()
                    .pb_1p5()
                    .rounded(px(8.))
                    .border_1()
                    .cursor_pointer()
                    .border_color(if selected { colors.primary } else { gpui::transparent_black() })
                    .when(selected || said, |this| this.bg(colors.accent.opacity(if selected { 0.8 } else { 0.4 })))
                    .when(!selected, |this| this.hover(|style| style.bg(colors.muted.opacity(0.6))))
                    .child(times)
                    .child(words.text_sm())
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            return this.edit_caption(id, Part::Text, window, cx);
                        }
                        let modifiers = event.modifiers();
                        let mode = SelectMode::from_modifiers(modifiers.shift, modifiers.secondary());
                        this.project.update(cx, |project, cx| project.select_caption(id, mode, cx));
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let items = this.caption_menu(id, cx);
                            this.show_menu(items, event.position, cx);
                        }),
                    ),
            )
            .into_any_element()
    }

    fn caption_menu(&self, id: CaptionId, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        let project = self.project.read(cx);
        let inside = at_playhead(project) == Some(id);
        let many = project.captions.is_selected(id) && project.captions.selection_len() > 1;
        let act = |icon: Icon, label: &'static str, action: fn(&mut Project, CaptionId, &mut Context<Project>)| {
            Self::entry(label, cx, move |this, _, cx| this.project.update(cx, |project, cx| action(project, id, cx)))
                .icon(icon)
        };
        vec![
            Self::entry("Edit the words", cx, move |this, window, cx| this.edit_caption(id, Part::Text, window, cx)).icon(Icon::Pencil),
            act(Icon::ArrowLeftToLine, "Go to its start", |project, id, cx| project.select_caption(id, SelectMode::Replace, cx)),
            ContextMenuItem::separator(),
            act(Icon::SquareSplitHorizontal, "Split at the playhead", |project, id, cx| project.split_item(TextTrack::Captions, id, cx))
                .disabled(!inside),
            if many {
                act(Icon::FoldHorizontal, "Join the selected", |project, _, cx| project.merge_selected(cx))
            } else {
                act(Icon::FoldHorizontal, "Join with the next", |project, id, cx| project.merge_with_next(TextTrack::Captions, id, cx))
            },
            ContextMenuItem::separator(),
            if many {
                act(Icon::Trash2, "Delete the selected", |project, _, cx| project.delete_selected(cx))
            } else {
                act(Icon::Trash2, "Delete", delete)
            }
            .variant(ContextMenuItemVariant::Destructive),
        ]
    }

    fn edit_caption(&mut self, id: CaptionId, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.project.read(cx).captions.get(id).map(|caption| match part {
            Part::Text => caption.text.clone(),
            Part::Start => format_timestamp(caption.start),
            Part::End => format_timestamp(caption.end),
        }) else {
            return;
        };
        let what = (id, part);
        let edit = Self::edit_in_place(what, &text, window, cx, |this| &mut this.captions.editing, Self::caption_edited);
        self.captions.editing = Some(edit);
        cx.notify();
    }

    fn caption_edited(&mut self, (id, part): (CaptionId, Part), typed: String, cx: &mut Context<Self>) {
        let Some((start, end)) = self.project.read(cx).captions.get(id).map(|it| (it.start, it.end)) else {
            return;
        };
        if part == Part::Text {
            return self
                .project
                .update(cx, |project, cx| project.set_item_text(TextTrack::Captions, id, typed, cx));
        }
        let old = if part == Part::Start { start } else { end };
        if typed == format_timestamp(old) {
            return;
        }
        let Some(time) = parse_time(&typed) else {
            return self.say("Type a time like 1:15.5", cx);
        };
        let (start, end) = if part == Part::Start { (time, end) } else { (start, time) };
        if start >= end {
            return self.say("A caption has to end after it starts", cx);
        }
        self.project.update(cx, |project, cx| project.set_item_span(TextTrack::Captions, id, start, end, cx));
    }

    // --- Automatic captions ---------------------------------------------

    fn automatic(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        let project = self.project.read(cx);
        // What to listen to: all tracks as heard, one track, or the
        // selected clip.
        let current = project.effective_caption_source();
        let mut sources = vec![CaptionSource::All, CaptionSource::Main];
        sources.extend(project.video.lanes().iter().filter_map(|lane| {
            let heard =
                lane.clips.iter().any(|clip| project.video.asset(clip.media).is_some_and(|asset| asset.info.has_audio));
            (heard || lane.kind == LaneKind::Audio).then_some(CaptionSource::Lane(lane.id))
        }));
        if let Some(clip) = project.video.selected() {
            sources.push(CaptionSource::Clip(clip));
        }
        let options: Vec<SelectOption> =
            sources.iter().map(|source| project.caption_source_label(*source).into()).collect();
        let chosen = sources.iter().position(|source| *source == current);
        let language = Language::ALL.iter().position(|language| *language == project.caption_language);
        let nothing = project.video.transcription_plan(current).is_none();
        let writing = self.caption_progress(window, cx);
        let quality = self.captions.quality;
        let replaces = !project.captions.captions().is_empty();

        let mut notes = Vec::new();
        if nothing {
            notes.push(if project.video.media().is_empty() {
                "Import a video or a sound with speech first.".to_string()
            } else {
                format!("{} has no sound to listen to.", project.caption_source_label(current))
            });
        } else if !quality.is_downloaded() {
            notes.push(format!("The {} MB speech model is downloaded first, only once.", quality.megabytes()));
        }
        if replaces && !nothing {
            notes.push(match current {
                CaptionSource::All => "The captions there are now are replaced; undo brings them back.".into(),
                _ => "Captions in that stretch are replaced, the others stay; undo brings them back.".into(),
            });
        }

        let (pick_source, pick_language) = (self.project.clone(), self.project.clone());
        let qualities = Quality::ALL.map(|choice| self.quality_row(choice, window, cx));
        let labeled = |label: &'static str, control: Select| {
            div().flex().flex_col().flex_none().gap_1().child(hint(label, window)).child(control)
        };
        scrolling("automatic")
            .child(labeled(
                "Listen to",
                Select::new("caption-source", options, chosen).icon(Icon::AudioLines).on_pick(move |index, _, cx| {
                    let source = sources[index];
                    pick_source.update(cx, |project, cx| {
                        project.caption_source = source;
                        cx.notify();
                    })
                }),
            ))
            .child(labeled(
                "Spoken language",
                Select::new("caption-language", self.captions.languages.clone(), language)
                    .icon(Icon::Languages)
                    .searchable()
                    .on_pick(move |index, _, cx| {
                        pick_language.update(cx, |project, cx| {
                            project.caption_language = Language::ALL[index];
                            cx.notify();
                        })
                    }),
            ))
            .child(
                div().flex().flex_col().flex_none().gap_1().child(hint("Speech model", window)).children(qualities),
            )
            .child(match writing {
                Some(progress) => div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap_1()
                    .child(hint("Writing the captions…", window))
                    .child(progress)
                    .into_any_element(),
                None => Button::new("generate-captions", "Write the captions")
                    .with_icon(Icon::WandSparkles)
                    .full_width()
                    .disabled(nothing)
                    .on_click(on_project(&self.project, move |project, cx| project.auto_captions(quality, cx)))
                    .into_any_element(),
            })
            .children(notes.into_iter().map(|note| hint(note, window).flex_none()))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(11.))
                    .text_color(colors.muted_foreground)
                    .child(icon_view(Icon::Lock, 12., colors.muted_foreground))
                    .child(div().flex_1().child("The sound never leaves this computer")),
            )
            .into_any_element()
    }

    /// One speech model: what it is good for, and whether it is here yet.
    fn quality_row(&self, quality: Quality, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        let on = self.captions.quality == quality;
        let downloading = self.project.read(cx).model_download();
        let about = match quality {
            Quality::Fast => "Quick, for clear speech",
            Quality::Better => "Good for most videos",
            Quality::Best => "Most precise, slowest",
        };
        let state = match downloading {
            Some((current, part)) if current == quality => div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .child(format!("{:.0}%", part * 100.0))
                .child(
                    Button::icon(("cancel-model", quality as usize), Icon::X, "Stop the download")
                        .size(ButtonSize::IconXSmall)
                        .on_click(on_project(&self.project, |project, cx| project.cancel_model_download(cx))),
                )
                .into_any_element(),
            _ if quality.is_downloaded() => icon_view(Icon::CircleCheck, 15., colors.muted_foreground).into_any_element(),
            _ => Button::new(("download-model", quality as usize), format!("{} MB", quality.megabytes()))
                .with_icon(Icon::Download)
                .tooltip("Download it now")
                .size(ButtonSize::XSmall)
                .variant(ButtonVariant::Outline)
                .disabled(downloading.is_some())
                .on_click(on_project(&self.project, move |project, cx| project.download_model(quality, cx)))
                .into_any_element(),
        };
        div()
            .id(("quality", quality as usize))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .rounded(px(8.))
            .border_1()
            .border_color(if on { colors.primary } else { colors.border })
            .when(on, |this| this.bg(colors.primary.opacity(0.08)))
            .when(!on, |this| this.hover(|style| style.bg(colors.muted.opacity(0.6))))
            .cursor_pointer()
            .text_xs()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(heading(quality.label()))
                    .child(crate::components::one_line(about).text_size(px(11.)).text_color(colors.muted_foreground)),
            )
            .child(state)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.captions.quality = quality;
                cx.notify();
            }))
            .into_any_element()
    }

    // --- Styles ---------------------------------------------------------

    fn caption_styles(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.need_drawn(cx);
        let (columns, height) = self.card_size();
        let track = &self.project.read(cx).captions;
        let on = match (track.captions().len(), track.selection_len()) {
            (0, _) => "Add captions first, then pick a look".to_string(),
            (_, 0) => "For all captions; select some to change only those".into(),
            (_, 1) => "For the selected caption".into(),
            (_, many) => format!("For the {many} selected captions"),
        };
        let templates = CaptionTemplate::ALL.map(|template| {
            self.sample_card(Dragged::Template(template), height, false, window, cx).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.project.update(cx, |project, cx| project.apply_template(template, cx))
                }),
            )
        });
        let looks = TextPreset::ALL.map(|preset| {
            self.sample_card(Dragged::Text(preset), height, false, window, cx).on_click(
                cx.listener(move |this, _, _, cx| this.project.update(cx, |project, cx| use_look(project, preset, cx))),
            )
        });
        scrolling("caption-styles")
            .child(hint(on, window))
            .child(heading("Follow the spoken words"))
            .child(tile_grid(columns).gap(px(GAP)).children(templates))
            .child(heading("Still"))
            .child(tile_grid(columns).gap(px(GAP)).children(looks))
            .into_any_element()
    }
}

fn delete(project: &mut Project, id: CaptionId, cx: &mut Context<Project>) {
    project.select_only_item(TextTrack::Captions, id, cx);
    project.delete_selected(cx);
}

/// A plain look for the selected captions, or all when none is selected.
fn use_look(project: &mut Project, preset: TextPreset, cx: &mut Context<Project>) {
    if project.captions.captions().is_empty() {
        project.status = Some("Add captions first, or let OpenCut write them".into());
        return cx.notify();
    }
    project.checkpoint();
    let all = project.captions.selection_len() == 0;
    if all {
        project.captions.select_all();
    }
    project.captions.apply_style(StyleChange::Preset(preset));
    if all {
        project.captions.clear_selection();
    }
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::parse_time;

    #[test]
    fn times_are_read_the_ways_people_write_them() {
        assert_eq!(parse_time("75"), Some(75.0));
        assert_eq!(parse_time(" 1:15.5 "), Some(75.5));
        assert_eq!(parse_time("01:15,500"), Some(75.5));
        assert_eq!(parse_time("1:02:03"), Some(3723.0));
        for wrong in ["", "abc", "1:", "-3", "1:2:3:4", "nan"] {
            assert_eq!(parse_time(wrong), None, "{wrong}");
        }
    }
}
