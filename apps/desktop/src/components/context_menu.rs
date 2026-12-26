use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, Entity, FocusHandle, IntoElement, KeyDownEvent, MouseButton, Pixels, Point, Render,
    SharedString, Window, anchored, deferred, div, prelude::*, px,
};

use super::{POPOVER_CONTEXT, icon_view, leave_field};
use crate::assets::Icon;
use crate::theme::ActiveTheme;

type SelectHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ContextMenuItemVariant {
    #[default]
    Default,
    Destructive,
}
pub(crate) enum ContextMenuItem {
    Entry {
        label: SharedString,
        icon: Option<Icon>,
        shortcut: Option<SharedString>,
        checked: Option<bool>,
        disabled: bool,
        variant: ContextMenuItemVariant,
        on_select: SelectHandler,
    },
    Label(SharedString),
    Separator,
}

impl ContextMenuItem {
    pub(crate) fn entry(label: impl Into<SharedString>) -> Self {
        Self::Entry {
            label: label.into(),
            icon: None,
            shortcut: None,
            checked: None,
            disabled: false,
            variant: ContextMenuItemVariant::Default,
            on_select: Rc::new(|_, _| {}),
        }
    }

    pub(crate) fn label(label: impl Into<SharedString>) -> Self {
        Self::Label(label.into())
    }

    pub(crate) fn separator() -> Self {
        Self::Separator
    }

    pub(crate) fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        if let Self::Entry {
            shortcut: item_shortcut,
            ..
        } = &mut self
        {
            *item_shortcut = Some(shortcut.into());
        }
        self
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        if let Self::Entry { icon: item_icon, .. } = &mut self {
            *item_icon = Some(icon);
        }
        self
    }

    pub(crate) fn checked(mut self, checked: bool) -> Self {
        if let Self::Entry {
            checked: item_checked,
            ..
        } = &mut self
        {
            *item_checked = Some(checked);
        }
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        if let Self::Entry {
            disabled: item_disabled,
            ..
        } = &mut self
        {
            *item_disabled = disabled;
        }
        self
    }

    pub(crate) fn variant(mut self, variant: ContextMenuItemVariant) -> Self {
        if let Self::Entry {
            variant: item_variant,
            ..
        } = &mut self
        {
            *item_variant = variant;
        }
        self
    }

    pub(crate) fn on_select(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        if let Self::Entry {
            on_select: item_handler,
            ..
        } = &mut self
        {
            *item_handler = Rc::new(handler);
        }
        self
    }
}

pub(crate) struct ContextMenu {
    items: Vec<ContextMenuItem>,
    position: Option<Point<Pixels>>,
    /// Has the keyboard while open, for Escape.
    focus: Option<FocusHandle>,
    /// Who gets the keyboard back; the window, unless said otherwise.
    home: Option<FocusHandle>,
}

impl ContextMenu {
    pub(crate) fn new(items: impl IntoIterator<Item = ContextMenuItem>) -> Self {
        Self {
            items: items.into_iter().collect(),
            position: None,
            focus: None,
            home: None,
        }
    }

    /// Gives the keyboard to `home` when it closes.
    pub(crate) fn back_to(mut self, home: FocusHandle) -> Self {
        self.home = Some(home);
        self
    }

    /// Opens with these entries at a place in the window, for menus made for
    /// what was clicked: keep one `ContextMenu` per panel, drawn as its
    /// child.
    pub(crate) fn show(
        &mut self,
        items: impl IntoIterator<Item = ContextMenuItem>,
        position: Point<Pixels>,
        cx: &mut gpui::Context<Self>,
    ) {
        self.items = items.into_iter().collect();
        self.open(position, cx);
    }

    fn open(&mut self, position: Point<Pixels>, cx: &mut gpui::Context<Self>) {
        self.position = Some(position);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.position = None;
        if self.focus.take().is_some_and(|focus| focus.is_focused(window)) {
            match &self.home {
                Some(home) => window.focus(home),
                None => leave_field(window, cx),
            }
        }
        cx.notify();
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(ContextMenuItem::Entry {
            disabled,
            on_select,
            ..
        }) = self.items.get(index)
        else {
            return;
        };
        if *disabled {
            return;
        }

        let on_select = Rc::clone(on_select);
        self.close(window, cx);
        on_select(window, cx);
    }
}

