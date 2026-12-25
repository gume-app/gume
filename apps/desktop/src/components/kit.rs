//! Small shared pieces of the interface: icons, tooltips, menus, switches.

use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Div, ElementId, FontWeight, Hsla, IntoElement,
    MouseButton, Render, SharedString, Stateful, Svg, Window, canvas, deferred, div, prelude::*, px, svg,
};

use crate::assets::Icon;
use crate::theme::ActiveTheme;

pub(crate) fn icon_view(icon: Icon, size: f32, color: Hsla) -> Svg {
    svg().path(icon.path()).size(px(size)).flex_none().text_color(color)
}

pub(crate) struct Tooltip {
    text: SharedString,
    keys: Option<SharedString>,
}

impl Tooltip {
    pub(crate) fn view(text: SharedString, keys: Option<SharedString>, cx: &mut App) -> AnyView {
        cx.new(|_| Self { text, keys }).into()
    }
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = *window.theme();
        let colors = theme.colors;
        // Not over a menu that opened meanwhile.
        if window.context_stack().iter().any(|context| context.contains(super::POPOVER_CONTEXT)) {
            return div();
        }
        div()
            .font_family(crate::assets::FONT)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(theme.radius)
            .border_1()
            .border_color(colors.border)
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .text_xs()
            .shadow_md()
            .child(self.text.clone())
            .when_some(self.keys.clone(), |this, keys| {
                this.child(div().text_color(colors.muted_foreground).child(keys))
            })
    }
}

/// A panel's surface.
pub(crate) fn card(window: &Window) -> Div {
    let colors = window.theme().colors;
    div().size_full().overflow_hidden().rounded(px(8.)).bg(colors.card).text_color(colors.card_foreground)
}

/// What an empty list says: what goes here and how to put it there.
pub(crate) fn empty_state(icon: Icon, title: &'static str, hint: &'static str, window: &Window) -> Div {
    let colors = window.theme().colors;
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .p_6()
        .text_center()
        .child(icon_view(icon, 28., colors.muted_foreground.opacity(0.7)))
        .child(div().mt_2().text_sm().font_weight(FontWeight::MEDIUM).child(title))
        .child(div().text_xs().text_color(colors.muted_foreground).child(hint))
}

type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Two to five choices side by side, one of them on.
pub(crate) fn segmented(
    id: &'static str,
    labels: &[SharedString],
    selected: Option<usize>,
    window: &Window,
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let theme = *window.theme();
    let colors = theme.colors;
    let pick: Pick = Rc::new(pick);
    div().flex().w_full().p(px(2.)).gap(px(2.)).rounded(theme.radius).bg(colors.background).children(
        labels.iter().enumerate().map(|(index, label)| {
            let pick = pick.clone();
            let on = selected == Some(index);
            div()
                .id((id, index))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .h(px(24.))
                .px_1()
                .rounded(px(4.))
                .text_xs()
                .cursor_pointer()
                .when(on, |this| this.bg(colors.accent).font_weight(FontWeight::MEDIUM))
                .when(!on, |this| {
                    this.text_color(colors.muted_foreground).hover(|style| style.text_color(colors.foreground))
                })
                .child(label.clone())
                .on_click(move |_, window, cx| pick(index, window, cx))
        }),
    )
}

/// An on/off switch.
pub(crate) fn switch(
    id: impl Into<ElementId>,
    on: bool,
    window: &Window,
    toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let colors = window.theme().colors;
    div()
        .id(id)
        .flex_none()
        .w(px(30.))
        .h(px(18.))
        .p(px(2.))
        .flex()
        .rounded_full()
        .cursor_pointer()
        .bg(if on { colors.primary } else { colors.input })
        .when(on, |this| this.justify_end())
        .child(div().size(px(14.)).rounded_full().bg(gpui::white()))
        .on_click(move |_, window, cx| toggle(!on, window, cx))
}

/// A dropdown's surface; place it inside a `relative()` parent.
pub(crate) fn menu(window: &Window) -> Div {
    let theme = *window.theme();
    let colors = theme.colors;
    div()
        .absolute()
        .occlude()
        .flex()
        .flex_col()
        .p_1()
        .rounded(px(8.))
        .border_1()
        .border_color(colors.border)
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .shadow_lg()
}

