//! The tracks laid out over time, CapCut style: scrub on the ruler, drag
//! clips between tracks, drag their ends to trim, right-click for the rest.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, Entity, ExternalPaths, FocusHandle, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollWheelEvent, SharedString, Task, Window, canvas, div, prelude::*,
    px,
};

mod drags;
mod drops;
mod heads;
mod menus;
mod paint;
mod pauses;
mod scene;
mod toolbar;
mod view;

use crate::assets::Icon;
use crate::captions::Edge;
use crate::components::{
    Button, ButtonSize, ButtonVariant, ContextMenu, SliderDrag, TextInput, Tooltip, card, empty_state, icon_view,
};
use crate::drag::DragItem;
use crate::project::{InspectorTab, Project};
use crate::theme::ActiveTheme;
use crate::video_track::{ClipId, TrackId};
use drags::{Drag, DragKind};
use drops::Preview;
use paint::Scene;
use scene::Rect;
use view::{Hit, RULER_HEIGHT, RowKind, Rows, View};

pub(crate) struct Timeline {
    project: Entity<Project>,
    focus: FocusHandle,
    /// Where ruler and tracks were last drawn.
    area: Rc<Cell<Bounds<Pixels>>>,
    /// Seconds at the left edge.
    left: f64,
    /// Pixels scrolled down.
    scrolled: f32,
    /// Seconds shown when zoomed out.
    span: f64,
    /// The project's zoom, playhead and generation when last seen.
    zoom: f32,
    playhead: f64,
    playing: bool,
    generation: u64,
    /// Where the next zoom holds the timeline still, instead of at the
    /// playhead: x in the tracks.
    anchor: Option<f32>,
    rows: Rows,
    drag: Option<Drag>,
    /// Scrolls while a drag is held at the edge.
    scrolling: Option<Task<()>>,
    /// The mouse, while over the tracks.
    hover: Option<Point<Pixels>>,
    /// Where what is dragged from elsewhere would land.
    landing: Option<Preview>,
    /// The files dragged over the window are left to it.
    not_ours: bool,
    menu: Entity<ContextMenu>,
    renaming: Option<(TrackId, Entity<TextInput>)>,
    /// The track whose volume is open.
    volume_of: Option<TrackId>,
    zoom_drag: SliderDrag,
}

impl Timeline {
    pub(crate) fn new(project: Entity<Project>, focus: FocusHandle, cx: &mut Context<Self>) -> Self {
        cx.observe(&project, Self::project_changed).detach();
        Self {
            project,
            focus,
            area: Rc::new(Cell::new(Bounds::default())),
            left: 0.0,
            scrolled: 0.0,
            span: 10.0,
            zoom: 1.0,
            playhead: 0.0,
            generation: 0,
            anchor: None,
            rows: Rows::default(),
            playing: false,
            drag: None,
            scrolling: None,
            hover: None,
            landing: None,
            not_ours: false,
            menu: cx.new(|_| ContextMenu::new([])),
            renaming: None,
            volume_of: None,
            zoom_drag: SliderDrag::default(),
        }
    }

    fn width(&self) -> f32 {
        (self.area.get().size.width / px(1.0)).max(1.0)
    }

    fn view(&self) -> View {
        let height = (self.area.get().size.height / px(1.0) - RULER_HEIGHT).max(1.0);
        View {
            left: self.left,
            scale: view::scale_for(self.zoom, self.span, self.width()),
            top: self.rows.top(self.scrolled, height),
            width: self.width(),
            height,
        }
    }

