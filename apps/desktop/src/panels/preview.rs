//! The frame under the playhead, with everything in it to pick, move,
//! resize and turn, and the playback controls.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use editor::ahead::{Moment, Stretch};
use gpui::{
    Bounds, Context, Entity, FocusHandle, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, RenderImage,
    ScrollWheelEvent, Window, div, prelude::*, px,
};

use crate::assets::Icon;
use crate::captions::CaptionId;
use crate::components::{
    Button, ButtonSize, ButtonVariant, ContextMenu, ContextMenuItem, ContextMenuItemVariant, FIELD_CONTEXT,
    POPOVER_CONTEXT, SliderDrag, card, empty_state, icon_view, one_line,
};
use crate::drag::{DragItem, Dragged, Landing};
use crate::frames::{FrameRequest, FrameServer, Rendered, preview_size, to_render_image};
use crate::look::{Crop, Look};
use crate::project::{DropPlace, PreviewTool, Project, TextTrack};
use crate::shell::with_command;
use crate::theme::ActiveTheme;
use crate::video_track::{ClipId, FitMode, FramePlan, Overlay};

mod geometry;
mod grab;
mod stage;
mod transport;

use geometry::{Area, clips_shown};
use grab::{Grab, Hover, Subject, tool_clip, uncropped};

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 8.0;
/// Full-screen controls leave after this long without the mouse moving.
const IDLE: Duration = Duration::from_millis(2500);

/// How the project's frame lies in the window.
#[derive(Clone, Copy, Debug, Default)]
struct View {
    /// The room there is for it.
    stage: Bounds<Pixels>,
    /// The frame's top left corner.
    origin: Point<Pixels>,
    /// Window pixels per pixel of the project's frame.
    scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Volume,
    Format,
    View,
}

pub(crate) struct Preview {
    project: Entity<Project>,
    focus: FocusHandle,
    frames: FrameServer,
    last_request: Option<FrameRequest>,
    image: Option<Arc<RenderImage>>,
    /// The texts, captions and shapes in the picture shown, lowest first.
    boxes: Vec<(TextTrack, CaptionId, Area)>,
    /// As last laid out, for the mouse.
    view: Cell<View>,
    /// The width the controls were last drawn for.
    drawn_width: f32,
    grab: Option<Grab>,
    hover: Option<Hover>,
    /// Screen pixels per pixel of the frame; `None` fits the panel.
    zoom: Option<f32>,
    /// How far the zoomed frame was moved from the middle, in window pixels.
    pan: (f32, f32),
    /// Moving it with the middle button: where that began, and the pan then.
    panning: Option<(Point<Pixels>, (f32, f32))>,
    half: bool,
    safe_areas: bool,
    thirds: bool,
    menu: Option<Menu>,
    menu_closed: Option<(Menu, Instant)>,
    menu_focus: FocusHandle,
    context_menu: Entity<ContextMenu>,
    scrubbing: SliderDrag,
    mouse: (Point<Pixels>, Instant),
    /// Full screen, playing, and the mouse at rest: only the picture.
    idle: bool,
    watching: bool,
}

