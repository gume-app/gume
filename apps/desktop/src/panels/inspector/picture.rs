//! Where a clip's picture goes and what of it shows.

use gpui::{AnyElement, IntoElement, Window, prelude::*};

use super::Clips;
use super::controls::{Chip, Page, action, buttons, note, range, reset, shared};
use crate::assets::Icon;
use crate::components::{
    Button, ButtonSize, ButtonVariant, Section, Select, SelectOption, segmented, switch_row,
};
use crate::keyframes::{Easing, Property};
use crate::look::{BlendMode, ChromaKey, Crop, KeyColor, Look, MAX_ZOOM, MIN_ZOOM};
use crate::panels::fine_model;
use crate::project::{PreviewTool, Project};
use crate::video_track::{Background, ClipId, FitMode, VideoTrack};
use editor::cutout::{Cutout, Quality};
use editor::mask::{Mask, MaskShape};

pub(super) fn sections(page: Page, clips: &Clips, window: &mut Window) -> Vec<AnyElement> {
    let mut sections = vec![transform(page, clips, window), blend(page, clips, window), crop(page, clips, window)];
    sections.push(mask(page, clips, window));
    sections.push(people(page, clips, window));
    sections.push(green_screen(page, clips, window));
    let main: Vec<ClipId> =
        clips.pictures.iter().copied().filter(|id| page.project.video.background(*id).is_some()).collect();
    if !main.is_empty() {
        let set = page.project.video.background(main[0]) != Some(Background::Black);
        let id = clips.id;
        sections.push(
            folded("inspector-background", "Background", set)
                .children(background(page, "clip-background", main, window))
                .child(buttons([action("background-all", Icon::Layers, "Apply to all clips")
                    .on_click(page.click(move |project, cx| project.background_to_all(id, cx)))]))
                .into_any_element(),
        );
    }
    sections
}

/// A section that starts folded unless it is in use.
fn folded(id: &'static str, title: &'static str, used: bool) -> Section {
    let section = Section::new(id, title);
    if used { section } else { section.closed() }
}

/// An overlay's own scale, on top of which its look zooms.
fn base_scale(video: &VideoTrack, clip: ClipId) -> f32 {
    video.lane_clip(clip).map_or(1.0, |(_, clip)| clip.scale)
}

