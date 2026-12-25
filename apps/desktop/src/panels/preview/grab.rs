//! What the mouse does to the picture: picking things in it, moving,
//! resizing and turning them, and the crop and mask being drawn on a clip.

use gpui::{Context, CursorStyle, MouseDownEvent, MouseMoveEvent, Pixels, Point, SharedString, px};

use super::geometry::{
    Area, Guide, Spot, clips_shown, direction, mask_area, mirrored, picture_area, settle, settle_turn, turn_between,
};
use super::{Preview, View};
use crate::captions::{CaptionId, CaptionPosition, MAX_TEXT_SCALE, MIN_TEXT_SCALE, SelectMode, Shape, StyleChange};
use crate::look::{Crop, Look, MAX_ZOOM, MIN_ZOOM};
use crate::project::{PreviewTool, Project, TextTrack};
use crate::video_track::ClipId;
use editor::mask::{Mask, MaskShape};

/// Pixels the mouse goes before a press becomes a drag.
const DRAG_START: f32 = 3.0;
/// How near things settle on a line, in pixels.
const SETTLE: f32 = 7.0;
/// How far from a handle still takes it, in pixels.
const REACH: f32 = 10.0;
/// From the edge of a box to its turning handle, in pixels.
const TURN_GAP: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Subject {
    Clip(ClipId),
    Item(TextTrack, CaptionId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Handle {
    Body,
    /// From the top left, clockwise.
    Corner(usize),
    /// From the top, clockwise.
    Side(usize),
    Turn,
}

/// What a box with handles changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Target {
    Place(Subject),
    Crop(ClipId),
    Mask(ClipId),
}

/// The box with handles, and which handles it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Held {
    pub target: Target,
    pub area: Area,
    corners: bool,
    /// Top and bottom; left and right.
    sides: (bool, bool),
    turns: bool,
}

/// What the mouse is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hover {
    Handle(Handle),
    Thing(Subject),
}

/// A drag under way (or a press that may become one).
pub(super) struct Grab {
    held: Held,
    handle: Handle,
    origin: Point<Pixels>,
    /// Where the press was, in the frame.
    from: Spot,
    /// The clip's look, or the item's scale, turn and shape, at the start.
    look: Look,
    item: (f32, f32, Option<Shape>),
    /// Everything that moves along, and where its center was, in frame
    /// widths and heights (for clips, their look's offset).
    group: Vec<(Subject, Spot)>,
    /// The pointer's last direction, and how far it went around in all.
    turned: (f32, f32),
    pub moved: bool,
    /// Selected alone if the mouse goes up without a drag.
    click: Option<Subject>,
    pub guides: Vec<Guide>,
    pub note: Option<SharedString>,
}

impl Held {
    /// Where its handles are, in the frame.
    pub fn handles(&self, view: &View) -> Vec<(Handle, Spot)> {
        let mut handles = Vec::new();
        let (w, h) = (self.area.size.0 / 2.0, self.area.size.1 / 2.0);
        if self.turns {
            let gap = TURN_GAP / view.scale;
            // Below; above, or inside at the top (captions sit at the
            // bottom), where that is out of sight.
            let places = [h + gap, -h - gap, gap - h].map(|y| self.area.spot((0.0, y)));
            let seen = places.into_iter().find(|spot| view.shows(*spot));
            handles.push((Handle::Turn, seen.unwrap_or(places[2])));
        }
        // On something small they would only be in each other's way.
        let roomy = |length: f32| length * view.scale > 34.0;
        let sides = [(0.0, -h), (w, 0.0), (0.0, h), (-w, 0.0)];
        for (index, side) in sides.into_iter().enumerate() {
            let (on, along) =
                if index % 2 == 0 { (self.sides.0, self.area.size.0) } else { (self.sides.1, self.area.size.1) };
            if on && (roomy(along) || !self.corners) {
                handles.push((Handle::Side(index), self.area.spot(side)));
            }
        }
        if self.corners {
            handles.extend(self.area.corners().into_iter().enumerate().map(|(index, at)| (Handle::Corner(index), at)));
        }
        handles
    }

    fn handle_at(&self, spot: Spot, view: &View) -> Option<Handle> {
        let far = |at: Spot| (at.0 - spot.0).hypot(at.1 - spot.1) * view.scale;
        self.handles(view)
            .into_iter()
            .map(|(handle, at)| (handle, far(at)))
            .filter(|(_, far)| *far <= REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(handle, _)| handle)
    }

