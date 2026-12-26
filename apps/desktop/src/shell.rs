use std::path::PathBuf;

use gpui::{
    App, Context, Entity, FocusHandle, FontWeight, KeyBinding, KeyDownEvent, Menu, MenuItem,
    PathPromptOptions, PromptLevel, SharedString, Window, actions, deferred, div, prelude::*, px,
};

use crate::assets::{FONT, Icon};
use crate::assistant::Link;
use crate::captions::Edge;
use crate::components::{
    Button, ButtonSize, ButtonVariant, FIELD_CONTEXT, KeyboardHome, Orientation, POPOVER_CONTEXT,
    ResizablePanelGroup, dialog, icon_view, menu, menu_item, menu_line, one_line, segmented,
};
use crate::panels::{Browser, Inspector, Preview, Timeline};
use crate::project::{PreviewTool, Project};
use crate::theme::{ActiveTheme, ThemeChoice};
use crate::window_top;

mod assistant;
mod export_dialog;
mod licences;
mod recorder;

actions!(
    gume,
    [
        SelectAll, SplitClip, SplitAll, Undo, Redo, NewProject, OpenProject, SaveProject, SaveProjectAs, Copy,
        Cut, Paste, Duplicate, DetachAudio, ExportVideo, OpenPrivacy, Quit
    ]
);

const KEY_CONTEXT: &str = "Shell";

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("secondary-a", SelectAll, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-b", SplitClip, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-shift-b", SplitAll, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-z", Undo, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-shift-z", Redo, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-y", Redo, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-n", NewProject, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-o", OpenProject, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-s", SaveProject, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-shift-s", SaveProjectAs, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-c", Copy, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-x", Cut, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-v", Paste, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-d", Duplicate, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-shift-d", DetachAudio, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-e", ExportVideo, Some(KEY_CONTEXT)),
    ]);
    crate::components::bind_text_input_keys(cx);
}

/// What a Mac leaves to the app and other systems do by themselves: ⌘Q, with
/// its menu, and ending with the only window. Without it the app would go on
/// with nothing to show, and opening it again would bring nothing back.
pub(crate) fn end_like_a_mac_app(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    let mut items = vec![MenuItem::action("Quit Gume", Quit)];
    if cfg!(feature = "mac-store") {
        // The store wants the policy within reach inside the app.
        cx.on_action(|_: &OpenPrivacy, cx| cx.open_url("https://gume-app.github.io/gume/privacidade-ios.html"));
        items.splice(0..0, [MenuItem::action("Privacy Policy", OpenPrivacy), MenuItem::separator()]);
    }
    cx.set_menus(vec![Menu { name: "Gume".into(), items }]);
    cx.on_window_closed(|cx| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

/// The keyboard shortcuts, as listed by the ? button.
fn shortcuts() -> [(&'static str, Vec<(String, &'static str)>); 5] {
    let with = |key: &str| with_command(key).to_string();
    let plain = |key: &str| key.to_string();
    let undo = if cfg!(target_os = "macos") { "Undo" } else { "Undo (Ctrl+Y: redo)" };
    [
        (
            "Playback",
            vec![
                (plain("Space"), "Play or pause"),
                (plain("J  K  L"), "Play back, pause, play on; again: faster"),
                (plain("Left / Right"), "Previous or next frame"),
                (plain("Shift+Left / Right"), "Back or on one second"),
                (plain("Up / Down"), "Previous or next cut"),
                (plain("Home / End"), "Start or end"),
                (plain("F"), "Full screen"),
                (plain("I  O"), "Mark the start or end to export"),
                (plain("X"), "Clear the marks"),
            ],
        ),
        (
            "Editing",
            vec![
                (format!("S  {}", with("B")), "Split at the playhead"),
                (with("Shift+B"), "Split every track"),
                (plain("Q  W"), "Trim the start or end to the playhead"),
                (plain("Delete"), "Delete the selection"),
                (with("C / X / V"), "Copy, cut, paste"),
                (with("D"), "Duplicate"),
                (plain("Alt+Left / Right"), "Move the selection one frame"),
                (with("Arrows"), "Move the selection in the picture; Shift: further"),
                (plain("Shift+F"), "Freeze the picture"),
                (with("Shift+D"), "Detach a video's audio"),
                (plain("M"), "Mark the beats of the music"),
                (plain("R"), "Record a voice-over"),
            ],
        ),
        (
            "Timeline",
            vec![
                (with("A"), "Select everything"),
                (plain("Esc"), "Select nothing"),
                (plain("+  -"), "Zoom in or out"),
                (plain("Shift+Z"), "Show the whole timeline"),
                (plain("N"), "Snapping on or off"),
            ],
        ),
        (
            "Media library, once clicked",
            vec![
                (with("A"), "Select everything"),
                (format!("Shift, {}", with("Click")), "Select several"),
                (plain("Delete"), "Remove from the library"),
                (plain("F2"), "Rename"),
            ],
        ),
        (
            "Project",
            vec![
                (with("Z"), undo),
                (with("Shift+Z"), "Redo"),
                (with("S"), "Save"),
                (with("Shift+S"), "Save as"),
                (with("O / N"), "Open or new project"),
                (with("E"), "Export"),
                (plain("?"), "This list"),
            ],
        ),
    ]
}

// Panels are entities created once in `new`, not via `cx.new` inline in
// `render`, so each keeps its own state across renders instead of being
// torn down and rebuilt on every frame. They all share one project.
pub(crate) struct Shell {
    focus_handle: FocusHandle,
    project: Entity<Project>,
    /// Every panel, with the dividers between them.
    workspace: Entity<ResizablePanelGroup>,
    /// Also in the workspace; alone in full screen.
    preview: Entity<Preview>,
    /// Also in the workspace; it has shortcuts of its own.
    browser: Entity<Browser>,
    /// The project menu, behind the logo, is open.
    menu_open: bool,
    /// The start screen: new, open, recent projects.
    home_open: bool,
    /// The project's generation when last seen: a new one leaves the start
    /// screen.
    generation: u64,
    /// The last message shown at the bottom, and when it leaves.
    toast: Option<SharedString>,
    toasts: usize,
    /// The shortcuts list is open.
    shortcuts_open: bool,
    /// So is the list of licences.
    licences_open: bool,
    /// And the window to connect an assistant.
    assistant_open: bool,
    link: Entity<Link>,
    /// The update banner was dismissed for this run.
    update_dismissed: bool,
}

fn is_project(path: &std::path::Path) -> bool {
    crate::project_file::is_project(path)
}

/// `file:///Users/a%20b/x.gume` → the path.
pub(crate) fn path_from_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        // `get`: what follows may be inside a letter.
        let code = rest.get(index + 1..index + 3).filter(|_| bytes[index] == b'%');
        if let Some(byte) = code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            decoded.push(byte);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    let path = String::from_utf8(decoded).ok()?;
    // Windows URLs look like file:///C:/...
    let path = if path.len() > 3 && path.as_bytes()[2] == b':' { &path[1..] } else { &path };
    Some(PathBuf::from(path))
}