fn transform(page: Page, clips: &Clips, window: &mut Window) -> AnyElement {
    let (project, id) = (page.project, clips.id);
    let look = |id| project.look_now(id);
    let get = |get: fn(Look) -> f32| shared(&clips.pictures, |id| look(id).map(get));
    let keys = |property| match clips.all.len() {
        1 => Some(page.keys(id, property, window)),
        _ => None,
    };
    let scale = shared(&clips.pictures, |id| Some(look(id)?.zoom * base_scale(&project.video, id)));
    let mut section = Section::new("inspector-transform", "Transform").action(
        reset("reset-transform", "Back to where it was", clips.pictures.iter().any(|id| {
            look(*id).is_some_and(|look| !Look { opacity: 1.0, ..look }.in_place())
        }))
        .on_click(page.click(move |project, cx| {
            project.edit_looks(id, true, cx, |look| {
                (look.zoom, look.offset, look.rotation) = (1.0, (0.0, 0.0), 0.0);
                (look.flip_h, look.flip_v) = (false, false);
            })
        })),
    );

    let fits = shared(&clips.pictures, |id| {
        project.video.placed().find(|placed| placed.clip.id == id).map(|placed| placed.clip.fit)
    });
    if clips.pictures.iter().any(|id| project.video.clip_index(*id).is_some()) {
        let modes = [FitMode::Fit, FitMode::Fill];
        let selected = fits.and_then(|fit| modes.iter().position(|mode| *mode == fit));
        section = section.child(page.named("Framing", window).child(segmented(
            "fit",
            &["Fit".into(), "Fill".into()],
            selected,
            window,
            page.pick(move |project, index, cx| each(project, id, true, cx, |video, id| video.set_fit(id, modes[index]))),
        )));
    }
    section = section
        .child(page.slider(("scale", id), "Scale", scale, range(MIN_ZOOM, 3., 1.), keys(Property::Zoom), window, |row| {
            row.percent().limits(0.01, MAX_ZOOM).on_change(page.live(move |project, value: f32, begins, cx| {
                let project_look = |project: &mut Project, id: ClipId| {
                    let at = project.time_in(id);
                    if let Some(look) = project.video.look_at(id, at) {
                        let zoom = value / base_scale(&project.video, id);
                        project.video.set_look_at(id, Look { zoom, ..look }, at);
                    }
                };
                if begins {
                    project.checkpoint();
                }
                for id in project.with_selection(id) {
                    project_look(project, id);
                }
                cx.notify();
            }))
        }))
        .child({
            let change = page.live(move |project, (axis, value): (usize, f32), _, cx| {
                project.edit_looks(id, true, cx, |look| {
                    *(if axis == 0 { &mut look.offset.0 } else { &mut look.offset.1 }) = value;
                })
            });
            let change = std::rc::Rc::new(change);
            page.pair(
                ("position", id),
                "Position",
                ["X", "Y"],
                [get(|look| look.offset.0), get(|look| look.offset.1)],
                (-1.5, 1.5),
                keys(Property::Offset),
                window,
                move |axis, value, cx| change((axis, value), true, cx),
            )
        })
        .child(page.slider(
            ("rotation", id),
            "Rotation",
            get(|look| look.rotation),
            range(-180., 180., 0.),
            keys(Property::Rotation),
            window,
            |row| {
                let keyed = project.is_keyframed(id, Property::Rotation);
                // With keyframes it may go past half a turn, to spin.
                let most = if keyed { 3600. } else { 180. };
                row.unit("°").limits(-most, most).on_change(page.live(move |project, value: f32, begins, cx| {
                    // The far right is -180 too: stop just short of jumping there.
                    let value = if keyed { value } else { value.min(179.9) };
                    project.edit_looks(id, begins, cx, |look| look.rotation = value);
                }))
            },
        ));

    let turn = |by: f32| page.click(move |project, cx| project.edit_looks(id, true, cx, |look| look.rotation += by));
    let icon = |id, icon, name| {
        Button::icon(id, icon, name).size(ButtonSize::IconSmall).variant(ButtonVariant::Secondary)
    };
    let (flip_h, flip_v) =
        (shared(&clips.pictures, |id| Some(look(id)?.flip_h)), shared(&clips.pictures, |id| Some(look(id)?.flip_v)));
    let (mirror, flip) = (flip_h != Some(true), flip_v != Some(true));
    let sides = [
        ("align-left", Icon::ArrowLeftToLine, "To the left edge", (Some(0.0), None)),
        ("align-across", Icon::FoldHorizontal, "Center across", (Some(0.5), None)),
        ("align-right", Icon::ArrowRightToLine, "To the right edge", (Some(1.0), None)),
        ("align-top", Icon::ArrowUpToLine, "To the top edge", (None, Some(0.0))),
        ("align-down", Icon::ChevronsDownUp, "Center up and down", (None, Some(0.5))),
        ("align-bottom", Icon::ArrowDownToLine, "To the bottom edge", (None, Some(1.0))),
    ];
    section = section
        .child(page.named("Turn, flip", window).child(buttons([
            icon("turn-left", Icon::RotateCcw, "Turn left 90°").on_click(turn(-90.)),
            icon("turn-right", Icon::RotateCw, "Turn right 90°").on_click(turn(90.)),
            icon("mirror", Icon::FlipHorizontal2, "Mirror")
                .selected(!mirror)
                .on_click(page.click(move |project, cx| project.edit_looks(id, true, cx, |look| look.flip_h = mirror))),
            icon("flip", Icon::FlipVertical2, "Flip upside down")
                .selected(!flip)
                .on_click(page.click(move |project, cx| project.edit_looks(id, true, cx, |look| look.flip_v = flip))),
        ])))
        .child(page.named("Align", window).child(buttons(sides.map(|(button, symbol, name, to)| {
            icon(button, symbol, name).on_click(page.click(move |project, cx| {
                project.checkpoint();
                for id in project.with_selection(id) {
                    let at = project.time_in(id);
                    let Some(look) = project.video.look_at(id, at) else { continue };
                    if let Some(offset) = aligned(&project.video, id, &look, to) {
                        project.video.set_look_at(id, Look { offset, ..look }, at);
                    }
                }
                cx.notify();
            }))
        }))))
        .children(easing(page, clips, window));
    section.into_any_element()
}