    /// The arrows that show which way a handle goes.
    pub fn cursor(&self, handle: Handle) -> CursorStyle {
        let way = match handle {
            Handle::Body => return CursorStyle::OpenHand,
            Handle::Turn => return CursorStyle::PointingHand,
            Handle::Corner(0 | 2) => 45.0,
            Handle::Corner(_) => 135.0,
            Handle::Side(0 | 2) => 90.0,
            Handle::Side(_) => 0.0,
        };
        match ((way + self.area.rotation).rem_euclid(180.0) / 45.0).round() as u32 {
            // macOS has these two only for itself, and the App Store checks.
            1 | 3 if cfg!(feature = "mac-store") => CursorStyle::Crosshair,
            1 => CursorStyle::ResizeUpLeftDownRight,
            2 => CursorStyle::ResizeUpDown,
            3 => CursorStyle::ResizeUpRightDownLeft,
            _ => CursorStyle::ResizeLeftRight,
        }
    }
}

/// The crop as seen: mirrored along with the picture. Left, top, right and
/// bottom edges, in fractions of the whole picture.
fn crop_edges(crop: Crop, look: &Look) -> [f32; 4] {
    let (mut left, mut right) = (crop.left, crop.right);
    let (mut top, mut bottom) = (crop.top, crop.bottom);
    if look.flip_h {
        std::mem::swap(&mut left, &mut right);
    }
    if look.flip_v {
        std::mem::swap(&mut top, &mut bottom);
    }
    [left, top, 1.0 - right, 1.0 - bottom]
}

fn crop_from([left, top, right, bottom]: [f32; 4], look: &Look) -> Crop {
    let mut crop = Crop { left, right: 1.0 - right, top, bottom: 1.0 - bottom };
    if look.flip_h {
        std::mem::swap(&mut crop.left, &mut crop.right);
    }
    if look.flip_v {
        std::mem::swap(&mut crop.top, &mut crop.bottom);
    }
    crop
}

/// The edges after dragging a handle by (`x`, `y`) fractions of the picture.
fn drag_edges(edges: [f32; 4], handle: Handle, x: f32, y: f32) -> [f32; 4] {
    let [mut left, mut top, mut right, mut bottom] = edges;
    // `clamp` would panic if rounding left the ends the wrong way around.
    let within = |value: f32, low: f32, high: f32| value.min(high).max(low);
    if handle == Handle::Body {
        let (x, y) = (within(x, -left, 1.0 - right), within(y, -top, 1.0 - bottom));
        return [left + x, top + y, right + x, bottom + y];
    }
    let least = Crop::MIN_LEFT;
    if matches!(handle, Handle::Corner(0 | 3) | Handle::Side(3)) {
        left = within(left + x, 0.0, right - least);
    }
    if matches!(handle, Handle::Corner(1 | 2) | Handle::Side(1)) {
        right = within(right + x, left + least, 1.0);
    }
    if matches!(handle, Handle::Corner(0 | 1) | Handle::Side(0)) {
        top = within(top + y, 0.0, bottom - least);
    }
    if matches!(handle, Handle::Corner(2 | 3) | Handle::Side(2)) {
        bottom = within(bottom + y, top + least, 1.0);
    }
    [left, top, right, bottom]
}

/// Full size is easy to come back to.
fn settle_scale(scale: f32) -> f32 {
    if (scale - 1.0).abs() < 0.02 { 1.0 } else { scale }
}

fn percent(value: f32) -> SharedString {
    format!("{:.0}%", value * 100.0).into()
}

fn degrees(value: f32) -> SharedString {
    format!("{value:.0}°").into()
}

/// The clip being cropped or masked, if the tool in hand has one.
pub(super) fn tool_clip(project: &Project) -> Option<(PreviewTool, ClipId, Look)> {
    let tool = project.ui.tool;
    let items = project.texts.selection_len() + project.captions.selection_len();
    if tool == PreviewTool::Move || items > 0 || project.ui.fullscreen || project.is_playing() {
        return None;
    }
    let clip = project.picture_target()?;
    if project.video.is_locked(clip) || !clips_shown(&project.video, project.playhead).contains(&clip) {
        return None;
    }
    let look = project.look_now(clip)?;
    (tool == PreviewTool::Crop || look.mask.is_some()).then_some((tool, clip, look))
}

