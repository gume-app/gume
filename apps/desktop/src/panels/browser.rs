//! Left panel: everything that can be put into the edit, a tab per kind.

mod captions;
mod cards;
mod media;
mod samples;
mod sounds;

use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, FocusHandle, FontWeight, ListAlignment, ListState, PathPromptOptions, Pixels,
    Point, SharedString, Subscription, Window, canvas, div, prelude::*, px,
};
use std::path::PathBuf;

use crate::assets::Icon;
use crate::components::{
    Button, ButtonSize, ButtonVariant, ContextMenu, ContextMenuItem, FieldDone, TextChanged, TextInput, Tooltip, card,
    icon_view,
};
use crate::project::{BrowserTab, Project};
use crate::theme::ActiveTheme;

const TABS: [(BrowserTab, Icon, &str); 8] = [
    (BrowserTab::Media, Icon::Clapperboard, "Media"),
    (BrowserTab::Audio, Icon::Music, "Audio"),
    (BrowserTab::Text, Icon::Type, "Text"),
    (BrowserTab::Shapes, Icon::Shapes, "Shapes"),
    (BrowserTab::Captions, Icon::Captions, "Captions"),
    (BrowserTab::Effects, Icon::Sparkles, "Effects"),
    (BrowserTab::Filters, Icon::Palette, "Filters"),
    (BrowserTab::Transitions, Icon::Blend, "Transitions"),
];

/// Around the contents of a tab.
const PADDING: f32 = 12.;
const GAP: f32 = 8.;

pub(crate) struct Browser {
    project: Entity<Project>,
    /// The library's shortcuts act while this panel has the keyboard: it
    /// was the last thing clicked.
    focus: FocusHandle,
    samples: samples::Samples,
    /// What a right click or a menu button shows.
    menu: Entity<ContextMenu>,
    /// Changes of the menu still to come until it is closed; its button
    /// shows no tooltip over it meanwhile.
    menu_changes: u8,
    /// As last drawn, to fit the cards in.
    width: f32,
    /// Finds media and sounds by name.
    search: Entity<TextInput>,
    media: media::MediaView,
    sounds: sounds::SoundView,
    captions: captions::CaptionView,
    /// The project's, as last seen: ids mean something else in the next.
    generation: u64,
    _subscriptions: Vec<Subscription>,
}

/// A name or a caption being typed over in its place.
struct Edit<T> {
    what: T,
    input: Entity<TextInput>,
    _subscriptions: [Subscription; 2],
}

impl Browser {
    pub(crate) fn new(project: Entity<Project>, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let search = cx.new(|cx| TextInput::new("Search", cx).bare());
        let mut subscriptions = vec![
            cx.observe(&project, |this, _, cx| {
                this.follow_project(cx);
                cx.notify();
            }),
            Self::search_field(&search, cx),
        ];
        let menu = cx.new(|_| ContextMenu::new([]).back_to(focus.clone()));
        subscriptions.push(cx.observe(&menu, |this, _, cx| {
            this.menu_changes = this.menu_changes.saturating_sub(1);
            cx.notify();
        }));
        let captions = captions::CaptionView::new(cx);
        subscriptions.extend(captions.fields().map(|field| Self::search_field(field, cx)));
        Self {
            project,
            focus,
            samples: Default::default(),
            menu,
            menu_changes: 0,
            width: 0.,
            search,
            media: Default::default(),
            sounds: Default::default(),
            captions,
            generation: 0,
            _subscriptions: subscriptions,
        }
    }

    /// Redraws as a field changes; Escape empties it.
    fn search_field(field: &Entity<TextInput>, cx: &mut Context<Self>) -> Subscription {
        cx.observe(field, |this, _, cx| {
            this.forget_hidden(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe(field, |_, field, done: &FieldDone, cx| {
            if !done.keep {
                field.update(cx, |field, cx| field.set_content("", cx));
            }
        })
    }

    fn follow_project(&mut self, cx: &mut Context<Self>) {
        let generation = self.project.read(cx).generation();
        if std::mem::replace(&mut self.generation, generation) != generation {
            self.media.renaming = None;
            self.captions.editing = None;
        }
        self.forget_hidden(cx);
        self.follow_sound(cx);
        self.follow_playhead(cx);
    }

    fn say(&self, status: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.project.update(cx, |project, cx| {
            project.status = Some(status.into());
            cx.notify();
        });
    }

    /// Lets the person pick files or a folder, then hands them to `then`,
    /// unless another project was opened meanwhile.
    fn pick(
        &mut self,
        prompt: &'static str,
        options: Pick,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Context<Self>) + 'static,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: options != Pick::Folder,
            directories: options == Pick::Folder,
            multiple: options == Pick::Files,
            prompt: Some(prompt.into()),
        });
        let generation = self.project.read(cx).generation();
        cx.spawn(async move |this, cx| {
            let paths = paths.await;
            let _ = this.update(cx, |this, cx| match paths {
                _ if this.project.read(cx).generation() != generation => {}
                Ok(Ok(Some(paths))) if !paths.is_empty() => then(this, paths, cx),
                Ok(Err(error)) => {
                    this.say(format!("No file dialog here ({error}): drop files on the window instead"), cx)
                }
                _ => {}
            });
        })
        .detach();
    }