/// How the value goes on from the keyframe at the playhead, if there is one.
pub(super) fn easing(page: Page, clips: &Clips, window: &Window) -> Option<AnyElement> {
    let id = clips.id;
    let at = page.project.time_in(id);
    let now = page.project.easing_at(id, at).filter(|_| clips.all.len() == 1)?;
    let options: Vec<SelectOption> = Easing::ALL.map(|easing| easing.label().into()).into();
    let row = page.named("To the next", window).child(
        Select::new("easing", options, Easing::ALL.iter().position(|easing| *easing == now))
            .icon(Icon::Spline)
            .on_pick(page.pick(move |project, index, cx| project.set_easing(id, at, Easing::ALL[index], cx))),
    );
    Some(row.into_any_element())
}

/// One undoable change to every selected clip.
pub(super) fn each(
    project: &mut Project,
    clip: ClipId,
    begins: bool,
    cx: &mut gpui::Context<Project>,
    change: impl Fn(&mut VideoTrack, ClipId),
) {
    if begins {
        project.checkpoint();
    }
    for id in project.with_selection(clip) {
        change(&mut project.video, id);
    }
    cx.notify();
}

/// The offset that puts a clip's picture against an edge of the frame (0
/// or 1) or in the middle (0.5), each way; `None` leaves that way alone.
fn aligned(video: &VideoTrack, clip: ClipId, look: &Look, to: (Option<f32>, Option<f32>)) -> Option<(f32, f32)> {
    let lane = video.lane_clip(clip).map(|(_, clip)| clip);
    let placed = video.placed().find(|placed| placed.clip.id == clip).map(|placed| placed.clip);
    let media = lane.map(|clip| clip.media).or(placed.map(|clip| clip.media))?;
    let picture = video.asset(media)?.info.video?;
    let frame = video.output_size();
    let (frame_width, frame_height) = (frame.0 as f32, frame.1 as f32);
    let kept = look.crop.kept();
    let across = picture.width.max(1) as f32 * kept.0 / frame_width;
    let down = picture.height.max(1) as f32 * kept.1 / frame_height;
    let fill = placed.is_some_and(|clip| clip.fit == FitMode::Fill);
    let whole = if fill { across.min(down) } else { across.max(down) };
    let scale = lane.map_or(1.0, |clip| clip.scale) / whole;
    let size = (across * scale, down * scale);
    // Where it sits without an offset: overlays are kept inside the frame.
    let home = lane.map_or((0.5, 0.5), |clip| {
        let inside = |size: f32, at: f32| at.clamp((size / 2.0).min(0.5), (1.0 - size / 2.0).max(0.5));
        (inside(size.0, clip.position.0), inside(size.1, clip.position.1))
    });
    // The box around it once zoomed and turned.
    let (width, height) = (size.0 * look.zoom * frame_width, size.1 * look.zoom * frame_height);
    let (sin, cos) = look.rotation.to_radians().sin_cos();
    let around = (
        (width * cos.abs() + height * sin.abs()) / frame_width,
        (width * sin.abs() + height * cos.abs()) / frame_height,
    );
    let place = |to: Option<f32>, size: f32, home: f32, now: f32| match to {
        Some(to) => size / 2.0 + (1.0 - size) * to - home,
        None => now,
    };
    Some((place(to.0, around.0, home.0, look.offset.0), place(to.1, around.1, home.1, look.offset.1)))
}

fn blend(page: Page, clips: &Clips, window: &mut Window) -> AnyElement {
    let (project, id) = (page.project, clips.id);
    let opacity = shared(&clips.pictures, |id| Some(project.look_now(id)?.opacity));
    let keys = (clips.all.len() == 1).then(|| page.keys(id, Property::Opacity, window));
    let overlays: Vec<ClipId> =
        clips.pictures.iter().copied().filter(|id| project.video.lane_clip(*id).is_some()).collect();
    let mode = shared(&overlays, |id| Some(project.look_now(id)?.blend));
    let modes: Vec<SelectOption> = BlendMode::ALL.map(|mode| mode.label().into()).into();
    Section::new("inspector-blend", "Blend")
        .child(page.slider(("opacity", id), "Opacity", opacity, range(0., 1., 1.), keys, window, |row| {
            row.percent().on_change(page.live(move |project, value: f32, begins, cx| {
                project.edit_looks(id, begins, cx, |look| look.opacity = value)
            }))
        }))
        .when(!overlays.is_empty(), |section| {
            section.child(
                page.named("Mode", window).child(
                    Select::new("blend-mode", modes, mode.and_then(|mode| BlendMode::ALL.iter().position(|m| *m == mode)))
                        .on_pick(page.pick(move |project, index, cx| {
                            project.edit_looks(id, true, cx, |look| look.blend = BlendMode::ALL[index])
                        })),
                ),
            )
        })
        .into_any_element()
}