    /// The mouse, from the left of the tracks and from under the ruler.
    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        view::position(position, self.area.get().origin)
    }

    fn project_changed(&mut self, project: Entity<Project>, cx: &mut Context<Self>) {
        if project.read(cx).pauses_open() {
            project.update(cx, |project, cx| project.refresh_pauses(cx));
        }
        let state = project.read(cx);
        let (zoom, playhead, duration) = (state.ui.timeline_zoom, state.playhead, state.duration());
        if state.generation() != self.generation {
            self.generation = state.generation();
            (self.left, self.scrolled, self.zoom) = (0.0, 0.0, zoom);
            (self.playhead, self.drag, self.span) = (playhead, None, view::fitted_span(0.0, duration));
            (self.renaming, self.volume_of) = (None, None);
        }
        // Lengths changing under the mouse don't rescale the view.
        if self.drag.is_none() {
            let span = view::fitted_span(self.span, duration);
            if span != self.span {
                let scale = self.view().scale;
                self.span = span;
                if self.zoom > 1.0 {
                    // Close up, everything keeps its size.
                    self.zoom = view::zoom_for(scale, span, self.width()).max(1.0);
                    let zoom = self.zoom;
                    project.update(cx, |project, _| project.ui.timeline_zoom = zoom);
                    return self.keep_in_sight(playhead, cx);
                }
            }
        }
        if zoom != self.zoom {
            self.zoom_to(zoom, playhead);
        }
        let playing = project.read(cx).is_playing();
        if playing && !std::mem::replace(&mut self.playing, playing) {
            // Even if one had scrolled away from it.
            self.playhead = playhead;
            self.turn_page(playhead, 0.08);
        }
        self.playing = playing;
        self.keep_in_sight(playhead, cx);
    }

    fn turn_page(&mut self, playhead: f64, margin: f64) {
        let view = self.view();
        if playhead < view.left - 1e-6 || playhead > view.right() + 1e-6 {
            self.left = (playhead - (view.right() - view.left) * margin).max(0.0);
        }
    }

    fn zoom_to(&mut self, zoom: f32, playhead: f64) {
        let before = self.view();
        let seen = before.x(playhead);
        let hold = self
            .anchor
            .take()
            .or((0.0..=before.width).contains(&seen).then_some(seen));
        let hold = hold.unwrap_or(before.width / 2.0);
        let time = before.left + before.seconds(hold - view::INSET);
        self.zoom = zoom;
        self.left = (time - self.view().seconds(hold - view::INSET)).max(0.0);
    }

    /// Turns the page when the playhead leaves it. Scrolled away while it
    /// plays, the view stays where it was put.
    fn keep_in_sight(&mut self, playhead: f64, cx: &mut Context<Self>) {
        let was = std::mem::replace(&mut self.playhead, playhead);
        let (view, project) = (self.view(), self.project.read(cx));
        let inside = |time: f64| time >= view.left - 1e-6 && time <= view.right() + 1e-6;
        if was != playhead && self.drag.is_none() && !inside(playhead) && (inside(was) || !project.is_playing()) {
            let margin = if playhead > was {
                0.08
            } else if project.is_playing() {
                0.92
            } else {
                0.3
            };
            self.turn_page(playhead, margin);
        }
        cx.notify();
    }

    /// Scrolls, as far as there is something to see.
    fn scroll_by(&mut self, across: f64, down: f32, cx: &mut Context<Self>) {
        let view = self.view();
        let project = self.project.read(cx);
        // Something may be dragged past the end.
        let most = if self.drag.is_some() {
            project.duration()
        } else {
            view::most_left(project, &view)
        };
        self.left = (self.left + across).clamp(0.0, most.max(0.0));
        self.scrolled = (self.scrolled + down).clamp(0.0, self.rows.most_scroll(view.height));
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let delta = event.delta.pixel_delta(window.line_height());
        let (mut across, mut down) = (-delta.x / px(1.0), -delta.y / px(1.0));
        let (x, y) = self.local(event.position);
        if event.modifiers.secondary() || event.modifiers.alt {
            let view = self.view();
            let scale = view.scale * f64::from(1.25f32.powf((-down / 50.0).clamp(-3.0, 3.0)));
            let zoom = view::zoom_for(scale, self.span, view.width);
            self.anchor = Some(x.clamp(0.0, view.width));
            self.project
                .update(cx, |project, cx| project.set_timeline_zoom(zoom, cx));
            return;
        }
        // One wheel does for both: down the tracks where they don't all
        // fit, else along the time.
        let fits = self.rows.most_scroll(self.view().height) <= 1.0;
        if across == 0.0 && (event.modifiers.shift || fits || y < 0.0) {
            (across, down) = (down, 0.0);
        }
        let across = self.view().seconds(across);
        self.scroll_by(across, down, cx);
    }

    fn hit(&self, position: Point<Pixels>, project: &Project) -> Hit {
        let (x, y) = self.local(position);
        view::hit(project, &self.view(), &self.rows, x, y)
    }

    fn cursor(&self, cx: &gpui::App) -> CursorStyle {
        if let Some(drag) = &self.drag {
            return drag.cursor();
        }
        let Some(position) = self.hover else {
            return CursorStyle::Arrow;
        };
        let project = self.project.read(cx);
        if self.pause_at(position, project).is_some() {
            return CursorStyle::PointingHand;
        }
        match self.hit(position, project) {
            Hit::ClipEdge(id, _) if project.video.is_locked(id) => CursorStyle::PointingHand,
            Hit::ClipEdge(..) | Hit::ItemEdge(..) | Hit::Mark(_) | Hit::Fade(..) => CursorStyle::ResizeLeftRight,
            Hit::Clip(_) | Hit::Item(..) | Hit::Key(..) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        }
    }

    fn scene(&self, window: &Window, cx: &gpui::App) -> Scene {
        let colors = window.theme().colors;
        let project = self.project.read(cx);
        let view = self.view();
        let mut scene = Scene {
            view,
            colors,
            frame_rate: project.frame_rate(),
            rows: Vec::new(),
            blocks: Vec::new(),
            bands: Vec::new(),
            pauses: scene::pause_bands(project, &view),
            ghosts: Vec::new(),
            insert: None,
            new_track: None,
            highlight: None,
            marquee: None,
            snap: None,
            range: project.marked_range().map(|(from, to)| (view.x(from), view.x(to))),
            playhead: view.x(project.playhead),
            hover: None,
            note: None,
            across: view::across_bar(project, &view),
            down: view::down_bar(&view, &self.rows),
        };
        let shift = self.drag.as_ref().and_then(|drag| drag.shift(&project.video));
        let leaving = self.drag.as_ref().map_or(Vec::new(), Drag::carried);
        for row in &self.rows.list {
            let y = view.top + row.y;
            if y > view.height || y + row.height < 0.0 {
                continue;
            }
            scene.rows.push(Rect::new(0.0, y, view.width, row.height));
            scene.blocks.extend(match row.kind {
                RowKind::Track(track) => scene::track_blocks(project, &view, row, track, shift, &leaving, window),
                _ => scene::text_blocks(project, &view, &self.rows, row, window),
            });
        }
        if shift.is_none() && leaving.is_empty() {
            self.bands(&mut scene, project);
        }
        self.show_drag(&mut scene, project);
        self.show_landing(&mut scene, project);
        let idle = self.drag.is_none() && self.landing.is_none();
        if let Some(position) = self.hover.filter(|_| idle && !cx.has_active_drag()) {
            let (x, y) = self.local(position);
            let time = if y < 0.0 {
                crate::captions::format_timestamp(view.time(x))
            } else {
                String::new()
            };
            scene.hover = Some((x, time.into()));
        }
        scene
    }

    /// How long each transition takes, around its cut.
    fn bands(&self, scene: &mut Scene, project: &Project) {
        let Some(row) = self.rows.find(RowKind::Track(TrackId::Main)) else {
            return;
        };
        for placed in project.video.placed() {
            let Some(transition) = project.video.transition_after(placed.clip.id) else {
                continue;
            };
            let half = transition.duration / 2.0;
            let (from, to) = (placed.end() - half, placed.end() + half);
            if scene.view.shows(from, to) {
                let width = (transition.duration * scene.view.scale) as f32;
                let y = scene.view.top + row.y + view::NAME_HEIGHT;
                let rect = Rect::new(scene.view.x(from), y, width, row.height - view::NAME_HEIGHT);
                scene
                    .bands
                    .push((rect, project.selected_transition == Some(placed.clip.id)));
            }
        }
    }

    /// The buttons on the cuts of the main track.
    fn cuts(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        const SIZE: f32 = 20.;
        let colors = window.theme().colors;
        let project = self.project.read(cx);
        let Some(row) = self
            .rows
            .find(RowKind::Track(TrackId::Main))
            .filter(|_| self.drag.as_ref().is_none_or(|drag| !drag.began))
        else {
            return Vec::new();
        };
        let view = self.view();
        let clips = view::clips_on(project, TrackId::Main);
        // The name rows are in the way of nothing here: over the pictures.
        let top = RULER_HEIGHT + view.top + row.y + view::NAME_HEIGHT + 9.0;
        if top < RULER_HEIGHT - 4.0 {
            return Vec::new();
        }
        let mut cuts: Vec<(ClipId, f32, Option<SharedString>, bool)> = Vec::new();
        for pair in clips.windows(2) {
            let (id, x) = (pair[0].id, view.x(pair[1].start));
            if !(-SIZE..view.width + SIZE).contains(&x) {
                continue;
            }
            let transition = project
                .video
                .transition_after(id)
                .map(|transition| transition.kind.label().into());
            let picked = project.selected_transition == Some(id);
            // Tiny clips are for dragging, not for buttons.
            let narrowest = (pair[0].duration.min(pair[1].duration) * view.scale) as f32;
            if picked || narrowest > if transition.is_some() { 26.0 } else { 44.0 } {
                cuts.push((id, x, transition, picked));
            }
        }
        cuts.into_iter()
            .map(|(id, x, transition, picked)| {
                let (icon, name) = match &transition {
                    Some(kind) => (Icon::Blend, kind.clone()),
                    None => (Icon::Plus, "Add a transition".into()),
                };
                let (background, color) = if picked {
                    (colors.primary, colors.primary_foreground)
                } else if transition.is_some() {
                    (colors.popover, colors.primary)
                } else {
                    (colors.popover, colors.popover_foreground)
                };
                div()
                    // Another one once it has a transition: its tooltip says so.
                    .id((if transition.is_some() { "transition" } else { "cut" }, id))
                    .absolute()
                    .left(px(x - SIZE / 2.0 - 0.5))
                    .top(px(top))
                    .size(px(SIZE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(colors.border)
                    .bg(background)
                    .cursor_pointer()
                    .when(!picked, |this| this.hover(|style| style.bg(colors.accent)))
                    .child(icon_view(icon, 12., color))
                    .tooltip(move |_, cx| Tooltip::view(name.clone(), None, cx))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus);
                            cx.stop_propagation();
                            this.project.update(cx, |project, cx| project.select_transition(id, cx));
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.cut_menu(id, event.position, cx);
                        }),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn empty(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = window.theme().colors;
        div()
            .absolute()
            .inset_0()
            .top(px(RULER_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.card)
            .child(
                empty_state(
                    Icon::ImagePlus,
                    "Start with your videos, photos or music",
                    "Drop them here, or drag them from the library",
                    window,
                )
                .p_2()
                .child(
                    Button::new("timeline-import", "Import media")
                        .with_icon(Icon::Plus)
                        .size(ButtonSize::Small)
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                ),
            )
            .into_any_element()
    }

    /// The ruler and the tracks.
    fn tracks(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scene = self.scene(window, cx);
        let cuts = self.cuts(window, cx);
        let project = self.project.read(cx);
        let empty = project.video.placed().next().is_none()
            && project.video.lanes().is_empty()
            && project.texts.captions().is_empty()
            && project.captions.captions().is_empty();
        let empty = (empty && self.landing.is_none()).then(|| self.empty(window, cx));
        let cursor = self.cursor(cx);
        let dragging = self.drag.is_some();
        let (area, timeline) = (self.area.clone(), cx.entity());

        div()
            .id("timeline-tracks")
            .relative()
            .flex_1()
            .h_full()
            .min_w_0()
            .overflow_hidden()
            .cursor(cursor)
            .child(
                canvas(
                    {
                        let timeline = timeline.clone();
                        move |bounds, _, cx| {
                            // Everything is placed by it: once more if it changed.
                            if area.replace(bounds) != bounds {
                                cx.defer(move |cx| timeline.update(cx, |_, cx| cx.notify()));
                            }
                        }
                    },
                    move |bounds, _, window, cx| {
                        paint::paint(scene, bounds, window, cx);
                        if dragging {
                            window.set_window_cursor_style(cursor);
                        }
                        follow_mouse(timeline, window);
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.hold(DragKind::Pan, event.position, cx);
                }),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_press))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.hover = Some(event.position);
                cx.notify();
            }))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.hover = None;
                    cx.notify();
                }
            }))
            .on_scroll_wheel(cx.listener(Self::wheel))
            .on_drag_move::<DragItem>(cx.listener(Self::item_over))
            .on_drag_move::<ExternalPaths>(cx.listener(Self::files_over))
            .on_drop(cx.listener(Self::drop_item))
            // A project dropped here is opened by the window.
            .when(!self.not_ours, |this| this.on_drop(cx.listener(Self::drop_files)))
            .children(empty)
            .child(div().absolute().inset_0().top(px(0.)).overflow_hidden().children(cuts))
            .into_any_element()
    }
}