pub(crate) fn menu_item(
    id: impl Into<ElementId>,
    icon: Option<Icon>,
    label: impl Into<SharedString>,
    keys: Option<SharedString>,
    window: &Window,
) -> Stateful<Div> {
    let colors = window.theme().colors;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .h(px(30.))
        .px_2()
        .rounded(px(5.))
        .text_xs()
        .cursor_pointer()
        .hover(|style| style.bg(colors.accent))
        .child(match icon {
            Some(icon) => icon_view(icon, 14., colors.muted_foreground).into_any_element(),
            None => div().w(px(14.)).into_any_element(),
        })
        .child(one_line(label).flex_1())
        .when_some(keys, |this, keys| this.child(div().text_color(colors.muted_foreground).child(keys)))
}

pub(crate) fn menu_line(window: &Window) -> Div {
    div().h(px(1.)).my_1().bg(window.theme().colors.border)
}

/// Text that ends in "…" when there is no room for all of it. GPUI's
/// `truncate` can't be used: inside flex boxes it is measured several times,
/// each one spoiling the font of what comes after the cut.
pub(crate) fn one_line(text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    let text = if text.contains('\n') { text.replace('\n', " ").into() } else { text };
    let shown = text.clone();
    div().relative().min_w_0().overflow_hidden().whitespace_nowrap().child(div().invisible().child(text)).child(
        canvas(
            // Not while painting: popovers have lost their font by then.
            move |bounds, window, cx| {
                let style = window.text_style();
                let rem = window.rem_size();
                let size = style.font_size.to_pixels(rem);
                let system = window.text_system().clone();
                let mut runs = vec![style.to_run(shown.len())];
                let mut line = system.shape_line(shown.clone(), size, &runs, None);
                if line.width > bounds.size.width + px(1.) {
                    let mut wrapper = cx.text_system().line_wrapper(style.font(), size);
                    let cut = wrapper.truncate_line(shown, bounds.size.width, "…", &mut runs);
                    line = system.shape_line(cut, size, &runs, None);
                }
                (line, style.line_height.to_pixels(size.into(), rem))
            },
            |bounds, (line, height), window, cx| {
                let _ = line.paint(bounds.origin, height, window, cx);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

/// How far along something is, 0 to 1, over the width there is.
pub(crate) fn progress_bar(part: f32, window: &Window) -> Div {
    let colors = window.theme().colors;
    div().flex_1().h(px(6.)).rounded_full().overflow_hidden().bg(colors.input).child(
        div().h_full().rounded_full().bg(colors.primary).w(gpui::relative(part.clamp(0.0, 1.0))),
    )
}

/// A setting that is on or off: its name, and a switch at the right.
pub(crate) fn switch_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    window: &Window,
    toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .w_full()
        .h(px(24.))
        .text_xs()
        .child(div().text_color(window.theme().colors.muted_foreground).child(label.into()))
        .child(switch(id, on, window, toggle))
}

/// A window over the app; `close` runs on a click outside it. Drawn last
/// of all, so any panel can open one, but dropdowns and color pickers (and
/// anything else `deferred`) can't be inside it.
pub(crate) fn modal(
    id: &'static str,
    width: f32,
    title: impl Into<SharedString>,
    content: impl IntoElement,
    window: &Window,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    deferred(dialog(id, width, 0., title, content, window, close)).with_priority(2).into_any_element()
}

/// `modal` for the window itself, as its last child: dropdowns work in it.
///
/// `room` is how much taller it may get, so that it grows downwards without
/// moving.
pub(crate) fn dialog(
    id: &'static str,
    width: f32,
    room: f32,
    title: impl Into<SharedString>,
    content: impl IntoElement,
    window: &Window,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let colors = window.theme().colors;
    let close = Rc::new(close);
    let outside = close.clone();
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::black().opacity(0.55))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| outside(window, cx))
        .child(
            div()
                .id("modal-card")
                .flex()
                .flex_col()
                .gap_4()
                .w(px(width))
                .mb(px(room))
                .max_h(window.viewport_size().height - px(48.))
                .overflow_y_scroll()
                .p_5()
                .rounded(px(12.))
                .border_1()
                .border_color(colors.border)
                .bg(colors.popover)
                .text_color(colors.popover_foreground)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title.into()))
                        .child(
                            super::Button::icon("modal-close", Icon::X, "Close")
                                .on_click(move |_, window, cx| close(window, cx)),
                        ),
                )
                .child(content),
        )
        .into_any_element()
}