/// Whether a field or an open list has the keyboard.
fn is_typing(window: &Window) -> bool {
    let typing = |context: &gpui::KeyContext| context.contains(FIELD_CONTEXT) || context.contains(POPOVER_CONTEXT);
    window.context_stack().iter().any(typing)
}

fn project_label(path: &std::path::Path) -> String {
    path.file_stem().map_or(path.display().to_string(), |stem| stem.to_string_lossy().into_owned())
}

/// "Ctrl+S", or "⌘S" on a Mac.
pub(crate) fn with_command(key: &str) -> SharedString {
    if cfg!(target_os = "macos") {
        format!("⌘{}", key.replace("Shift+", "⇧")).into()
    } else {
        format!("Ctrl+{key}").into()
    }
}

impl Shell {
    pub(crate) fn new(
        opened_urls: flume::Receiver<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Files passed on the command line (or by "Open with" on Windows):
        // a project opens; media are imported.
        let paths: Vec<PathBuf> = std::env::args_os()
            .skip(1)
            // The project remembers them, and may be opened from elsewhere.
            .map(|path| std::path::absolute(&path).unwrap_or(path.into()))
            .collect();
        let (projects, media): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|path| is_project(path));
        let started_with_files = !projects.is_empty() || !media.is_empty();
        let project = cx.new(|cx| {
            let mut project = Project::new();
            project.start_background_tasks(cx);
            if let Some(path) = projects.into_iter().next() {
                project.open_file(path, cx);
            }
            if !media.is_empty() {
                project.import(media, cx);
            }
            project
        });
        let focus_handle = cx.focus_handle();
        // What had the keyboard is gone: without this the shortcuts would
        // wait for a click.
        cx.on_focus_lost(window, |this: &mut Self, window, _| window.focus(&this.focus_handle)).detach();
        window.focus(&focus_handle);
        cx.set_global(KeyboardHome(focus_handle.clone()));