/// Hands every move of a drag over, wherever the mouse goes. Always there:
/// a quick one may be over before the next picture is drawn.
fn follow_mouse(timeline: Entity<Timeline>, window: &mut Window) {
    window.on_mouse_event({
        let timeline = timeline.clone();
        move |event: &MouseMoveEvent, phase, _, cx| {
            if phase.capture() && timeline.read(cx).drag.is_some() {
                timeline.update(cx, |this, cx| match event.pressed_button {
                    Some(MouseButton::Left | MouseButton::Middle) => this.drag_to(event.position, cx),
                    _ => this.let_go(cx),
                });
                cx.stop_propagation();
            }
        }
    });
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase.capture() && timeline.read(cx).drag.is_some() {
            timeline.update(cx, |this, cx| this.let_go(cx));
        }
    });
}

impl Render for Timeline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            (self.landing, self.not_ours) = (None, false);
        }
        let moving = self.drag.as_ref().is_some_and(|drag| drag.began);
        self.rows = Rows::new(self.project.read(cx), moving);
        if self.drag.is_none() {
            // What was scrolled to may be gone.
            let view = self.view();
            self.left = self.left.min(view::most_left(self.project.read(cx), &view));
            self.scrolled = self.scrolled.min(self.rows.most_scroll(view.height));
        }
        let colors = window.theme().colors;
        let toolbar = self.toolbar(window, cx);
        let pauses = self.pause_strip(window, cx);
        let heads = self.heads(window, cx);
        let tracks = self.tracks(window, cx);
        card(window)
            .flex()
            .flex_col()
            .child(toolbar)
            .children(pauses)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(colors.border)
                    .child(heads)
                    .child(tracks),
            )
            .child(self.menu.clone())
    }
}

/// A clip's own page in the inspector.
fn open(tab: InspectorTab) -> impl Fn(&mut Project, &mut Context<Project>) {
    move |project, cx| project.open_inspector(tab, cx)
}

fn edge_name(edge: Edge) -> &'static str {
    if edge == Edge::Start { "Fade in" } else { "Fade out" }
}