/// Turns a tool of the preview on, or off again.
fn tool(page: Page, id: &'static str, tool: PreviewTool, label: &'static str) -> AnyElement {
    let on = page.project.ui.tool == tool;
    buttons([action(id, Icon::MousePointer2, label)
        .selected(on)
        .on_click(page.click(move |project, cx| project.set_tool(if on { PreviewTool::Move } else { tool }, cx)))])
}

const CROPS: [(&str, Option<f32>); 6] = [
    ("Original", None),
    ("16:9", Some(16. / 9.)),
    ("9:16", Some(9. / 16.)),
    ("1:1", Some(1.)),
    ("4:5", Some(0.8)),
    ("4:3", Some(4. / 3.)),
];

/// The largest crop of a picture `shape` (width by height) wide, around
/// its middle.
fn crop_to(shape: f32, ratio: Option<f32>) -> Crop {
    let Some(ratio) = ratio else {
        return Crop::default();
    };
    let across = (1.0 - (ratio / shape).min(1.0)) / 2.0;
    let down = (1.0 - (shape / ratio).min(1.0)) / 2.0;
    Crop { left: across, right: across, top: down, bottom: down }
}

fn shape_of(video: &VideoTrack, project: &Project, clip: ClipId) -> Option<f32> {
    let picture = video.asset(project.clip_media(clip)?)?.info.video?;
    Some(picture.width.max(1) as f32 / picture.height.max(1) as f32)
}

fn crop(page: Page, clips: &Clips, window: &mut Window) -> AnyElement {
    let (project, id) = (page.project, clips.id);
    let crop = |id| Some(project.look_now(id)?.crop);
    let used = clips.pictures.iter().any(|id| crop(*id) != Some(Crop::default()));
    let chosen = shared(&clips.pictures, |id| {
        let (crop, shape) = (crop(id)?, shape_of(&project.video, project, id)?);
        Some(CROPS.iter().position(|(_, ratio)| {
            let ready = crop_to(shape, *ratio);
            let off = [crop.left - ready.left, crop.right - ready.right, crop.top - ready.top, crop.bottom - ready.bottom];
            off.iter().all(|off| off.abs() < 1e-3)
        }))
    });
    type Side = fn(&mut Crop) -> &mut f32;
    let sides: [(&'static str, &'static str, Side); 4] = [
        ("crop-left", "Left", |crop| &mut crop.left),
        ("crop-right", "Right", |crop| &mut crop.right),
        ("crop-top", "Top", |crop| &mut crop.top),
        ("crop-bottom", "Bottom", |crop| &mut crop.bottom),
    ];
    folded("inspector-crop", "Crop", used)
        .action(reset("reset-crop", "Show the whole picture", used).on_click(
            page.click(move |project, cx| project.edit_looks(id, true, cx, |look| look.crop = Crop::default())),
        ))
        .child(page.chips(
            "crop-shape",
            CROPS.map(|(name, _)| Chip::new(name, None)).into(),
            chosen.flatten(),
            window,
            move |project, index, cx| {
                project.checkpoint();
                for id in project.with_selection(id) {
                    let (Some(look), Some(shape)) = (project.video.look(id), shape_of(&project.video, project, id)) else {
                        continue;
                    };
                    project.video.set_look(id, Look { crop: crop_to(shape, CROPS[index].1), ..look });
                }
                cx.notify();
            },
        ))
        .children(sides.map(|(key, name, side)| {
            let value = shared(&clips.pictures, |id| Some(*side(&mut crop(id)?)));
            page.slider((key, id), name, value, range(0., 0.95, 0.), None, window, |row| {
                row.percent().on_change(page.live(move |project, value: f32, begins, cx| {
                    project.edit_looks(id, begins, cx, |look| *side(&mut look.crop) = value)
                }))
            })
        }))
        .child(tool(page, "crop-tool", PreviewTool::Crop, "Crop in the preview"))
        .into_any_element()
}

fn mask_icon(shape: MaskShape) -> Icon {
    match shape {
        MaskShape::Linear => Icon::Minus,
        MaskShape::Mirror => Icon::AlignCenter,
        MaskShape::Circle => Icon::Circle,
        MaskShape::Rectangle => Icon::Square,
        MaskShape::Heart => Icon::Heart,
        MaskShape::Star => Icon::Star,
    }
}