/// A look with the whole picture showing, for choosing what to cut off.
pub(super) fn uncropped(look: Look) -> Look {
    Look { crop: Crop::default(), mask: None, ..look }
}

impl Preview {
    /// Everything that can be picked in the frame now, lowest first.
    fn things(&self, project: &Project) -> Vec<(Subject, Area)> {
        let clips = clips_shown(&project.video, project.playhead).into_iter().filter_map(|id| {
            let look = project.look_now(id)?;
            Some((Subject::Clip(id), picture_area(&project.video, id, &look)?))
        });
        let items = self.boxes.iter().filter(|(track, id, _)| project.track(*track).get(*id).is_some());
        clips.chain(items.map(|(track, id, area)| (Subject::Item(*track, *id), *area))).collect()
    }

    pub(super) fn area_of(&self, project: &Project, subject: Subject) -> Option<Area> {
        self.things(project).into_iter().find(|(found, _)| *found == subject).map(|(_, area)| area)
    }

    /// The boxes of what is selected.
    pub(super) fn selected_areas(&self, project: &Project) -> Vec<Area> {
        let things = self.things(project).into_iter();
        things.filter(|(subject, _)| is_selected(project, *subject)).map(|(_, area)| area).collect()
    }

    /// The topmost thing at a spot.
    fn thing_at(&self, project: &Project, spot: Spot, view: &View) -> Option<(Subject, Area)> {
        let slop = 4.0 / view.scale;
        self.things(project).into_iter().rev().find(|(subject, area)| {
            area.contains(spot, if matches!(subject, Subject::Item(..)) { slop } else { 0.0 })
        })
    }

    /// The box with handles: the crop or mask, or the one thing selected.
    pub(super) fn held(&self, project: &Project) -> Option<Held> {
        if project.ui.fullscreen {
            return None;
        }
        if let Some((tool, id, look)) = tool_clip(project) {
            if tool == PreviewTool::Crop {
                let whole = picture_area(&project.video, id, &uncropped(look))?;
                let [left, top, right, bottom] = crop_edges(look.crop, &look);
                let middle = ((left + right) / 2.0 - 0.5, (top + bottom) / 2.0 - 0.5);
                let area = Area {
                    center: whole.spot((middle.0 * whole.size.0, middle.1 * whole.size.1)),
                    size: ((right - left) * whole.size.0, (bottom - top) * whole.size.1),
                    rotation: whole.rotation,
                };
                return Some(Held { target: Target::Crop(id), area, corners: true, sides: (true, true), turns: false });
            }
            let mask = look.mask?;
            let area = mask_area(&picture_area(&project.video, id, &look)?, &look, &mask);
            let sized = !matches!(mask.shape, MaskShape::Linear | MaskShape::Mirror);
            let sides = (mask.shape != MaskShape::Linear, sized);
            return Some(Held { target: Target::Mask(id), area, corners: sized, sides, turns: true });
        }
        if project.selection_len() != 1 || project.is_playing() {
            return None;
        }
        let (subject, area) = self.things(project).into_iter().find(|(subject, _)| is_selected(project, *subject))?;
        let shaped = match subject {
            Subject::Clip(id) if project.video.is_locked(id) => return None,
            Subject::Clip(_) => false,
            Subject::Item(track, id) => project.track(track).get(id)?.shape.is_some(),
        };
        Some(Held { target: Target::Place(subject), area, corners: true, sides: (shaped, shaped), turns: true })
    }

    pub(super) fn hover_at(&self, project: &Project, position: Point<Pixels>, view: &View) -> Option<Hover> {
        let spot = view.spot(position);
        if let Some(held) = self.held(project) {
            if let Some(handle) = held.handle_at(spot, view) {
                return Some(Hover::Handle(handle));
            }
            if !matches!(held.target, Target::Place(_)) {
                return held.area.contains(spot, 6.0 / view.scale).then_some(Hover::Handle(Handle::Body));
            }
        }
        self.thing_at(project, spot, view).map(|(subject, _)| Hover::Thing(subject))
    }