    fn show_menu(&mut self, items: Vec<ContextMenuItem>, position: Point<Pixels>, cx: &mut Context<Self>) {
        // It opens, and later closes.
        self.menu_changes = 2;
        self.menu.update(cx, |menu, cx| menu.show(items, position, cx));
    }

    /// A button that opens a menu.
    fn menu_button(
        &self,
        id: &'static str,
        icon: Icon,
        name: &'static str,
        cx: &Context<Self>,
        items: fn(&Self, &mut Context<Self>) -> Vec<ContextMenuItem>,
    ) -> Button {
        let button = Button::new(id, "").with_icon(icon).variant(ButtonVariant::Ghost).size(ButtonSize::IconSmall);
        let button = if self.menu_changes == 0 { button.tooltip(name) } else { button };
        button.on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            let items = items(this, cx);
            this.show_menu(items, event.position(), cx);
        }))
    }

    /// A menu entry that acts on this panel.
    fn entry(
        label: impl Into<SharedString>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> ContextMenuItem {
        let this = cx.entity();
        ContextMenuItem::entry(label)
            .on_select(move |window, cx| this.update(cx, |this, cx| action(this, window, cx)))
    }

    /// A field with `text` in the place of what it names. `done` gets the
    /// new text, on Enter and when the keyboard goes elsewhere.
    fn edit_in_place<T: Clone + PartialEq + 'static>(
        what: T,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        slot: fn(&mut Self) -> &mut Option<Edit<T>>,
        done: fn(&mut Self, T, String, &mut Context<Self>),
    ) -> Edit<T> {
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx).bare();
            // Enter would take away the line breaks of one that has them.
            if text.contains('\n') {
                input = input.lines(2);
            }
            input.set_content(text.to_string(), cx);
            input.select_everything(cx);
            input
        });
        let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
        window.focus(&focus);
        let (escaped, left) = (what.clone(), what.clone());
        let finish = move |this: &mut Self, what: &T, keep: bool, cx: &mut Context<Self>| {
            let Some(edit) = slot(this).take_if(|edit| edit.what == *what) else {
                return;
            };
            if keep {
                let text = edit.input.read(cx).content().to_string();
                done(this, edit.what, text, cx);
            }
            cx.notify();
        };
        let subscriptions = [
            cx.subscribe(&input, move |this, _, event: &FieldDone, cx| finish(this, &escaped, event.keep, cx)),
            cx.on_blur(&focus, window, move |this, _, cx| finish(this, &left, true, cx)),
        ];
        Edit { what, input, _subscriptions: subscriptions }
    }

    // --- Shared pieces --------------------------------------------------

    /// How many cards of at least `least` pixels fit side by side, and how
    /// wide that makes them.
    fn columns(&self, least: f32) -> (u16, f32) {
        let room = (self.width - 2. * PADDING).max(least);
        let columns = ((room + GAP) / (least + GAP)).floor().max(2.);
        (columns as u16, (room + GAP) / columns - GAP)
    }

    fn tab_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let theme = *window.theme();
        let colors = theme.colors;
        let open = self.project.read(cx).ui.browser_tab;
        // Names when they all fit; the tooltips say them otherwise.
        let named = self.width >= 340.;
        let small = self.width < 400.;
        div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .px(px(if small { 4. } else { 8. }))
            .py_1p5()
            .border_b_1()
            .border_color(colors.border)
            .children(TABS.map(|(tab, icon, name)| {
                let on = tab == open;
                div()
                    .id(name)
                    .flex()
                    .flex_col()
                    .flex_auto()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .h(px(if named { 44. } else { 32. }))
                    .px(px(if small { 1. } else { 3. }))
                    .rounded(theme.radius)
                    .text_size(px(if small { 10. } else { 11. }))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_color(if on { colors.foreground } else { colors.muted_foreground })
                    .when(on, |this| this.bg(colors.accent.opacity(0.7)).font_weight(FontWeight::MEDIUM))
                    .when(!on, |this| this.hover(|style| style.bg(colors.muted.opacity(0.6))))
                    .child(icon_view(icon, 17., if on { colors.primary } else { colors.muted_foreground }))
                    .map(|this| {
                        if named {
                            this.child(name)
                        } else {
                            this.tooltip(move |_, cx| Tooltip::view(name.into(), None, cx))
                        }
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.project.update(cx, |project, cx| project.open_browser(tab, cx))
                    }))
            }))
    }
}