fn mask(page: Page, clips: &Clips, window: &mut Window) -> AnyElement {
    let (project, id) = (page.project, clips.id);
    let mask = |id| Some(project.look_now(id)?.mask);
    let shape = shared(&clips.pictures, |id| Some(mask(id)?.map(|mask| mask.shape)));
    let used = clips.pictures.iter().any(|id| mask(*id).flatten().is_some());
    let mut chips = vec![Chip::new("None", Icon::X)];
    chips.extend(MaskShape::ALL.map(|shape| Chip::new(shape.label(), mask_icon(shape))));
    let selected = shape.map(|shape| shape.map_or(0, |shape| MaskShape::ALL.iter().position(|s| *s == shape).unwrap_or(0) + 1));
    let mut section = folded("inspector-mask", "Mask", used).child(page.chips(
        "mask-shape",
        chips,
        selected,
        window,
        move |project, index, cx| {
            project.edit_looks(id, true, cx, |look| {
                look.mask = index.checked_sub(1).map(|index| {
                    let shape = MaskShape::ALL[index];
                    look.mask.map_or(Mask::new(shape), |mask| Mask { shape, ..mask })
                });
            })
        },
    ));
    if !used {
        return section.into_any_element();
    }
    let get = |get: fn(Mask) -> f32| shared(&clips.pictures, |id| mask(id)?.map(get));
    // Sets one number of every mask there is.
    let set = move |project: &mut Project, begins: bool, cx: &mut gpui::Context<Project>, change: &dyn Fn(&mut Mask)| {
        project.edit_looks(id, begins, cx, |look| {
            if let Some(mask) = &mut look.mask {
                change(mask);
            }
        })
    };
    let place = std::rc::Rc::new(page.live(move |project, (axis, value): (usize, f32), _, cx| {
        set(project, true, cx, &|mask| {
            *(if axis == 0 { &mut mask.center.0 } else { &mut mask.center.1 }) = value + 0.5;
        })
    }));
    let shape = shape.flatten();
    type Field = fn(&mut Mask) -> &mut f32;
    let sliders: [(&'static str, &'static str, bool, (f32, f32), Field); 4] = [
        ("mask-width", "Width", !matches!(shape, Some(MaskShape::Linear | MaskShape::Mirror)), (0.02, 2.), |m| {
            &mut m.size.0
        }),
        ("mask-height", "Height", shape != Some(MaskShape::Linear), (0.02, 2.), |m| &mut m.size.1),
        ("mask-corner", "Corners", shape == Some(MaskShape::Rectangle), (0., 1.), |m| &mut m.corner),
        ("mask-feather", "Soft edge", true, (0., 1.), |m| &mut m.feather),
    ];
    section = section
        .child(page.pair(
            ("mask-place", id),
            "Position",
            ["X", "Y"],
            [get(|mask| mask.center.0 - 0.5), get(|mask| mask.center.1 - 0.5)],
            (-1., 1.),
            None,
            window,
            move |axis, value, cx| place((axis, value), true, cx),
        ))
        .children(sliders.into_iter().filter(|(_, _, shown, ..)| *shown).map(|(key, name, _, (min, max), field)| {
            let value = shared(&clips.pictures, |id| mask(id)?.map(|mut mask| *field(&mut mask)));
            let rest = if min > 0. { 0.6 } else { 0. };
            page.slider((key, id), name, value, range(min, max, rest), None, window, |row| {
                let row = row.percent().on_change(page.live(move |project, value: f32, begins, cx| {
                    set(project, begins, cx, &|mask| *field(mask) = value)
                }));
                if min > 0. { row.limits(min, 4.) } else { row }
            })
        }))
        .child(page.slider(
            ("mask-rotation", id),
            "Rotation",
            get(|mask| mask.rotation),
            range(-180., 180., 0.),
            None,
            window,
            |row| {
                row.unit("°").on_change(page.live(move |project, value: f32, begins, cx| {
                    set(project, begins, cx, &|mask| mask.rotation = value.min(179.9))
                }))
            },
        ));
    let inverted = shared(&clips.pictures, |id| mask(id)?.map(|mask| mask.invert)) == Some(true);
    section
        .child(switch_row(
            "mask-invert",
            "Show what is outside",
            inverted,
            window,
            page.toggle(move |project, on, cx| set(project, true, cx, &|mask| mask.invert = on)),
        ))
        .child(tool(page, "mask-tool", PreviewTool::Mask, "Adjust in the preview"))
        .into_any_element()
}