    /// The left button went down on the picture.
    pub(super) fn press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let view = self.view.get();
        let spot = view.spot(event.position);
        let project = self.project.read(cx);
        let held = self.held(project);
        if let Some(held) = held {
            let handle = held.handle_at(spot, &view);
            let tool = !matches!(held.target, Target::Place(_));
            let inside = tool && held.area.contains(spot, 6.0 / view.scale);
            if let Some(handle) = handle.or(inside.then_some(Handle::Body)) {
                return self.take(held, handle, event, None, cx);
            }
            if tool {
                return;
            }
        }

        let top = self.thing_at(project, spot, &view);
        let mode = SelectMode::from_modifiers(event.modifiers.shift, event.modifiers.secondary());
        if mode != SelectMode::Replace {
            if let Some((subject, _)) = top {
                self.project.update(cx, |project, cx| press(project, subject, SelectMode::Toggle, cx));
            }
            return;
        }
        // Something selected can be dragged from under others, unless it is
        // what is in the background.
        let selected = self.things(project).into_iter().rev().find(|(subject, area)| {
            is_selected(project, *subject)
                && area.contains(spot, 0.0)
                && top.is_none_or(|(_, top)| area.surface() <= top.surface())
        });
        let Some((subject, area)) = selected.or(top) else {
            return self.project.update(cx, |project, cx| project.clear_selection(cx));
        };
        if event.click_count == 2
            && let Subject::Item(track, id) = subject
        {
            return self.project.update(cx, |project, cx| project.edit_text(track, id, cx));
        }
        self.project.update(cx, |project, cx| press(project, subject, SelectMode::Replace, cx));
        let locked = matches!(subject, Subject::Clip(id) if self.project.read(cx).video.is_locked(id));
        if !locked {
            let held =
                Held { target: Target::Place(subject), area, corners: false, sides: (false, false), turns: false };
            self.take(held, Handle::Body, event, top.map(|(subject, _)| subject), cx);
        }
    }

    fn take(
        &mut self,
        held: Held,
        handle: Handle,
        event: &MouseDownEvent,
        click: Option<Subject>,
        cx: &mut Context<Self>,
    ) {
        let from = self.view.get().spot(event.position);
        let project = self.project.read(cx);
        let (mut look, mut item) = (Look::default(), (1.0, 0.0, None));
        match held.target {
            Target::Crop(id) | Target::Mask(id) | Target::Place(Subject::Clip(id)) => {
                look = project.look_now(id).unwrap_or_default();
            }
            Target::Place(Subject::Item(track, id)) => {
                if let Some(found) = project.track(track).get(id) {
                    item = (found.style.scale, found.style.rotation, found.shape);
                }
            }
        }
        self.grab = Some(Grab {
            held,
            handle,
            origin: event.position,
            from,
            look,
            item,
            group: self.group(project),
            turned: (direction(held.area.center, from), 0.0),
            moved: false,
            click,
            guides: Vec::new(),
            note: None,
        });
        cx.notify();
    }

    /// What is selected and can be moved, with where it is.
    fn group(&self, project: &Project) -> Vec<(Subject, Spot)> {
        let (width, height) = project.video.output_size();
        self.things(project)
            .into_iter()
            .filter(|(subject, _)| is_selected(project, *subject))
            .filter_map(|(subject, area)| match subject {
                Subject::Clip(id) if project.video.is_locked(id) => None,
                Subject::Clip(id) => Some((subject, project.look_now(id)?.offset)),
                Subject::Item(track, id) => {
                    // Captions keep to their three places.
                    project.track(track).get(id)?.anchor?;
                    Some((subject, (area.center.0 / width as f32, area.center.1 / height as f32)))
                }
            })
            .collect()
    }

    pub(super) fn drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let view = self.view.get();
        let Some(mut grab) = self.grab.take() else {
            return;
        };
        let gone = event.position - grab.origin;
        if !grab.moved && f32::from(gone.x).hypot(f32::from(gone.y)) < DRAG_START {
            self.grab = Some(grab);
            return;
        }
        let first = !std::mem::replace(&mut grab.moved, true);
        let output = self.project.read(cx).video.output_size();
        let frame = (output.0 as f32, output.1 as f32);
        self.project.update(cx, |project, cx| {
            if first {
                project.checkpoint();
                // Plain text is kept inside the frame, turned or resized
                // text isn't: it must not jump to where it was put.
                if grab.handle != Handle::Body {
                    place(project, &grab.group, (0.0, 0.0), cx);
                }
            }
            let spot = view.spot(event.position);
            let free = event.modifiers.secondary();
            match grab.held.target {
                Target::Place(subject) => {
                    grab.place(project, subject, spot, frame, SETTLE / view.scale, event.modifiers.shift, free, cx)
                }
                Target::Crop(id) => grab.crop(project, id, spot, cx),
                Target::Mask(id) => {
                    grab.mask(project, id, spot, SETTLE / view.scale, event.modifiers.shift, free, cx)
                }
            }
        });
        self.grab = Some(grab);
        cx.notify();
    }

    /// The mouse button went up.
    pub(super) fn release(&mut self, cx: &mut Context<Self>) {
        let Some(grab) = self.grab.take() else {
            return;
        };
        if let Some(subject) = grab.click.filter(|_| !grab.moved) {
            self.project.update(cx, |project, cx| match subject {
                Subject::Clip(id) => project.select_clip(id, cx),
                Subject::Item(track, id) => project.select_only_item(track, id, cx),
            });
        }
        cx.notify();
    }

    /// Moves what is selected by whole pixels of the project's frame.
    pub(super) fn nudge_place(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        let (width, height) = project.video.output_size();
        let group = self.group(project);
        if group.is_empty() || project.ui.fullscreen {
            return;
        }
        self.project.update(cx, |project, cx| {
            project.checkpoint_coalesced("nudge-place".into());
            place(project, &group, (x / width as f32, y / height as f32), cx);
        });
    }

    /// The right button went down: selects what is there, if it isn't.
    pub(super) fn select_under(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> Option<Subject> {
        let view = self.view.get();
        let (subject, _) = self.thing_at(self.project.read(cx), view.spot(position), &view)?;
        self.project.update(cx, |project, cx| press(project, subject, SelectMode::Replace, cx));
        Some(subject)
    }

    /// The clip at a place in the window, for what is dropped there.
    pub(super) fn clip_under(&self, project: &Project, position: Point<Pixels>) -> Option<ClipId> {
        let view = self.view.get();
        let spot = view.spot(position);
        self.things(project).into_iter().rev().find_map(|(subject, area)| match subject {
            Subject::Clip(id) if area.contains(spot, 0.0) => Some(id),
            _ => None,
        })
    }
}