impl Preview {
    pub(crate) fn new(project: Entity<Project>, focus: FocusHandle, cx: &mut Context<Self>) -> Self {
        let (frames, rendered) = FrameServer::start();
        cx.observe(&project, |this, _, cx| this.request_frame(cx)).detach();
        cx.spawn(async move |this, cx| {
            while let Ok(rendered) = rendered.recv_async().await {
                if this.update(cx, |this, cx| this.show(rendered, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe_keystrokes(|this, event, window, cx| {
            let typing = |context: &gpui::KeyContext| context.contains(FIELD_CONTEXT) || context.contains(POPOVER_CONTEXT);
            let modifiers = event.keystroke.modifiers;
            if !modifiers.secondary() || modifiers.alt || window.context_stack().iter().any(typing) {
                return;
            }
            let (x, y) = match event.keystroke.key.as_str() {
                "left" => (-1.0, 0.0),
                "right" => (1.0, 0.0),
                "up" => (0.0, -1.0),
                "down" => (0.0, 1.0),
                _ => return,
            };
            let step = if modifiers.shift { 10.0 } else { 1.0 };
            if !this.project.read(cx).export_dialog {
                this.nudge_place(x * step, y * step, cx);
            }
        })
        .detach();
        Self {
            project,
            focus,
            frames,
            last_request: None,
            image: None,
            boxes: Vec::new(),
            view: Cell::default(),
            drawn_width: 0.0,
            grab: None,
            hover: None,
            zoom: None,
            pan: (0.0, 0.0),
            panning: None,
            half: false,
            safe_areas: false,
            thirds: false,
            menu: None,
            menu_closed: None,
            menu_focus: cx.focus_handle(),
            context_menu: cx.new(|_| ContextMenu::new([])),
            scrubbing: Rc::default(),
            mouse: (Point::default(), Instant::now()),
            idle: false,
            watching: false,
        }
    }

    /// Answers to requests nobody wants any more still beat a stale
    /// picture, unless the timeline went empty.
    fn show(&mut self, rendered: Rendered, cx: &mut Context<Self>) {
        if self.last_request.is_none() {
            return;
        }
        if let Some(trouble) = rendered.trouble {
            self.project.update(cx, |project, cx| {
                project.status = Some(trouble.into());
                cx.notify();
            });
        }
        let output = self.project.read(cx).video.output_size();
        let across = output.0 as f32 / rendered.frame.width as f32;
        let down = output.1 as f32 / rendered.frame.height as f32;
        self.boxes = rendered
            .boxes
            .into_iter()
            .map(|(track, id, found)| {
                let area = Area {
                    center: (found.center.0 * across, found.center.1 * down),
                    size: (found.width * down, found.height * down),
                    rotation: found.rotation,
                };
                (track, id, area)
            })
            .collect();
        self.set_image(Some(to_render_image(rendered.frame)), cx);
    }

    fn set_image(&mut self, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(old) = std::mem::replace(&mut self.image, image) {
            cx.drop_image(old, None);
        }
        cx.notify();
    }

    fn request_frame(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let project = self.project.read(cx);
        if project.duration() <= 0.0 {
            self.last_request = None;
            self.boxes.clear();
            self.grab = None;
            if self.image.is_some() {
                self.set_image(None, cx);
            }
            return;
        }
        let at = project.playhead;
        let items: Vec<_> = [TextTrack::Captions, TextTrack::Texts]
            .into_iter()
            .flat_map(|track| project.track(track).active_at(at).map(move |item| (track, item.clone())))
            .collect();
        let tool = tool_clip(project);
        let crops = matches!(tool, Some((PreviewTool::Crop, ..)));
        let plays = project.plays_on() && !crops;
        let stretch = if plays { Stretch::around(&project.video, at, project.duration()) } else { None };
        let Moment { plan, overlays } =
            stretch.as_ref().map_or_else(|| Moment::of(&project.video, at), |stretch| stretch.now().clone());
        let mut request = FrameRequest {
            plan,
            overlays,
            stretch,
            // Without them the same picture isn't drawn again.
            time: if items.is_empty() { 0.0 } else { at },
            items,
            size: preview_size(project.video.output_size(), self.zoom.is_some_and(|zoom| zoom > 0.7), self.half),
        };
        if let Some((PreviewTool::Crop, clip, _)) = tool {
            show_whole(project, clip, &mut request);
        }
        if self.last_request.as_ref() != Some(&request) {
            self.frames.request(request.clone());
            self.last_request = Some(request);
        }
    }

    fn set_zoom(&mut self, zoom: Option<f32>, cx: &mut Context<Self>) {
        self.zoom = zoom.map(|zoom| zoom.clamp(MIN_ZOOM, MAX_ZOOM));
        self.pan = (0.0, 0.0);
        self.request_frame(cx);
    }

    /// Moves the zoomed frame, always leaving some of it in sight.
    fn set_pan(&mut self, pan: (f32, f32), scale: f32, cx: &mut Context<Self>) {
        let output = self.project.read(cx).video.output_size();
        let stage = self.view.get().stage.size;
        let along = |pan: f32, side: u32, room: Pixels| {
            let most = ((side as f32 * scale - f32::from(room)) / 2.0 + 60.0).max(0.0);
            pan.clamp(-most, most)
        };
        self.pan = (along(pan.0, output.0, stage.width), along(pan.1, output.1, stage.height));
        cx.notify();
    }

    fn scrolled(&mut self, event: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read(cx).ui.fullscreen {
            return;
        }
        let delta = event.delta.pixel_delta(px(20.));
        let view = self.view.get();
        if event.modifiers.secondary() {
            let factor = window.scale_factor();
            let zoom = view.scale * factor * (f32::from(delta.y) / 320.0).exp();
            let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
            // What is under the mouse stays there.
            let spot = view.spot(event.position);
            let output = self.project.read(cx).video.output_size();
            let scale = zoom / factor;
            let along = |at: Pixels, from: Pixels, room: Pixels, spot: f32, side: u32| {
                f32::from(at - from) - spot * scale - (f32::from(room) - side as f32 * scale) / 2.0
            };
            let stage = view.stage;
            let pan = (
                along(event.position.x, stage.left(), stage.size.width, spot.0, output.0),
                along(event.position.y, stage.top(), stage.size.height, spot.1, output.1),
            );
            self.zoom = Some(zoom);
            self.set_pan(pan, scale, cx);
            self.request_frame(cx);
        } else if self.zoom.is_some() {
            let pan = (self.pan.0 + f32::from(delta.x), self.pan.1 + f32::from(delta.y));
            self.set_pan(pan, view.scale, cx);
        }
    }

    /// Any move in the window: goes on with a drag.
    fn mouse_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.position != self.mouse.0 {
            self.mouse = (event.position, Instant::now());
            if self.project.read(cx).ui.fullscreen {
                self.watch_mouse(cx);
            }
        }
        if let Some((from, pan)) = self.panning {
            if event.pressed_button != Some(MouseButton::Middle) {
                self.panning = None;
                return cx.notify();
            }
            let gone = event.position - from;
            let pan = (pan.0 + f32::from(gone.x), pan.1 + f32::from(gone.y));
            return self.set_pan(pan, self.view.get().scale, cx);
        }
        if self.grab.is_some() {
            if event.pressed_button == Some(MouseButton::Left) {
                self.drag(event, cx);
            } else {
                self.release(cx);
            }
        }
    }

    fn mouse_over(&mut self, position: Point<Pixels>, over: bool, cx: &mut Context<Self>) {
        if self.grab.is_some() || self.panning.is_some() {
            return;
        }
        let project = self.project.read(cx);
        let hover = if over && !project.ui.fullscreen && !cx.has_active_drag() {
            self.hover_at(project, position, &self.view.get())
        } else {
            None
        };
        if hover != self.hover {
            self.hover = hover;
            cx.notify();
        }
    }

    /// Hides the full-screen controls once the mouse has rested a while.
    fn watch_mouse(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.idle) {
            cx.notify();
        }
        if std::mem::replace(&mut self.watching, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let done = this.update(cx, |this, cx| {
                    let project = this.project.read(cx);
                    let (fullscreen, playing) = (project.ui.fullscreen, project.is_playing());
                    let rested = this.mouse.1.elapsed() >= IDLE;
                    if fullscreen && !(playing && rested && this.menu.is_none()) {
                        return false;
                    }
                    this.watching = false;
                    this.idle = fullscreen;
                    cx.notify();
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    fn mouse_pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let project = self.project.read(cx);
        if project.ui.fullscreen {
            self.project.update(cx, |project, cx| {
                if event.click_count == 2 {
                    // The first click of the two already played or paused.
                    project.toggle_fullscreen(cx);
                }
                project.toggle_play(cx);
            });
        } else if project.duration() > 0.0 {
            self.press(event, cx);
        }
    }

    fn open_context_menu(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let project = self.project.read(cx);
        if project.ui.fullscreen || project.duration() <= 0.0 {
            return;
        }
        let entries = match self.select_under(event.position, cx) {
            Some(Subject::Clip(id)) => self.clip_entries(id, cx),
            Some(Subject::Item(track, id)) => self.item_entries(track, id, cx),
            None => {
                let this = cx.entity();
                vec![
                    ContextMenuItem::entry("Fit the panel").checked(self.zoom.is_none()).on_select(move |_, cx| {
                        this.update(cx, |this, cx| this.set_zoom(None, cx));
                    }),
                    self.entry("Save this frame as a picture", |project, cx| project.save_frame(cx)).icon(Icon::Image),
                ]
            }
        };
        self.context_menu.update(cx, |menu, cx| menu.show(entries, event.position, cx));
    }

    fn entry(
        &self,
        label: &'static str,
        action: impl Fn(&mut Project, &mut Context<Project>) + 'static,
    ) -> ContextMenuItem {
        let project = self.project.clone();
        ContextMenuItem::entry(label).on_select(move |_, cx| project.update(cx, |project, cx| action(project, cx)))
    }

    fn clip_entries(&self, id: ClipId, cx: &Context<Self>) -> Vec<ContextMenuItem> {
        let project = self.project.read(cx);
        let locked = project.video.is_locked(id);
        let look = project.look_now(id).unwrap_or_default();
        let mut entries = vec![self.entry("Crop", |project, cx| project.set_tool(PreviewTool::Crop, cx)).icon(Icon::Crop).disabled(locked)];
        if look.mask.is_some() {
            let mask = self.entry("Adjust the mask", |project, cx| project.set_tool(PreviewTool::Mask, cx)).icon(Icon::CircleDot);
            entries.push(mask.disabled(locked));
        }
        entries.push(ContextMenuItem::separator());
        // Overlays always fit: only the main track fills the frame.
        let fit = project.video.placed().find(|placed| placed.clip.id == id).map(|placed| placed.clip.fit);
        if let Some(fit) = fit {
            for (mode, label) in [(FitMode::Fit, "Fit in the frame"), (FitMode::Fill, "Fill the frame")] {
                let entry = self.entry(label, move |project, cx| project.set_fit(id, mode, cx));
                entries.push(entry.checked(fit == mode).disabled(locked));
            }
            entries.push(ContextMenuItem::separator());
        }
        let change = |icon, label, change: fn(&mut Look)| {
            self.entry(label, move |project, cx| project.edit_look(id, true, cx, change)).icon(icon).disabled(locked)
        };
        entries.extend([
            change(Icon::FlipHorizontal2, "Mirror", |look| look.flip_h = !look.flip_h),
            change(Icon::FlipVertical2, "Flip upside down", |look| look.flip_v = !look.flip_v),
            change(Icon::LocateFixed, "Center", |look| look.offset = (0.0, 0.0)),
            change(Icon::RotateCcw, "Reset size and place", |look| {
                (look.zoom, look.offset, look.rotation) = (1.0, (0.0, 0.0), 0.0);
            }),
            ContextMenuItem::separator(),
            self.entry("Duplicate", |project, cx| project.duplicate(cx)).icon(Icon::SquareStack).shortcut(with_command("D")),
            self.entry("Save this frame as a picture", |project, cx| project.save_frame(cx)).icon(Icon::Image),
            self.entry("Delete", |project, cx| project.delete_selected(cx))
                .icon(Icon::Trash2)
                .shortcut("Del")
                .variant(ContextMenuItemVariant::Destructive)
                .disabled(locked),
        ]);
        entries
    }

    fn item_entries(&self, track: TextTrack, id: CaptionId, cx: &Context<Self>) -> Vec<ContextMenuItem> {
        let free = self.project.read(cx).track(track).get(id).is_some_and(|item| item.anchor.is_some());
        let mut entries = vec![
            self.entry("Edit text", move |project, cx| project.edit_text(track, id, cx)).icon(Icon::Pencil),
            ContextMenuItem::separator(),
        ];
        if free {
            entries.push(self.entry("Center", move |project, cx| {
                project.checkpoint();
                project.track_mut(track).set_anchor(id, (0.5, 0.5));
                cx.notify();
            })
            .icon(Icon::LocateFixed));
        }
        entries.extend([
            self.entry("Reset size and turn", |project, cx| {
                project.checkpoint();
                project.change_style(crate::captions::StyleChange::Scale(1.0), false, cx);
                project.change_style(crate::captions::StyleChange::Rotation(0.0), false, cx);
            })
            .icon(Icon::RotateCcw),
            ContextMenuItem::separator(),
            self.entry("Duplicate", |project, cx| project.duplicate(cx)).icon(Icon::SquareStack).shortcut(with_command("D")),
            self.entry("Delete", |project, cx| project.delete_selected(cx))
                .icon(Icon::Trash2)
                .shortcut("Del")
                .variant(ContextMenuItemVariant::Destructive),
        ]);
        entries
    }

    /// Something from the browser dropped on the picture: texts and shapes
    /// go right there, effects and filters on the clip there.
    fn dropped(&mut self, item: &DragItem, window: &mut Window, cx: &mut Context<Self>) {
        let position = window.mouse_position();
        let output = self.project.read(cx).video.output_size();
        let spot = self.view.get().spot(position);
        let anchor = (spot.0 / output.0 as f32, spot.1 / output.1 as f32);
        let clip = self.clip_under(self.project.read(cx), position);
        let what = item.what;
        self.hover = None;
        self.project.update(cx, |project, cx| match what {
            Dragged::Text(preset) => {
                let id = project.add_styled_text(preset, None, cx);
                project.place_text(id, anchor, cx);
            }
            Dragged::Shape(kind) => {
                let id = project.add_shape(kind, None, cx);
                project.place_text(id, anchor, cx);
            }
            Dragged::Effect(_) | Dragged::Filter(_) if clip.is_some() => {
                let landing = Landing { place: DropPlace::Main, clip, time: project.playhead };
                project.drop_on_timeline(what, landing, cx);
            }
            _ => project.use_item(what, cx),
        });
    }

    /// What the crop or mask tool offers, over the picture.
    fn tool_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let colors = window.theme().colors;
        let (tool, clip, _) = tool_clip(self.project.read(cx))?;
        let (icon, name) = if tool == PreviewTool::Crop { (Icon::Crop, "Crop") } else { (Icon::CircleDot, "Mask") };
        let project = self.project.clone();
        Some(
            div().absolute().top(px(10.)).left_0().w_full().flex().justify_center().child(
                div()
                    .occlude()
                    .flex()
                    .items_center()
                    .gap_1()
                    .p_1()
                    .pl_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.popover)
                    .text_color(colors.popover_foreground)
                    .text_xs()
                    .shadow_lg()
                    .child(icon_view(icon, 14., colors.muted_foreground))
                    .child(div().mr_2().child(name))
                    .child(
                        Button::new("tool-reset", "Reset")
                            .size(ButtonSize::XSmall)
                            .variant(ButtonVariant::Ghost)
                            .on_click(move |_, _, cx| {
                                project.update(cx, |project, cx| {
                                    project.edit_look(clip, true, cx, |look| match tool {
                                        PreviewTool::Crop => look.crop = Crop::default(),
                                        _ => look.mask = look.mask.map(|mask| editor::mask::Mask::new(mask.shape)),
                                    })
                                })
                            }),
                    )
                    .child(
                        Button::new("tool-done", "Done")
                            .size(ButtonSize::XSmall)
                            .tooltip("Back to moving")
                            .keys("Esc")
                            .on_click(crate::panels::on_project(&self.project, |project, cx| {
                                project.set_tool(PreviewTool::Move, cx)
                            })),
                    ),
            ),
        )
    }

    /// The size, angle or place while dragging, by the mouse.
    fn note(&self, window: &Window) -> Option<gpui::Div> {
        let colors = window.theme().colors;
        let text = self.grab.as_ref().filter(|grab| grab.moved)?.note.clone()?;
        let stage = self.view.get().stage;
        let at = self.mouse.0 - stage.origin;
        let left = at.x.min(stage.size.width - px(110.)).max(px(4.));
        let top = (at.y + px(18.)).min(stage.size.height - px(28.)).max(px(4.));
        Some(
            div()
                .absolute()
                .left(left + px(12.))
                .top(top)
                .px_1p5()
                .py_0p5()
                .rounded(px(5.))
                .bg(colors.popover)
                .border_1()
                .border_color(colors.border)
                .text_color(colors.popover_foreground)
                .text_xs()
                .shadow_md()
                .child(text),
        )
    }

    /// Says why the picture is black when its file is gone.
    fn missing(&self, window: &Window, cx: &Context<Self>) -> Option<gpui::Div> {
        let project = self.project.read(cx);
        let lost = clips_shown(&project.video, project.playhead)
            .into_iter()
            .filter_map(|clip| project.clip_media(clip))
            .find(|media| project.missing.contains(media))?;
        let name = project.video.asset(lost)?.name.clone();
        let colors = window.theme().colors;
        Some(
            div().absolute().bottom(px(10.)).left_0().w_full().flex().justify_center().child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .max_w(gpui::relative(0.9))
                    .px_3()
                    .py_1p5()
                    .rounded(px(8.))
                    .bg(colors.popover)
                    .border_1()
                    .border_color(colors.border)
                    .text_color(colors.popover_foreground)
                    .text_xs()
                    .child(icon_view(Icon::TriangleAlert, 14., colors.destructive))
                    .child(one_line(format!("File not found: {name}"))),
            ),
        )
    }
}

/// Shows all of a clip's picture in a request, to choose its crop.
fn show_whole(project: &Project, clip: ClipId, request: &mut FrameRequest) {
    let whole = |look: &mut Look| *look = uncropped(*look);
    if project.video.lane_clip(clip).is_none() {
        match &mut request.plan {
            FramePlan::Black => {}
            FramePlan::Single(source) => whole(&mut source.look),
            FramePlan::Blend { from, to, .. } => {
                for source in [from, to].into_iter().flatten() {
                    whole(&mut source.look);
                }
            }
        }
        return;
    }
    // Overlays come in the order of the clips shown, after the main one.
    let shown = clips_shown(&project.video, project.playhead);
    let mut overlays = shown.into_iter().filter(|id| project.video.lane_clip(*id).is_some());
    let index = overlays.position(|id| id == clip);
    if let Some(Overlay { source, .. }) = index.and_then(|index| request.overlays.get_mut(index)) {
        whole(&mut source.look);
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let project = self.project.read(cx);
        let (empty, fullscreen) = (project.duration() <= 0.0, project.ui.fullscreen);
        let accent = window.theme().colors.primary;
        let controls = !(fullscreen && self.idle && project.is_playing());
        let transport = controls.then(|| self.transport(window, cx));
        let hint = if fullscreen { "Press Esc to go back" } else { "Drop a video here, or add one from the media library" };
        let picture = if empty {
            empty_state(Icon::Clapperboard, "Nothing to play yet", hint, window)
                .size_full()
                .when(fullscreen, |this| this.text_color(gpui::white()))
                .into_any_element()
        } else {
            self.stage(cx).into_any_element()
        };
        let extras = (!empty && !fullscreen)
            .then(|| [self.tool_bar(window, cx), self.note(window), self.missing(window, cx)]);
        let stage = div()
            .id("preview-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_pressed))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::open_context_menu))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if this.zoom.is_some() {
                        this.panning = Some((event.position, this.pan));
                        cx.notify();
                    }
                }),
            )
            .on_scroll_wheel(cx.listener(Self::scrolled))
            .drag_over::<DragItem>(move |style, _, _, _| style.border_2().border_color(accent).rounded(px(8.)))
            .on_drop(cx.listener(Self::dropped))
            .child(self.measure(cx))
            .child(picture)
            .children(extras.into_iter().flatten().flatten());
        let panel = if fullscreen { div().relative().size_full().bg(gpui::black()) } else { card(window) };
        panel.flex().flex_col().child(stage).children(transport).child(self.context_menu.clone())
    }
}
