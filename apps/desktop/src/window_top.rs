//! The window's top. On a Mac and on Windows the editor's bar takes the place
//! of the system's, with the window's buttons in it. Linux keeps its own, as
//! each desktop draws a different one.

use gpui::{Div, Hsla, Pixels, Point, Window, WindowControlArea, div, point, prelude::*, px, rgb};

use crate::theme::ActiveTheme;

pub(crate) const JOINED: bool = cfg!(any(target_os = "macos", target_os = "windows"));
pub(crate) const HEIGHT: Pixels = px(46.);
/// The Mac's three buttons, in the middle of the bar's height.
pub(crate) const TRAFFIC_LIGHTS: Point<Pixels> = point(px(16.), px(16.));
/// As wide as Windows draws them.
const BUTTON_WIDTH: f32 = 46.;

/// What the bar leaves on the left: the Mac's buttons, which full screen hides.
pub(crate) fn left_room(window: &Window) -> Pixels {
    if cfg!(target_os = "macos") && !window.is_fullscreen() { px(84.) } else { px(8.) }
}

/// What it leaves on the right: the buttons of Windows.
pub(crate) fn right_room(window: &Window) -> Pixels {
    if has_buttons(window) { px(3. * BUTTON_WIDTH) } else { px(0.) }
}

fn has_buttons(window: &Window) -> bool {
    cfg!(target_os = "windows") && !window.is_fullscreen()
}

/// The empty part of the bar: dragging it moves the window, and two clicks do
/// what they do on any other.
pub(crate) fn handle() -> Div {
    let bar = div();
    #[cfg(target_os = "windows")]
    // Over the shell, which would take the click for the keyboard's focus.
    let bar = bar.occlude().window_control_area(WindowControlArea::Drag);
    #[cfg(target_os = "macos")]
    let bar = bar.on_mouse_down(gpui::MouseButton::Left, |event, window, _| {
        if event.click_count == 2 {
            window.titlebar_double_click();
        } else {
            drag_window();
        }
    });
    bar
}

/// The system only moves the window by the height of its own bar, less than ours.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn drag_window() {
    use objc::{class, msg_send, runtime::Object, sel, sel_impl};

    // Safety: on the main thread, where GPUI calls its listeners, and with the
    // press that called this one. Messages to nil do nothing.
    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let event: *mut Object = msg_send![app, currentEvent];
        if event.is_null() {
            return;
        }
        let window: *mut Object = msg_send![event, window];
        let _: () = msg_send![window, performWindowDragWithEvent: event];
    }
}

/// Minimize, maximize and close, where the system leaves them to the app. It
/// still does what they say, and shows its layouts over the second one.
pub(crate) fn buttons(window: &Window) -> Option<Div> {
    has_buttons(window).then(|| {
        let foreground = window.theme().colors.foreground;
        let soft = (foreground.opacity(0.1), foreground.opacity(0.06), foreground);
        let red = (rgb(0xe81123).into(), rgb(0xf1707a).into(), gpui::white());
        let button = |id: &'static str, glyph: &'static str, area, (over, pressed, text): (Hsla, Hsla, Hsla)| {
            div()
                .id(id)
                .occlude()
                .window_control_area(area)
                .flex()
                .items_center()
                .justify_center()
                .w(px(BUTTON_WIDTH))
                .h_full()
                .hover(move |style| style.bg(over).text_color(text))
                .active(move |style| style.bg(pressed).text_color(text))
                .child(glyph)
        };
        let middle = if window.is_maximized() { "\u{e923}" } else { "\u{e922}" };
        div()
            .absolute()
            .top_0()
            .right_0()
            .h(HEIGHT)
            .flex()
            // The system's own drawings, in Windows 10 and 11.
            .font_family("Segoe MDL2 Assets")
            .text_size(px(10.))
            .text_color(foreground)
            .child(button("window-minimize", "\u{e921}", WindowControlArea::Min, soft))
            .child(button("window-maximize", middle, WindowControlArea::Max, soft))
            .child(button("window-close", "\u{e8bb}", WindowControlArea::Close, red))
    })
}