fn is_selected(project: &Project, subject: Subject) -> bool {
    match subject {
        Subject::Clip(id) => project.video.is_selected(id),
        Subject::Item(track, id) => project.track(track).is_selected(id),
    }
}

fn press(project: &mut Project, subject: Subject, mode: SelectMode, cx: &mut Context<Project>) {
    match subject {
        Subject::Clip(id) => project.press_clip(id, mode, cx),
        Subject::Item(track, id) => {
            project.select_item(track, id, mode, cx);
        }
    }
}

/// Puts a group where it was plus `by`, in frame widths and heights.
fn place(project: &mut Project, group: &[(Subject, Spot)], by: Spot, cx: &mut Context<Project>) {
    for (subject, from) in group {
        let to = (from.0 + by.0, from.1 + by.1);
        match *subject {
            Subject::Clip(id) => project.edit_look(id, false, cx, |look| look.offset = to),
            Subject::Item(track, id) => project.track_mut(track).set_anchor(id, to),
        }
    }
    cx.notify();
}

impl Grab {
    pub fn handle(&self) -> Handle {
        self.handle
    }

    pub fn held(&self) -> &Held {
        &self.held
    }

    /// How many times farther from the center the pointer is now.
    fn growth(&self, spot: Spot) -> f32 {
        let far = |spot: Spot| (spot.0 - self.held.area.center.0).hypot(spot.1 - self.held.area.center.1);
        far(spot) / far(self.from).max(1.0)
    }

    /// Degrees turned since the press, counting whole turns.
    fn turn(&mut self, spot: Spot) -> f32 {
        let now = direction(self.held.area.center, spot);
        self.turned = (now, self.turned.1 + turn_between(self.turned.0, now));
        self.turned.1
    }