/// Keeps the people in the picture and clears the rest.
fn people(page: Page, clips: &Clips, window: &mut Window) -> AnyElement {
    let (project, id) = (page.project, clips.id);
    let cutout = |id| Some(project.look_now(id)?.cutout);
    let on = shared(&clips.pictures, |id| Some(cutout(id)?.is_some())) == Some(true);
    let used = clips.pictures.iter().any(|id| cutout(*id).flatten().is_some());
    let section = folded("inspector-people", "Remove background", used).child(switch_row(
        "remove-background",
        "Keep only the people",
        on,
        window,
        page.toggle(move |project, on, cx| project.remove_background(id, on, cx)),
    ));
    if !used {
        return section
            .child(note("Finds the people and makes everything behind them see-through. No green screen needed.", window))
            .into_any_element();
    }
    let quality = shared(&clips.pictures, |id| cutout(id)?.map(|cutout| cutout.quality));
    let fine = clips.pictures.iter().any(|id| cutout(*id).flatten().is_some_and(|cutout| cutout.quality == Quality::Fine));
    let get = |get: fn(Cutout) -> f32| shared(&clips.pictures, |id| cutout(id)?.map(get));
    let rest = Cutout::default();
    type Field = fn(&mut Cutout) -> &mut f32;
    let slider = |key, name, value, range, field: Field| {
        page.slider((key, id), name, value, range, None, window, |row| {
            row.percent().on_change(page.live(move |project, value: f32, begins, cx| {
                project.edit_cutouts(id, begins, cx, |cutout| *field(cutout) = value)
            }))
        })
    };
    section
        .child(page.named("Quality", window).child(segmented(
            "cutout-quality",
            &Quality::ALL.map(|quality| quality.label().into()),
            quality.and_then(|quality| Quality::ALL.iter().position(|other| *other == quality)),
            window,
            page.pick(move |project, index, cx| {
                project.edit_cutouts(id, true, cx, |cutout| cutout.quality = Quality::ALL[index])
            }),
        )))
        .when(fine && !Quality::Fine.is_ready(), |section| {
            section.child(fine_model(page.entity, project, window))
        })
        .child(note(
            "The preview always uses Fast. Fine is for the export: better around hair and fingers, and much slower.",
            window,
        ))
        .child(slider("cutout-edge", "Edge", get(|cutout| cutout.edge), range(-1., 1., rest.edge), |cutout| {
            &mut cutout.edge
        }))
        .child(slider(
            "cutout-softness",
            "Softness",
            get(|cutout| cutout.softness),
            range(0., 1., rest.softness),
            |cutout| &mut cutout.softness,
        ))
        .child(note("Edge: lower is tighter around the person, higher is looser.", window))
        .into_any_element()
}

fn green_screen(page: Page, clips: &Clips, window: &mut Window) -> AnyElement {
    let (project, id) = (page.project, clips.id);
    let key = |id| Some(project.look_now(id)?.key);
    let used = clips.pictures.iter().any(|id| key(*id).flatten().is_some());
    let color = shared(&clips.pictures, |id| Some(key(id)?.map(|key| key.color)));
    let selected = color.map(|color| match color {
        None => 0,
        Some(KeyColor::Green) => 1,
        Some(KeyColor::Blue) => 2,
    });
    let strength = shared(&clips.pictures, |id| key(id)?.map(|key| key.strength));
    folded("inspector-key", "Green screen", used)
        .child(segmented(
            "key-color",
            &["Off".into(), "Green".into(), "Blue".into()],
            selected,
            window,
            page.pick(move |project, index, cx| {
                project.edit_looks(id, true, cx, |look| {
                    let strength = look.key.map_or(0.5, |key| key.strength);
                    look.key = [None, Some(KeyColor::Green), Some(KeyColor::Blue)][index]
                        .map(|color| ChromaKey { color, strength });
                })
            }),
        ))
        .when(used, |section| {
            section.child(page.slider(("key-strength", id), "Strength", strength, range(0., 1., 0.5), None, window, |row| {
                row.percent().on_change(page.live(move |project, value: f32, begins, cx| {
                    project.edit_looks(id, begins, cx, |look| {
                        if let Some(key) = &mut look.key {
                            key.strength = value;
                        }
                    })
                }))
            }))
        })
        .when(!used, |section| {
            section.child(note("Makes a plain green or blue wall behind someone see-through.", window))
        })
        .into_any_element()
}