impl Render for ContextMenu {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let Some(position) = self.position else {
            return div().into_any_element();
        };

        let focus = self.focus.get_or_insert_with(|| {
            let focus = cx.focus_handle();
            let taken = focus.clone();
            window.defer(cx, move |window, _| window.focus(&taken));
            focus
        });
        let focus = focus.clone();
        let theme = window.theme();
        let colors = theme.colors;
        // Room before the words only if something is drawn there.
        let marked = self.items.iter().any(|item| {
            matches!(item, ContextMenuItem::Entry { icon, checked, .. } if icon.is_some() || checked.is_some())
        });
        let items = self
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| -> AnyElement {
                match item {
                    ContextMenuItem::Entry {
                        label,
                        icon,
                        shortcut,
                        checked,
                        disabled,
                        variant,
                        ..
                    } => {
                        let foreground = if *variant == ContextMenuItemVariant::Destructive {
                            colors.destructive
                        } else {
                            colors.popover_foreground
                        };
                        let hover = if *variant == ContextMenuItemVariant::Destructive {
                            colors.destructive.opacity(0.1)
                        } else {
                            colors.accent
                        };

                        div()
                            .id(("context-menu-item", index))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_h(px(28.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .text_xs()
                            .text_color(foreground)
                            .when(*disabled, |this| this.opacity(0.5).cursor_not_allowed())
                            .when(!*disabled, |this| {
                                this.cursor_default()
                                    .hover(move |style| style.bg(hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.activate(index, window, cx);
                                        cx.stop_propagation();
                                    }))
                            })
                            .when(marked, |this| {
                                let soft = if *variant == ContextMenuItemVariant::Destructive {
                                    foreground
                                } else {
                                    colors.muted_foreground
                                };
                                this.child(
                                    div().flex_none().size(px(14.0)).children(match (*checked, *icon) {
                                        (Some(true), _) => Some(icon_view(Icon::Check, 14., colors.primary)),
                                        (_, Some(icon)) => Some(icon_view(icon, 14., soft)),
                                        _ => None,
                                    }),
                                )
                            })
                            .child(div().flex_1().child(label.clone()))
                            .when_some(shortcut.clone(), |this, shortcut| {
                                this.child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(colors.muted_foreground)
                                        .child(shortcut),
                                )
                            })
                            .into_any_element()
                    }
                    ContextMenuItem::Label(label) => div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(label.clone())
                        .into_any_element(),
                    ContextMenuItem::Separator => div()
                        .h(px(1.0))
                        .mx(px(-4.0))
                        .my(px(4.0))
                        .bg(colors.border.opacity(0.5))
                        .into_any_element(),
                }
            })
            .collect::<Vec<_>>();

        deferred(
            anchored()
                .position(position)
                .snap_to_window_with_margin(px(8.0))
                .child(
                    div()
                        .id("context-menu-content")
                        .occlude()
                        .min_w(px(160.0))
                        .max_h(window.viewport_size().height - px(16.0))
                        .overflow_y_scroll()
                        .p(px(4.0))
                        .rounded(theme.radius)
                        .bg(colors.popover)
                        .text_color(colors.popover_foreground)
                        .border_1()
                        .border_color(colors.foreground.opacity(0.1))
                        .shadow_md()
                        .key_context(POPOVER_CONTEXT)
                        .track_focus(&focus)
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            if event.keystroke.key == "escape" {
                                this.close(window, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close(window, cx)))
                        .children(items),
                ),
        )
        .with_priority(1)
        .into_any_element()
    }
}

pub(crate) fn context_menu_trigger(
    id: impl Into<ElementId>,
    child: impl IntoElement,
    menu: Entity<ContextMenu>,
) -> impl IntoElement {
    div().id(id).size_full().child(child).on_mouse_down(
        MouseButton::Right,
        move |event, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            menu.update(cx, |menu, cx| menu.open(event.position, cx));
        },
    )
}