    /// How far the mouse went from the box's center along its own sides,
    /// now and at the press.
    fn across(&self, spot: Spot) -> (Spot, Spot) {
        (self.held.area.local(spot), self.held.area.local(self.from))
    }

    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        project: &mut Project,
        subject: Subject,
        spot: Spot,
        frame: Spot,
        slack: f32,
        shift: bool,
        free: bool,
        cx: &mut Context<Project>,
    ) {
        match self.handle {
            Handle::Body => self.move_by(project, subject, spot, frame, slack, shift, free, cx),
            Handle::Corner(_) => match subject {
                Subject::Clip(id) => {
                    let zoom = settle_scale((self.look.zoom * self.growth(spot)).clamp(MIN_ZOOM, MAX_ZOOM));
                    project.edit_look(id, false, cx, |look| look.zoom = zoom);
                    self.note = Some(percent(zoom));
                }
                Subject::Item(..) => {
                    let scale = (self.item.0 * self.growth(spot)).clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE);
                    let scale = settle_scale(scale);
                    project.change_style(StyleChange::Scale(scale), false, cx);
                    self.note = Some(percent(scale));
                }
            },
            Handle::Side(index) => {
                let Some(shape) = self.item.2 else {
                    return;
                };
                let (now, before) = self.across(spot);
                // Both sides move, so it grows by twice as much.
                let grown = |now: f32, before: f32| 2.0 * (now.abs() - before.abs()) / self.item.0 / frame.1;
                let (mut width, mut height) = (shape.width, shape.height);
                if index % 2 == 0 {
                    height += grown(now.1, before.1);
                } else {
                    width += grown(now.0, before.0);
                }
                let least = editor::shape::MIN_SHAPE_SIDE;
                let (width, height) = (width.max(least), height.max(least));
                project.change_style(StyleChange::ShapeSize(width, height), false, cx);
                self.note = Some(format!("{:.0} × {:.0}", width * frame.1, height * frame.1).into());
            }
            Handle::Turn => {
                let start = if matches!(subject, Subject::Clip(_)) { self.look.rotation } else { self.item.1 };
                let rotation = start + self.turn(spot);
                let rotation = if free { rotation } else { settle_turn(rotation, shift) };
                match subject {
                    Subject::Clip(id) => project.edit_look(id, false, cx, |look| look.rotation = rotation),
                    Subject::Item(..) => project.change_style(StyleChange::Rotation(rotation), false, cx),
                }
                self.note = Some(degrees(rotation));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn move_by(
        &mut self,
        project: &mut Project,
        subject: Subject,
        spot: Spot,
        frame: Spot,
        slack: f32,
        shift: bool,
        free: bool,
        cx: &mut Context<Project>,
    ) {
        if let Subject::Item(track, id) = subject
            && project.track(track).get(id).is_some_and(|item| item.anchor.is_none())
        {
            let position = match spot.1 / frame.1 {
                y if y < 1.0 / 3.0 => CaptionPosition::Top,
                y if y < 2.0 / 3.0 => CaptionPosition::Middle,
                _ => CaptionPosition::Bottom,
            };
            if project.track(track).get(id).is_some_and(|item| item.style.position != position) {
                project.change_style(StyleChange::Position(position), false, cx);
            }
            self.note = Some(position.label().into());
            return;
        }
        let mut by = (spot.0 - self.from.0, spot.1 - self.from.1);
        if shift {
            if by.0.abs() > by.1.abs() { by.1 = 0.0 } else { by.0 = 0.0 }
        }
        self.guides.clear();
        if !free {
            let start = self.held.area.center;
            let wanted = (start.0 + by.0, start.1 + by.1);
            let (center, guides) = settle(wanted, self.held.area.reach(), frame, slack);
            by = (center.0 - start.0, center.1 - start.1);
            self.guides = guides;
        }
        place(project, &self.group, (by.0 / frame.0, by.1 / frame.1), cx);
    }

    fn crop(&mut self, project: &mut Project, id: ClipId, spot: Spot, cx: &mut Context<Project>) {
        let Some(whole) = picture_area(&project.video, id, &uncropped(self.look)) else {
            return;
        };
        let (now, before) = (whole.local(spot), whole.local(self.from));
        let by = ((now.0 - before.0) / whole.size.0, (now.1 - before.1) / whole.size.1);
        let edges = drag_edges(crop_edges(self.look.crop, &self.look), self.handle, by.0, by.1);
        let crop = crop_from(edges, &self.look);
        project.edit_look(id, false, cx, |look| look.crop = crop);
        let shape = project.clip_media(id).and_then(|media| project.video.asset(media)?.info.video);
        self.note = shape.map(|shape| {
            let kept = crop.kept();
            format!("{:.0} × {:.0}", shape.width as f32 * kept.0, shape.height as f32 * kept.1).into()
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn mask(
        &mut self,
        project: &mut Project,
        id: ClipId,
        spot: Spot,
        slack: f32,
        shift: bool,
        free: bool,
        cx: &mut Context<Project>,
    ) {
        let (Some(picture), Some(start)) = (picture_area(&project.video, id, &self.look), self.look.mask) else {
            return;
        };
        let flip = mirrored(&self.look);
        let mut mask = start;
        match self.handle {
            Handle::Body => {
                let to = (
                    self.held.area.center.0 + spot.0 - self.from.0,
                    self.held.area.center.1 + spot.1 - self.from.1,
                );
                let (x, y) = picture.local(to);
                let near = |value: f32| if !free && value.abs() < slack { 0.0 } else { value };
                mask.center =
                    (0.5 + near(x) * flip.0 / picture.size.0, 0.5 + near(y) * flip.1 / picture.size.1);
            }
            Handle::Corner(_) => {
                let growth = self.growth(spot);
                mask.size = (start.size.0 * growth, start.size.1 * growth);
            }
            Handle::Side(index) => {
                let short = picture.size.0.min(picture.size.1);
                let (now, before) = self.across(spot);
                if index % 2 == 0 {
                    mask.size.1 += 2.0 * (now.1.abs() - before.1.abs()) / short;
                } else {
                    mask.size.0 += 2.0 * (now.0.abs() - before.0.abs()) / short;
                }
            }
            Handle::Turn => {
                let rotation = start.rotation + self.turn(spot) * flip.0 * flip.1;
                mask.rotation = if free { rotation } else { settle_turn(rotation, shift) };
                self.note = Some(degrees(mask.rotation));
            }
        }
        // Never through zero, which would turn it inside out.
        mask.size = (mask.size.0.max(0.02), mask.size.1.max(0.02));
        let mask: Mask = mask;
        project.edit_look(id, false, cx, |look| look.mask = Some(mask));
    }
}

impl View {
    pub(super) fn spot(&self, position: Point<Pixels>) -> Spot {
        let from = position - self.origin;
        (f32::from(from.x) / self.scale, f32::from(from.y) / self.scale)
    }

    pub(super) fn point(&self, spot: Spot) -> Point<Pixels> {
        self.origin + gpui::point(px(spot.0 * self.scale), px(spot.1 * self.scale))
    }

    fn shows(&self, spot: Spot) -> bool {
        self.stage.dilate(px(-9.)).contains(&self.point(spot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_can_be_dragged_from_any_crop() {
        let handles = [Handle::Body].into_iter().chain((0..4).map(Handle::Corner)).chain((0..4).map(Handle::Side));
        for handle in handles {
            for step in 0..=950 {
                let cut = step as f32 / 1000.0;
                for crop in [
                    Crop { left: cut, top: cut, ..Crop::default() },
                    Crop { right: cut, bottom: cut, ..Crop::default() },
                    Crop { left: cut, right: 0.95 - cut, top: cut, bottom: 0.95 - cut },
                ] {
                    for by in [-2.0, -0.013, 0.013, 2.0] {
                        let edges = drag_edges(crop_edges(crop, &Look::default()), handle, by, by);
                        assert!(edges.iter().all(|edge| (-1e-6..=1.0 + 1e-6).contains(edge)), "{handle:?} {crop:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn cropping_keeps_something_and_stays_inside() {
        let whole = [0.0, 0.0, 1.0, 1.0];
        assert_eq!(drag_edges(whole, Handle::Corner(0), 0.2, 0.1), [0.2, 0.1, 1.0, 1.0]);
        assert_eq!(drag_edges(whole, Handle::Side(1), -2.0, 0.3), [0.0, 0.0, Crop::MIN_LEFT, 1.0]);
        let part = [0.25, 0.25, 0.75, 0.75];
        assert_eq!(drag_edges(part, Handle::Body, 0.5, -0.125), [0.5, 0.125, 1.0, 0.625]);
    }

    #[test]
    fn a_mirrored_picture_is_cropped_where_it_is_seen() {
        let look = Look { flip_h: true, ..Look::default() };
        let crop = Crop { left: 0.25, right: 0.0, top: 0.125, bottom: 0.0 };
        let edges = crop_edges(crop, &look);
        assert_eq!(edges, [0.0, 0.125, 0.75, 1.0]);
        assert_eq!(crop_from(edges, &look), crop);
    }
}