/// What shows around the picture of main-track clips.
pub(super) fn background(page: Page, key: &'static str, clips: Vec<ClipId>, window: &Window) -> Vec<AnyElement> {
    let first = clips.first().copied().unwrap_or(0);
    let now = shared(&clips, |id| page.project.video.background(id));
    let kind = |background| match background {
        Background::Black => 0,
        Background::Color(_) => 1,
        Background::Blur(_) => 2,
    };
    let kinds = shared(&clips, |id| page.project.video.background(id).map(kind));
    let clips = std::rc::Rc::new(clips);
    let set = move |project: &mut Project, background: Background, begins: bool, cx: &mut gpui::Context<Project>| {
        if begins {
            project.checkpoint();
        }
        for id in clips.iter() {
            project.video.set_background(*id, background);
        }
        cx.notify();
    };
    let (color, blur) = (set.clone(), set.clone());
    let mut rows = vec![
        segmented(
            key,
            &["Black".into(), "Color".into(), "Blur".into()],
            kinds,
            window,
            page.pick(move |project, index, cx| {
                let ready = Background::ALL.into_iter().find(|background| kind(*background) == index);
                set(project, ready.unwrap_or_default(), true, cx)
            }),
        )
        .into_any_element(),
    ];
    match kinds {
        Some(1) => {
            let value = now.and_then(|now| match now {
                Background::Color(color) => Some(color),
                _ => None,
            });
            rows.push(page.color(("background-color", first), "Color", value, None, window, move |project, value, begins, cx| {
                color(project, Background::Color(value.unwrap_or(0)), begins, cx)
            }));
        }
        Some(2) => {
            let value = now.and_then(|now| match now {
                Background::Blur(blur) => Some(blur),
                _ => None,
            });
            rows.push(page.slider(("background-blur", first), "Blur", value, range(0., 1., 0.5), None, window, |row| {
                row.percent().on_change(
                    page.live(move |project, value: f32, begins, cx| blur(project, Background::Blur(value), begins, cx)),
                )
            }));
        }
        _ => {}
    }
    rows.push(note("Shows where the picture leaves the frame empty.", window));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_track::LaneKind;

    #[test]
    fn a_crop_keeps_the_middle_in_the_shape_asked_for() {
        let near = |crop: Crop, left: f32, top: f32| {
            (crop.left - left).abs() < 1e-4 && (crop.right - left).abs() < 1e-4
                && (crop.top - top).abs() < 1e-4 && (crop.bottom - top).abs() < 1e-4
        };
        assert!(near(crop_to(2.0, Some(1.0)), 0.25, 0.0));
        assert!(near(crop_to(0.5, Some(1.0)), 0.0, 0.25));
        assert!(near(crop_to(2.0, Some(2.0)), 0.0, 0.0));
        assert_eq!(crop_to(2.0, None), Crop::default());
    }

    #[test]
    fn pictures_line_up_with_the_frame() {
        let mut video = VideoTrack::default();
        let picture = media::VideoInfo { width: 1920, height: 1080, frame_rate: 30.0 };
        let info = media::MediaInfo { duration: 5.0, video: Some(picture), has_audio: false, still: false };
        let media = video.add_media("a.mp4".into(), info);
        let clip = video.add_to_lane(LaneKind::Video, media, 0.0).unwrap();
        video.set_overlay_layout(clip, 0.5, (0.0, 0.0));
        let look = Look { zoom: 0.5, ..Look::default() };
        let (left, middle, right) = (Some(0.0), Some(0.5), Some(1.0));
        // Half the frame in a corner, zoomed to a quarter: its middle is at
        // 0.25 without an offset, and 0.125 from the edge it touches.
        assert_eq!(aligned(&video, clip, &look, (left, None)), Some((-0.125, 0.0)));
        assert_eq!(aligned(&video, clip, &look, (middle, right)), Some((0.25, 0.625)));
        // Turned a quarter it is as wide as it was high.
        let turned = Look { rotation: 90.0, ..look };
        let (x, _) = aligned(&video, clip, &turned, (left, None)).unwrap();
        assert!((x + 0.25 - 0.25 * 1080.0 / 1920.0 / 2.0).abs() < 1e-4, "{x}");
    }
}