/// What a file dialog offers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    File,
    Files,
    Folder,
}

/// The part of a tab that scrolls.
fn scrolling(id: &'static str) -> gpui::Stateful<Div> {
    div().id(id).flex().flex_col().flex_1().min_h_0().gap_3().p(px(PADDING)).overflow_y_scroll()
}

/// A few words over a group of cards.
fn heading(text: impl Into<SharedString>) -> Div {
    div().text_xs().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

fn hint(text: impl Into<SharedString>, window: &Window) -> Div {
    div().text_xs().text_color(window.theme().colors.muted_foreground).child(text.into())
}

/// A box with an icon around a bare field, and a button that empties it.
fn field_box(id: &'static str, icon: Icon, field: &Entity<TextInput>, window: &Window, cx: &gpui::App) -> Div {
    let theme = *window.theme();
    let colors = theme.colors;
    let focused = gpui::Focusable::focus_handle(field.read(cx), cx).is_focused(window);
    let filled = !field.read(cx).content().is_empty();
    let emptied = field.clone();
    div()
        .flex()
        .flex_1()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .h(px(28.))
        .pl_2()
        .pr(px(2.))
        .rounded(theme.radius)
        .border_1()
        .border_color(if focused { colors.ring } else { colors.border })
        .bg(colors.background)
        .text_xs()
        .child(icon_view(icon, 13., colors.muted_foreground))
        .child(div().flex_1().min_w_0().child(field.clone()))
        .when(filled, |this| {
            this.child(
                Button::icon(id, Icon::X, "Clear").size(ButtonSize::IconXSmall).on_click(move |_, _, cx| {
                    emptied.update(cx, |field, cx| {
                        field.set_content("", cx);
                        cx.emit(TextChanged("".into()));
                    })
                }),
            )
        })
}

/// Minutes and seconds, for a card.
fn short_time(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    match total / 3600 {
        0 => format!("{}:{:02}", total / 60, total % 60),
        hours => format!("{hours}:{:02}:{:02}", total / 60 % 60, total % 60),
    }
}

fn new_rows() -> ListState {
    ListState::new(0, ListAlignment::Top, px(300.))
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.project.read(cx).ui.browser_tab;
        let content: AnyElement = match open {
            BrowserTab::Media => self.media_tab(window, cx),
            BrowserTab::Audio => self.sounds_tab(window, cx),
            BrowserTab::Text => self.texts_tab(window, cx),
            BrowserTab::Shapes => self.shapes_tab(window, cx),
            BrowserTab::Captions => self.captions_tab(window, cx),
            BrowserTab::Effects => self.effects_tab(window, cx),
            BrowserTab::Filters => self.filters_tab(window, cx),
            BrowserTab::Transitions => self.transitions_tab(window, cx),
        };
        let this = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width);
                let _ = this.update(cx, |this, cx| {
                    if (this.width - width).abs() > 0.5 {
                        this.width = width;
                        // This frame is under way: draw the next one.
                        let this = cx.entity();
                        cx.defer(move |cx| this.update(cx, |_, cx| cx.notify()));
                    }
                });
            },
            |_, _, _, _| {},
        );
        card(window)
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .child(measure.absolute().size_full())
            .child(self.tab_bar(window, cx))
            .child(content)
            .child(self.menu.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::short_time;

    #[test]
    fn lengths_are_short_to_read() {
        assert_eq!([0.4, 12.0, 75.6, 3725.0].map(short_time), ["0:00", "0:12", "1:16", "1:02:05"]);
    }
}