        // macOS hands double-clicked files over as URLs, even at launch.
        let receiving = project.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(url) = opened_urls.recv_async().await {
                let Some(path) = path_from_url(&url) else {
                    continue;
                };
                let _ = receiving.update(cx, |project, cx| {
                    if is_project(&path) {
                        project.open_file(path, cx);
                    } else {
                        project.import(vec![path], cx);
                    }
                });
                let _ = this.update(cx, |this, cx| this.leave_home(cx));
            }
        })
        .detach();

        // What changed since the last autosave, for the next start to offer.
        let closing = project.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = closing.update(cx, |project, _| project.autosave());
            true
        });
        cx.on_app_quit(|this: &mut Self, cx| {
            this.project.update(cx, |project, _| project.autosave());
            async {}
        })
        .detach();

        // Unsaved work from last time (a crash, or closed without saving).
        cx.defer_in(window, |this: &mut Self, window, cx| this.offer_recovery(window, cx));

        cx.observe(&project, Self::show_status).detach();
        let mut fullscreen = false;
        cx.observe_in(&project, window, move |_, project, window, cx| {
            let wanted = project.read(cx).ui.fullscreen;
            if std::mem::replace(&mut fullscreen, wanted) != wanted && window.is_fullscreen() != wanted {
                window.toggle_fullscreen();
            }
        })
        .detach();

        let browser = cx.new(|cx| Browser::new(project.clone(), cx));
        let preview = cx.new(|cx| Preview::new(project.clone(), focus_handle.clone(), cx));
        let inspector = cx.new(|cx| Inspector::new(project.clone(), cx));
        let timeline = cx.new(|cx| Timeline::new(project.clone(), focus_handle.clone(), cx));
        let right = cx.new(|_| {
            ResizablePanelGroup::new(Orientation::Horizontal, preview.clone(), inspector)
                .minimum_fraction(0.25)
                .initial_fraction(0.68)
        });
        let top = cx.new(|_| {
            ResizablePanelGroup::new(Orientation::Horizontal, browser.clone(), right)
                .minimum_fraction(0.2)
                .initial_fraction(0.27)
        });
        let workspace = cx.new(|_| {
            ResizablePanelGroup::new(Orientation::Vertical, top, timeline)
                .minimum_fraction(0.25)
                .initial_fraction(0.6)
        });

        let link = cx.new(|cx| Link::new(project.clone(), cx));
        cx.observe(&link, |_, _, cx| cx.notify()).detach();

        Self {
            workspace,
            preview,
            browser,
            home_open: !started_with_files,
            generation: project.read(cx).generation(),
            project,
            focus_handle,
            menu_open: false,
            toast: None,
            toasts: 0,
            shortcuts_open: false,
            licences_open: false,
            assistant_open: false,
            link,
            update_dismissed: false,
        }
    }

    /// Shows what the project last reported for a few seconds.
    fn show_status(&mut self, project: Entity<Project>, cx: &mut Context<Self>) {
        let generation = project.read(cx).generation();
        if generation != self.generation {
            self.generation = generation;
            self.home_open = false;
        }
        let status = project.read(cx).status.clone();
        if status == self.toast {
            return;
        }
        self.toast = status;
        self.toasts += 1;
        let shown = self.toasts;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(6)).await;
            let _ = this.update(cx, |this, cx| {
                if this.toasts == shown && this.toast.is_some() {
                    this.toast = None;
                    // So the same message can be shown again.
                    this.project.update(cx, |project, _| project.status = None);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn leave_home(&mut self, cx: &mut Context<Self>) {
        self.home_open = false;
        cx.notify();
    }

    fn offer_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(leftover) = self.project.read(cx).leftover_autosave() else {
            return;
        };
        let answer = window.prompt(
            PromptLevel::Info,
            "Recover unsaved changes?",
            Some("Gume closed with changes that weren't saved."),
            &["Recover", "Discard"],
            cx,
        );
        let project = self.project.clone();
        cx.spawn_in(window, async move |this, cx| match answer.await {
            Ok(0) => {
                let _ = project.update(cx, |project, cx| project.recover_autosave(leftover, cx));
                let _ = this.update(cx, |this, cx| this.leave_home(cx));
            }
            // Then the one before it, if several sessions left theirs.
            Ok(1) if std::fs::remove_file(leftover).is_ok() => {
                let _ = this.update_in(cx, |this, window, cx| this.offer_recovery(window, cx));
            }
            // Closed without an answer: it is offered again next time.
            _ => {}
        })
        .detach();
    }

    /// Runs `then` right away, or after asking, when there are unsaved
    /// changes, whether to save them, throw them away, or stay.
    fn after_saving_changes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Project, &mut Context<Project>) + 'static,
    ) {
        if !self.project.read(cx).is_dirty() {
            self.project.update(cx, then);
            return;
        }
        let name = self.project.read(cx).name();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Save changes to “{name}”?"),
            Some("Your changes will be lost if you don't save them."),
            &["Save", "Don't Save", "Cancel"],
            cx,
        );
        let project = self.project.clone();
        cx.spawn(async move |_, cx| match answer.await {
            Ok(0) => {
                let _ = project.update(cx, |project, cx| project.save_then(then, cx));
            }
            Ok(1) => {
                let _ = project.update(cx, then);
            }
            _ => {}
        })
        .detach();
    }

    fn open_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.after_saving_changes(window, cx, |_, cx| {
            let paths = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Open".into()),
            });
            cx.spawn(async move |project, cx| {
                let paths = paths.await;
                let _ = project.update(cx, |project, cx| match paths {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            project.open_file(path, cx);
                        }
                    }
                    Ok(Err(error)) => {
                        project.status =
                            Some(format!("No file dialog here ({error}): drop the project on the window instead").into());
                        cx.notify();
                    }
                    _ => {}
                });
            })
            .detach();
        });
    }

    fn open_recent(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.home_open = false;
        self.after_saving_changes(window, cx, move |project, cx| project.open_file(path, cx));
    }

    fn shortcuts_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = *window.theme();
        let colors = theme.colors;
        let row = |(keys, action): (String, &'static str)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .h(px(26.))
                .text_xs()
                .child(div().text_color(colors.muted_foreground).child(action))
                .child(
                    div()
                        .flex_none()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(4.))
                        .bg(colors.secondary)
                        .font_weight(FontWeight::MEDIUM)
                        .child(keys),
                )
        };
        let group = |(title, rows): (&'static str, Vec<_>)| {
            div()
                .child(div().pb_1().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(rows.into_iter().map(row))
        };
        let [playback, editing, timeline, library, project] = shortcuts().map(group);
        let column = || div().flex().flex_col().flex_1().gap_4();
        let shell = cx.entity();
        dialog(
            "shortcuts-backdrop",
            760.,
            0.,
            "Keyboard shortcuts",
            div()
                .flex()
                .gap_8()
                .child(column().child(playback).child(library).child(project))
                .child(column().child(editing).child(timeline)),
            window,
            move |_, cx| {
                shell.update(cx, |this, cx| {
                    this.shortcuts_open = false;
                    cx.notify();
                })
            },
        )
    }

    /// Files dropped on the window: a project opens, media are imported.
    fn dropped(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = paths.iter().find(|path| is_project(path)) {
            return self.open_recent(path.clone(), window, cx);
        }
        let paths = paths.to_vec();
        if !paths.is_empty() {
            self.leave_home(cx);
            self.with_project(cx, |project, cx| project.import(paths, cx));
        }
    }

    /// The project menu, under the logo.
    fn project_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let colors = window.theme().colors;
        let recent = crate::paths::recent_projects().into_iter().take(6).enumerate().map(|(index, path)| {
            let label = project_label(&path);
            menu_item(("recent", index), Some(Icon::Film), label, None, window)
                .on_click(cx.listener(move |this, _, window, cx| this.open_recent(path.clone(), window, cx)))
        });
        let recent: Vec<_> = recent.collect();
        let choice = ThemeChoice::ALL.iter().position(|choice| *choice == ThemeChoice::current());
        let shell = cx.entity();
        deferred(
            menu(window)
                .top(px(40.))
                .left(window_top::left_room(window))
                .w(px(280.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.menu_open = false;
                    cx.notify();
                }))
                .child(menu_item("menu-new", Some(Icon::FilePlus2), "New project", Some(with_command("N")), window)
                    .on_click(cx.listener(|this, _, window, cx| this.new_project(window, cx))))
                .child(menu_item("menu-open", Some(Icon::FolderOpen), "Open…", Some(with_command("O")), window)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.menu_open = false;
                        this.open_dialog(window, cx)
                    })))
                .child(menu_item("menu-save", Some(Icon::Save), "Save", Some(with_command("S")), window)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu_open = false;
                        this.with_project(cx, |project, cx| project.save(cx))
                    })))
                .child(menu_item("menu-save-as", None, "Save as…", Some(with_command("Shift+S")), window)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu_open = false;
                        this.with_project(cx, |project, cx| project.save_as(cx))
                    })))
                .child(menu_line(window))
                .when(!recent.is_empty(), |this| {
                    this.child(div().px_2().py_1().text_xs().text_color(colors.muted_foreground).child("Recent"))
                        .children(recent)
                        .child(menu_line(window))
                })
                .child(menu_item("menu-home", Some(Icon::LayoutGrid), "Start screen", None, window)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu_open = false;
                        this.home_open = true;
                        cx.notify();
                    })))
                .child(menu_item("menu-keys", Some(Icon::Keyboard), "Keyboard shortcuts", Some("?".into()), window)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu_open = false;
                        this.shortcuts_open = true;
                        cx.notify();
                    })))
                // Assistants are other programs, which can't reach into the
                // Mac App Store's sandbox.
                .when(!cfg!(feature = "mac-store"), |this| {
                    this.child(menu_item("menu-assistant", Some(Icon::Bot), "Connect an assistant", None, window)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu_open = false;
                            this.assistant_open = true;
                            cx.notify();
                        })))
                })
                .child(menu_item("menu-licences", Some(Icon::Info), "Licences", None, window)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu_open = false;
                        this.licences_open = true;
                        cx.notify();
                    })))
                .child(menu_line(window))
                .child(div().p_1().child(segmented(
                    "theme",
                    &["Dark".into(), "Light".into(), "System".into()],
                    choice,
                    window,
                    move |index, window, cx| {
                        ThemeChoice::ALL[index].set();
                        shell.update(cx, |_, cx| cx.notify());
                        window.refresh();
                    },
                )))
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(format!("Gume {}", crate::update::VERSION)),
                ),
        )
        .with_priority(1)
        .into_any_element()
    }

    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.leave_home(cx);
        self.after_saving_changes(window, cx, |project, cx| project.new_project(cx));
    }

    /// Whether there is an edit to go back to from the start screen.
    fn has_edit(&self, cx: &App) -> bool {
        let project = self.project.read(cx);
        project.file.is_some() || project.is_dirty() || !project.video.media().is_empty()
    }

    /// The first thing one sees: start something, or go on with something.
    fn home(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let colors = window.theme().colors;
        let recent: Vec<_> = crate::paths::recent_projects()
            .into_iter()
            .take(8)
            .enumerate()
            .map(|(index, path)| {
                let folder = path.parent().map(|folder| folder.display().to_string()).unwrap_or_default();
                let label = project_label(&path);
                div()
                    .id(("home-recent", index))
                    .flex()
                    .items_center()
                    .gap_3()
                    .w(px(300.))
                    .p_3()
                    .rounded(px(8.))
                    .bg(colors.card)
                    .cursor_pointer()
                    .hover(|style| style.bg(colors.accent))
                    .child(icon_view(Icon::Film, 20., colors.muted_foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(one_line(label).text_sm())
                            .child(one_line(folder).text_xs().text_color(colors.muted_foreground)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.open_recent(path.clone(), window, cx)))
            })
            .collect();
        let tile = |id: &'static str, icon: Icon, title: &'static str, hint: &'static str, main: bool| {
            let (background, text, soft) = if main {
                (colors.primary, colors.primary_foreground, colors.primary_foreground.opacity(0.75))
            } else {
                (colors.card, colors.foreground, colors.muted_foreground)
            };
            div()
                .id(id)
                .flex()
                .flex_col()
                .justify_between()
                .w(px(300.))
                .h(px(132.))
                .p_4()
                .rounded(px(10.))
                .bg(background)
                .text_color(text)
                .cursor_pointer()
                .hover(move |style| style.bg(if main { background.opacity(0.88) } else { colors.accent }))
                .child(icon_view(icon, 24., text))
                .child(
                    div()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_xs().text_color(soft).child(hint)),
                )
        };
        let saved = if cfg!(feature = "mac-store") { "A saved .gume file" } else { "A saved .gume or .opencut file" };
        div()
            .id("home")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(72.))
            .pb_8()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(616.))
                    .when(self.has_edit(cx), |this| {
                        let back = format!("Back to {}", self.project.read(cx).name());
                        this.child(
                            div().flex().child(
                                Button::new("home-back", back)
                                    .with_icon(Icon::ArrowLeft)
                                    .variant(ButtonVariant::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| this.leave_home(cx))),
                            ),
                        )
                    })
                    .child(div().text_2xl().font_weight(FontWeight::BOLD).child("What are you making today?"))
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .child(
                                tile("home-new", Icon::Plus, "New project", "Or drop your videos anywhere here", true)
                                    .on_click(cx.listener(|this, _, window, cx| this.new_project(window, cx))),
                            )
                            .child(
                                tile("home-open", Icon::FolderOpen, "Open project", saved, false)
                                    .on_click(cx.listener(|this, _, window, cx| this.open_dialog(window, cx))),
                            ),
                    )
                    .when(!recent.is_empty(), |this| {
                        this.child(div().mt_4().text_sm().font_weight(FontWeight::MEDIUM).child("Recent"))
                            .child(div().flex().flex_wrap().gap_4().children(recent))
                    }),
            )
            .into_any_element()
    }

    fn top_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = *window.theme();
        let colors = theme.colors;
        let project = self.project.read(cx);
        let dirty = project.is_dirty();
        let saved = project.file.is_some();
        let name = project.name();
        let empty = project.duration() <= 0.0;
        let (can_undo, can_redo) = (project.can_undo(), project.can_redo());
        let exporting = project.export_progress();
        let exported = project.exported.clone();
        let update = (!self.update_dismissed).then(|| project.update.clone()).flatten();
        window.set_window_title(&format!("{name}{} — Gume", if dirty { " •" } else { "" }));
        let open_menu = self.menu_open.then(|| self.project_menu(window, cx));
        let home = self.home_open;
        // Off the start screen there is a project to undo, save and export.
        let name = if home { SharedString::default() } else { name.into() };

        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h(window_top::HEIGHT)
            .pl(window_top::left_room(window))
            .pr(px(8.) + window_top::right_room(window))
            .child(
                Button::new("project-menu", "Gume")
                    .with_icon(Icon::ChevronDown)
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu_open = !this.menu_open;
                        cx.notify();
                    })),
            )
            .when(!home, |this| {
                this.child(
                    Button::icon("undo", Icon::Undo2, "Undo")
                        .keys(with_command("Z"))
                        .disabled(!can_undo)
                        .on_click(cx.listener(|this, _, _, cx| this.with_project(cx, |project, cx| project.undo(cx)))),
                )
                .child(
                    Button::icon("redo", Icon::Redo2, "Redo")
                        .keys(with_command("Shift+Z"))
                        .disabled(!can_redo)
                        .on_click(cx.listener(|this, _, _, cx| this.with_project(cx, |project, cx| project.redo(cx)))),
                )
            })
            .child(
                window_top::handle()
                    .h_full()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_sm()
                    .child(div().font_weight(FontWeight::MEDIUM).child(name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(match (dirty, saved) {
                                _ if home => "",
                                (true, _) => "Not saved",
                                (false, true) => "Saved",
                                (false, false) => "",
                            }),
                    ),
            )
            .when_some(update, |this, update| {
                let url = update.url.clone();
                this.child(
                    Button::new("download-update", format!("Get version {}", update.version))
                        .with_icon(Icon::Download)
                        .size(ButtonSize::Small)
                        .variant(ButtonVariant::Secondary)
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
                .child(
                    Button::icon("dismiss-update", Icon::X, "Not now").size(ButtonSize::IconSmall).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.update_dismissed = true;
                            cx.notify();
                        }),
                    ),
                )
            })
            .when_some(exported.filter(|_| exporting.is_none() && !home), |this, path| {
                this.child(
                    Button::new("show-export", "Show file")
                        .with_icon(Icon::Folder)
                        .variant(ButtonVariant::Ghost)
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                )
            })
            .map(|this| match exporting {
                Some(done) => this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pl_3()
                        .rounded(theme.radius)
                        .bg(colors.card)
                        .text_xs()
                        .child(format!("Exporting {:.0}%", done * 100.0))
                        .child(
                            div().w(px(120.)).h(px(4.)).rounded_full().bg(colors.input).child(
                                div().h_full().rounded_full().bg(colors.primary).w(gpui::relative(done.clamp(0.0, 1.0))),
                            ),
                        )
                        .child(Button::icon("cancel-export", Icon::X, "Stop exporting").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.with_project(cx, |project, cx| project.cancel_export(cx))
                            }),
                        )),
                ),
                None if home => this,
                None => this.child(
                    Button::new("export", "Export")
                        .with_icon(Icon::Upload)
                        .disabled(empty)
                        .tooltip("Export the video")
                        .keys(with_command("E"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.with_project(cx, |project, cx| project.open_export(None, cx))
                        })),
                ),
            })
            .when_some(open_menu, |this, menu| this.child(menu))
            .into_any_element()
    }

    /// Whether the editor is what one sees, so its shortcuts may act.
    fn is_editing(&self, cx: &gpui::App) -> bool {
        let covered = self.home_open || self.shortcuts_open || self.licences_open || self.assistant_open;
        !covered && self.link.read(cx).asking.is_none() && !self.project.read(cx).export_dialog
    }

    /// `with_project` for shortcuts that change the edit.
    fn edit(&self, cx: &mut Context<Self>, action: impl FnOnce(&mut Project, &mut Context<Project>)) {
        if self.is_editing(cx) {
            self.with_project(cx, action);
        }
    }

    /// Closes the topmost thing open, or selects nothing.
    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.link.read(cx).asking.is_some() {
            return self.with_link(cx, |link, cx| link.allow(false, cx));
        }
        if self.shortcuts_open || self.licences_open || self.assistant_open || self.menu_open {
            (self.shortcuts_open, self.licences_open, self.assistant_open, self.menu_open) = (false, false, false, false);
            return cx.notify();
        }
        if self.home_open {
            if self.has_edit(cx) {
                self.leave_home(cx);
            }
            return;
        }
        self.with_project(cx, |project, cx| {
            if project.export_dialog {
                project.export_dialog = false;
                cx.notify();
            } else if project.voice_over().is_some() {
                project.cancel_recording(cx);
            } else if project.ui.recorder_open {
                project.toggle_recorder(cx);
            } else if project.ui.fullscreen {
                project.toggle_fullscreen(cx);
            } else if project.pauses_open() {
                project.toggle_pauses(cx);
            } else if project.ui.tool != PreviewTool::Move {
                project.set_tool(PreviewTool::Move, cx);
            } else {
                project.clear_selection(cx);
                project.select_media(None, cx);
            }
        });
    }

    /// Does something with the whole project, once what is being typed in a
    /// field is part of it.
    fn after_typing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if !is_typing(window) {
            return action(self, window, cx);
        }
        window.focus(&self.focus_handle);
        // Fields hear that they lost the keyboard as the next frame is drawn.
        cx.on_next_frame(window, |_, window, cx| cx.on_next_frame(window, action));
    }

    /// `edit`, for what changes clips: not from inside a field.
    fn edit_clips(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Project, &mut Context<Project>),
    ) {
        if !is_typing(window) {
            self.edit(cx, action);
        }
    }

    /// Shortcuts of one key. Fields and open lists keep theirs, so typing
    /// never splits a clip or starts playback.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if is_typing(window) {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let (shift, alt) = (modifiers.shift, modifiers.alt);
        let command = modifiers.platform || modifiers.control;
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                self.escape(cx);
                return cx.stop_propagation();
            }
            "?" | "/" if !command && !alt => {
                self.shortcuts_open = true;
                cx.notify();
                return cx.stop_propagation();
            }
            _ => {}
        }
        if !self.is_editing(cx) {
            return;
        }
        // Holding these down shouldn't do them over and over.
        let once = !matches!(key, "left" | "right" | "up" | "down" | "=" | "+" | "-");
        if once && event.is_held {
            return;
        }
        if !command && !alt && self.browser.update(cx, |browser, cx| browser.key(key, window, cx)) {
            return cx.stop_propagation();
        }
        let handled = self.project.update(cx, |project, cx| {
            match (key, command, shift, alt) {
                ("=" | "+", _, _, false) => project.zoom_timeline(true, cx),
                ("-", _, _, false) => project.zoom_timeline(false, cx),
                ("0", true, false, false) => project.set_timeline_zoom(1.0, cx),
                (_, true, ..) => return false,
                ("left", _, _, true) => project.nudge(-1, cx),
                ("right", _, _, true) => project.nudge(1, cx),
                (_, _, _, true) => return false,
                ("space", ..) => project.toggle_play(cx),
                ("j", ..) => project.shuttle(false, cx),
                ("k", ..) => project.pause_or_stop(cx),
                ("l", ..) => project.shuttle(true, cx),
                ("left", _, false, _) => project.step_frames(-1, cx),
                ("right", _, false, _) => project.step_frames(1, cx),
                ("left", ..) => project.seek(project.playhead - 1.0, cx),
                ("right", ..) => project.seek(project.playhead + 1.0, cx),
                ("up", ..) => project.seek_cut(false, cx),
                ("down", ..) => project.seek_cut(true, cx),
                ("home", ..) => project.seek(0.0, cx),
                ("end", ..) => project.seek(project.duration(), cx),
                ("s", ..) => project.split_at_playhead(cx),
                ("q", ..) => project.trim_to_playhead(Edge::Start, cx),
                ("w", ..) => project.trim_to_playhead(Edge::End, cx),
                ("backspace" | "delete", ..) => project.delete_selected(cx),
                ("f", _, true, _) => project.freeze_frame(cx),
                ("f", ..) => project.toggle_fullscreen(cx),
                ("i", ..) => project.set_mark_in(cx),
                ("o", ..) => project.set_mark_out(cx),
                ("x", ..) => project.clear_marks(cx),
                ("m", ..) => project.toggle_beats_here(cx),
                ("n", ..) => project.toggle_snapping(cx),
                ("r", ..) => project.toggle_recorder(cx),
                ("z", _, true, _) => project.set_timeline_zoom(1.0, cx),
                _ => return false,
            }
            true
        });
        if handled {
            cx.stop_propagation();
        }
    }

    fn pressed(&self, pressed: bool, cx: &mut Context<Self>) {
        self.link.update(cx, |link, _| link.pressed = pressed);
    }

    fn with_project(
        &self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Project, &mut Context<Project>),
    ) {
        self.project.update(cx, action);
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = window.theme().colors;
        let top_bar = self.top_bar(window, cx);
        let home = self.home_open.then(|| self.home(window, cx));
        let project = self.project.read(cx);
        let (exporting, fullscreen) = (project.export_dialog, project.ui.fullscreen && !self.home_open);
        let recording = project.ui.recorder_open || project.voice_over().is_some();
        let export_dialog = exporting.then(|| self.export_dialog(window, cx));
        // Over the voice-over card, not behind it.
        let toast_bottom = if recording && !self.home_open { 230. } else { 18. };
        let recorder = (recording && !self.home_open).then(|| self.recorder(window, cx));
        let shortcuts = self.shortcuts_open.then(|| self.shortcuts_dialog(window, cx));
        let licences = self.licences_open.then(|| self.licences_dialog(window, cx));
        let assistant = self.assistant_open.then(|| self.assistant_dialog(window, cx));
        let card = if self.home_open || fullscreen { None } else { self.assistant_card(window, cx) };
        let question = self.assistant_question(window, cx);

        div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &NewProject, window, cx| {
                this.after_typing(window, cx, Self::new_project)
            }))
            .on_action(cx.listener(|this, _: &OpenProject, window, cx| {
                this.after_typing(window, cx, Self::open_dialog)
            }))
            .on_action(cx.listener(|this, _: &SaveProject, window, cx| {
                this.after_typing(window, cx, |this, _, cx| this.with_project(cx, |project, cx| project.save(cx)))
            }))
            .on_action(cx.listener(|this, _: &SaveProjectAs, window, cx| {
                this.after_typing(window, cx, |this, _, cx| this.with_project(cx, |project, cx| project.save_as(cx)))
            }))
            .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
                let library = this.is_editing(cx)
                    && !is_typing(window)
                    && this.browser.update(cx, |browser, cx| browser.select_all(window, cx));
                if !library {
                    this.edit(cx, |project, cx| project.select_all(cx))
                }
            }))
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                this.edit(cx, |project, cx| project.undo(cx))
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                this.edit(cx, |project, cx| project.redo(cx))
            }))
            .on_action(cx.listener(|this, _: &SplitClip, window, cx| {
                this.edit_clips(window, cx, |project, cx| project.split_at_playhead(cx))
            }))
            .on_action(cx.listener(|this, _: &SplitAll, window, cx| {
                this.edit_clips(window, cx, |project, cx| project.split_all_tracks(cx))
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                this.edit(cx, |project, cx| project.copy(cx))
            }))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                this.edit(cx, |project, cx| project.cut(cx))
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                this.edit(cx, |project, cx| project.paste(cx))
            }))
            .on_action(cx.listener(|this, _: &Duplicate, window, cx| {
                this.edit_clips(window, cx, |project, cx| project.duplicate(cx))
            }))
            .on_action(cx.listener(|this, _: &DetachAudio, window, cx| {
                this.edit_clips(window, cx, |project, cx| project.detach_audio(cx))
            }))
            .on_action(cx.listener(|this, _: &ExportVideo, _, cx| {
                this.edit(cx, |project, cx| project.open_export(None, cx))
            }))
            .on_drop(cx.listener(|this, dropped: &gpui::ExternalPaths, window, cx| {
                this.dropped(dropped.paths(), window, cx)
            }))
            .on_key_down(cx.listener(Self::key))
            // An assistant waits while the person drags something.
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.pressed(true, cx)))
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| this.pressed(false, cx)))
            // Over a window or a menu that covers this, or outside.
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.pressed(true, cx)))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.pressed(false, cx)))
            .on_mouse_up_out(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| this.pressed(false, cx)))
            .on_mouse_up_out(gpui::MouseButton::Middle, cx.listener(|this, _, _, cx| this.pressed(false, cx)))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if event.pressed_button.is_none() {
                    this.pressed(false, cx);
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .font_family(FONT)
            .bg(colors.gutter)
            .text_color(colors.foreground)
            .relative()
            .when(!fullscreen, |this| this.child(top_bar))
            .child(match home {
                Some(home) => home,
                None if fullscreen => {
                    div().flex_1().min_h_0().bg(gpui::black()).child(self.preview.clone()).into_any_element()
                }
                None => div().flex_1().min_h_0().px_1p5().pb_1p5().child(self.workspace.clone()).into_any_element(),
            })
            .when_some(self.toast.clone(), |this, text| {
                this.child(
                    div().absolute().bottom(px(toast_bottom)).left_0().w_full().flex().justify_center().child(
                        div()
                            .max_w(px(640.))
                            .px_4()
                            .py_2()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.popover)
                            .text_xs()
                            .shadow_lg()
                            .child(text),
                    ),
                )
            })
            .children(card)
            .children(recorder)
            .when_some(export_dialog, |this, dialog| this.child(dialog))
            .when_some(shortcuts, |this, dialog| this.child(dialog))
            .when_some(licences, |this, dialog| this.child(dialog))
            .children(assistant)
            .children(question)
            // Above the dialogs too: the window can always be closed.
            .children((!fullscreen).then(|| window_top::buttons(window)).flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_become_paths() {
        let path = |url| path_from_url(url).map(|path| path.to_string_lossy().into_owned());
        assert_eq!(path("file:///Users/a%20b/x.gume").as_deref(), Some("/Users/a b/x.gume"));
        assert_eq!(path("file:///f%C3%A9rias.mp4").as_deref(), Some("/férias.mp4"));
        // A bare percent sign, also before a letter of several bytes.
        assert_eq!(path("file:///100%é%").as_deref(), Some("/100%é%"));
        assert_eq!(path("https://example.com"), None);
    }
}
