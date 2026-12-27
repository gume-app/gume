// Release builds on Windows run without a console window behind the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{
    px, size, App, AppContext, Application, Bounds, SharedString, TitlebarOptions, WindowBounds,
    WindowOptions,
};

mod assets;
mod assistant;
mod audio;
// The editing engine, shared with the Android app.
use editor::{
    autocaption, captions, export, history, keyframes, look, paths, project_file, render, video_track,
};
mod components;
mod drag;
mod frames;
#[cfg(all(target_os = "macos", feature = "mac-store"))]
mod mac_store;
mod panels;
mod project;
mod shell;
mod theme;
mod update;
mod window_top;

use shell::Shell;

#[cfg_attr(feature = "assistant-visit", expect(unreachable_code))]
fn main() {
    #[cfg(target_os = "linux")]
    {
        let is_wsl = std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .is_ok_and(|release| release.to_ascii_lowercase().contains("microsoft"));
        let x11_configured =
            std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty());
        let wayland_configured =
            std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty());

        if is_wsl && x11_configured && wayland_configured {
            // GPUI 0.2.2 requires xdg_wm_base v2+, while current WSLg advertises v1 and panics.
            // Safety: this is the first statement in `main`, before GPUI or anything
            // else has spawned a thread. No other thread exists yet, so keep this
            // block first if anything is added above it.
            unsafe {
                std::env::remove_var("WAYLAND_DISPLAY");
            }
        }
    }

    #[cfg(feature = "assistant-visit")]
    return assistant::visit::run();

    #[cfg(all(target_os = "macos", feature = "mac-store"))]
    mac_store::set_up();
    editor::paths::bring_old_data();

    // Files opened from Finder (double-click, "Open with") arrive as URLs,
    // possibly before the window exists; the shell picks them up.
    let (opened_urls, opened_receiver) = flume::unbounded::<String>();
    let application = Application::new().with_assets(assets::Assets);
    application.on_open_urls(move |urls| {
        for url in urls {
            let _ = opened_urls.send(url);
        }
    });
    editor::set_app_version(update::VERSION);
    application.run(move |cx: &mut App| {
        assets::load_fonts(cx);
        shell::bind_keys(cx);
        if cfg!(target_os = "macos") {
            shell::end_like_a_mac_app(cx);
        }
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                // On a Mac the bar moves the window itself: the system would also
                // take a press on one of its buttons for that.
                is_movable: !cfg!(target_os = "macos"),
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::from("Gume")),
                    // On these the editor's own bar is the window's top.
                    appears_transparent: window_top::JOINED,
                    traffic_light_position: Some(window_top::TRAFFIC_LIGHTS),
                }),
                // Matches the Linux menu entry, for its icon and name.
                window_min_size: Some(size(px(960.), px(600.))),
                app_id: Some("io.github.gumeapp.Gume".into()),
                window_bounds: Some(WindowBounds::Maximized(bounds)),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    cx.observe_window_appearance(window, |_, window, _| {
                        window.refresh();
                    })
                    .detach();

                    Shell::new(opened_receiver.clone(), window, cx)
                })
            },
        )
        .expect("failed to open the main window");
    });
}
