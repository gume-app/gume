//! Commands for texts, shapes and captions.

use editor::caption_render::CaptionPainter;
use editor::captions::{
    CaptionId, CaptionPosition, CaptionStyle, CaptionTrack, Edge, MAX_TEXT_SCALE, MIN_ITEM, MIN_TEXT_SCALE, SelectMode, StyleChange,
};
use editor::shape::{Shape, ShapeKind};
use editor::text_style::{CaptionTemplate, TextPreset};
use serde_json::{Value, json};

use super::clips::edge;
use super::framing::split_caption;
use super::command::{Answer, Command, Handled, Problem, problem, unknown};
use super::Session;

/// How long a new text or shape shows.
const TEXT_DURATION: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Caption,
    Text,
}

impl Kind {
    pub(super) fn other(self) -> Self {
        match self {
            Self::Caption => Self::Text,
            Self::Text => Self::Caption,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Caption => "caption",
            Self::Text => "text",
        }
    }
}

/// The edits that set the fields named in `patch` to what `style` has.
fn style_changes(patch: &Value, style: &CaptionStyle) -> Vec<StyleChange> {
    let motion = &style.animation;
    let one = |name: &str| {
        Some(match name {
            "font_size" => StyleChange::FontSize(style.font_size),
            "color" => StyleChange::Color(style.color & 0xFFFFFF),
            "bold" => StyleChange::Bold(style.bold),
            "italic" => StyleChange::Italic(style.italic),
            "background" => StyleChange::Background(style.background),
            "position" => StyleChange::Position(style.position),
            "font_family" => StyleChange::FontFamily(style.font_family),
            "uppercase" => StyleChange::Uppercase(style.uppercase),
            "letter_spacing" => StyleChange::LetterSpacing(style.letter_spacing),
            "line_spacing" => StyleChange::LineSpacing(style.line_spacing),
            "align" => StyleChange::Align(style.align),
            "wrap_width" => StyleChange::WrapWidth(style.wrap_width),
            "stroke_width" => StyleChange::StrokeWidth(style.stroke_width),
            "stroke_color" => StyleChange::StrokeColor(style.stroke_color & 0xFFFFFF),
            "shadow" => StyleChange::Shadow(style.shadow),
            "shadow_color" => StyleChange::ShadowColor(style.shadow_color & 0xFFFFFF),
            "shadow_distance" => StyleChange::ShadowDistance(style.shadow_distance),
            "shadow_angle" => StyleChange::ShadowAngle(style.shadow_angle),
            "shadow_blur" => StyleChange::ShadowBlur(style.shadow_blur),
            "shadow_opacity" => StyleChange::ShadowOpacity(style.shadow_opacity),
            "background_color" => StyleChange::BackgroundColor(style.background_color & 0xFFFFFF),
            "background_opacity" => StyleChange::BackgroundOpacity(style.background_opacity),
            "background_rounding" => StyleChange::BackgroundRounding(style.background_rounding),
            "background_padding" => StyleChange::BackgroundPadding(style.background_padding),
            "opacity" => StyleChange::Opacity(style.opacity),
            "rotation" => StyleChange::Rotation(style.rotation),
            "scale" => StyleChange::Scale(style.scale),
            "highlight" => StyleChange::Highlight(style.highlight),
            "highlight_color" => StyleChange::HighlightColor(style.highlight_color & 0xFFFFFF),
            "enter" => StyleChange::Enter(motion.enter),
            "enter_length" => StyleChange::EnterLength(motion.enter_length),
            "exit" => StyleChange::Exit(motion.exit),
            "exit_length" => StyleChange::ExitLength(motion.exit_length),
            "repeat" => StyleChange::Repeat(motion.repeat),
            "repeat_length" => StyleChange::RepeatLength(motion.repeat_length),
            _ => return None,
        })
    };
    let fields = patch.as_object().into_iter().flatten();
    fields
        .flat_map(|(name, value)| match value.as_object() {
            Some(nested) => nested.keys().map(String::as_str).collect(),
            None => vec![name.as_str()],
        })
        .filter_map(one)
        .collect()
}

/// The first screens' `style` command: one change by name.
fn named_change(command: &Command) -> Result<StyleChange, Problem> {
    Ok(match command.text("change")? {
        "bigger" => StyleChange::FontSizeBy(4.0),
        "smaller" => StyleChange::FontSizeBy(-4.0),
        "color" => StyleChange::Color(command.id("value")? as u32 & 0xFFFFFF),
        "bold" => StyleChange::Bold(command.switch("value")?),
        "italic" => StyleChange::Italic(command.switch("value")?),
        "background" => StyleChange::Background(command.switch("value")?),
        "top" => StyleChange::Position(CaptionPosition::Top),
        "middle" => StyleChange::Position(CaptionPosition::Middle),
        "bottom" => StyleChange::Position(CaptionPosition::Bottom),
        other => return Err(unknown("change", other)),
    })
}

/// Changes one item, whatever is selected.
pub(super) fn style_one(track: &mut CaptionTrack, id: CaptionId, changes: &[StyleChange]) {
    let selected: Vec<CaptionId> = track.selected_captions().map(|item| item.id).collect();
    track.clear_selection();
    track.select(id, SelectMode::Replace);
    for change in changes {
        track.apply_style(*change);
    }
    track.clear_selection();
    for id in selected {
        track.select(id, SelectMode::Toggle);
    }
}

fn retime(track: &mut CaptionTrack, id: CaptionId, start: f64, end: f64) {
    let Some((old_start, old_end)) = track.get(id).map(|item| (item.start, item.end)) else {
        return;
    };
    // The edge that makes room first, so neither stops at the other.
    let edges = [(Edge::Start, start - old_start), (Edge::End, end - old_end)];
    let order = if start > old_start { [1, 0] } else { [0, 1] };
    for (edge, delta) in order.map(|at| edges[at]) {
        track.trim(id, edge, delta);
    }
}

/// A picture of how `text` looks, for menus: RGBA, see-through around the
/// letters (premultiplied). `request` has `text`, and a `look`, a
/// `template` or a `style` of its own, as in the commands. As large as
/// fits; where words follow the voice, while the first one is said.
pub fn text_picture(request: &str, width: u32, height: u32) -> Result<Vec<u8>, Problem> {
    let request = Command::parse(request)?;
    let ready = if request.has("look") {
        request.choice("look", &TextPreset::ALL)?.style()
    } else if request.has("template") {
        request.choice("template", &CaptionTemplate::ALL)?.style()
    } else {
        CaptionStyle::default()
    };
    let style = if request.has("style") { request.merged("style", &ready)? } else { ready };
    let text = request.text("text")?;
    let mut track = CaptionTrack::default();
    let mut item = |scale: f32| {
        let id = track.add_text(0.0, 2.0, text.into(), CaptionStyle { scale, ..style }, (0.5, 0.5));
        track.get(id).cloned()
    };
    // Its own painter: fonts tried in a menu shouldn't stay in memory.
    let painter = CaptionPainter::new();
    let boxes = painter.boxes(width, height, item(1.0).iter());
    let scale = boxes.into_iter().flatten().next().map_or(1.0, |area| {
        (width as f32 * 0.86 / area.width).min(height as f32 * 0.8 / area.height).clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE)
    });
    let mut pixels = vec![0; width as usize * height as usize * 4];
    painter.draw_at(&mut pixels, width, height, item(scale).iter(), 0.5);
    super::to_rgba(&mut pixels);
    Ok(pixels)
}

impl Session {
    pub(super) fn items_mut(&mut self, kind: Kind) -> &mut CaptionTrack {
        match kind {
            Kind::Caption => &mut self.captions,
            Kind::Text => &mut self.texts,
        }
    }

    pub(super) fn items(&self, kind: Kind) -> &CaptionTrack {
        match kind {
            Kind::Caption => &self.captions,
            Kind::Text => &self.texts,
        }
    }

    /// The caption or text a command is about.
    pub(super) fn item(&self, command: &Command) -> Result<(Kind, CaptionId), Problem> {
        let kind = match command.optional_text("kind")?.unwrap_or("text") {
            "caption" => Kind::Caption,
            "text" => Kind::Text,
            other => return Err(unknown("kind", other)),
        };
        self.item_of(kind, command)
    }

    fn item_of(&self, kind: Kind, command: &Command) -> Result<(Kind, CaptionId), Problem> {
        let id = command.id("id")?;
        self.items(kind).get(id).map(|_| (kind, id)).ok_or_else(|| problem("no_item", "That text is gone"))
    }

    pub(super) fn text_command(&mut self, op: &str, command: &Command) -> Handled {
        let answer = match op {
            "add_text" => self.add_text(command)?,
            "add_shape" => {
                let new = Shape::new(command.choice("kind", &ShapeKind::ALL)?);
                let shape = if command.has("shape") { command.merged("shape", &new)? } else { new };
                let (at, duration, position) = self.spot(command, (0.5, 0.5))?;
                self.clear_selection();
                let id = self.texts.add_shape(at, duration, shape, position);
                // The engine's own limits are in its edits.
                let whole = json!({ "width": 0, "height": 0, "fill": 0, "stroke_color": 0, "stroke_width": 0 });
                self.style_shape(id, &whole, &shape);
                json!({ "id": id })
            }
            "add_caption" => {
                let (at, text) = (command.time("at")?, command.text("text")?.to_string());
                self.video.select(None);
                self.texts.clear_selection();
                let id = self.captions.add_caption(at);
                self.captions.set_text(id, text);
                self.settle_captions(&[id]);
                json!({ "id": id })
            }
            "set_text" => {
                let (kind, id) = self.item(command)?;
                let text = command.text("text")?.to_string();
                self.write(kind, id, text);
                Value::Null
            }
            "set_style" => {
                let style: CaptionStyle = command.merged("style", &CaptionStyle::default())?;
                let changes = style_changes(command.value("style")?, &style);
                self.apply_changes(command, &changes)?
            }
            "style" => self.apply_changes(command, &[named_change(command)?])?,
            "apply_text_look" => {
                let look = command.choice("look", &TextPreset::ALL)?;
                let changes = [StyleChange::Preset(look)];
                let captions: Vec<CaptionId> = self.captions.selected_captions().map(|item| item.id).collect();
                let texts: Vec<CaptionId> = self.texts.selected_captions().map(|item| item.id).collect();
                let mut answer = Ok(Value::Null);
                self.keeping_edges(Kind::Caption, &captions, |session| {
                    answer = session.apply_changes(command, &changes);
                    session.fit_words(Kind::Caption, &captions);
                    session.fit_words(Kind::Text, &texts);
                });
                answer?
            }
            "set_shape" => self.set_shape(command)?,
            "apply_template" => self.apply_template(command.choice("template", &CaptionTemplate::ALL)?)?,
            "move_text" => {
                let (kind, id) = self.item(command)?;
                self.items_mut(kind).set_anchor(id, (command.number("x")? as f32, command.number("y")? as f32));
                Value::Null
            }
            "trim_item" => {
                let ((kind, id), edge, delta) = (self.item(command)?, edge(command)?, command.number("delta")?);
                self.items_mut(kind).trim(id, edge, delta);
                Value::Null
            }
            "set_item_span" => {
                let (kind, id) = self.item(command)?;
                let (start, end) = (command.time("start")?, command.time("end")?);
                retime(self.items_mut(kind), id, start, end.max(start + MIN_ITEM));
                Value::Null
            }
            "split_item" => {
                let ((kind, id), at) = (self.item(command)?, command.time("at")?);
                let half = match kind {
                    Kind::Caption => split_caption(&mut self.captions, id, at),
                    Kind::Text => self.texts.split(id, at),
                };
                json!({ "id": half.ok_or_else(|| problem("nothing_to_split", "Put the playhead inside it"))? })
            }
            "merge_selected" => {
                let merged = [&mut self.captions, &mut self.texts]
                    .into_iter()
                    .any(|track| track.selection_len() > 1 && track.merge_selected());
                if !merged {
                    return Err(problem("nothing_to_join", "Select captions next to each other to join them"));
                }
                Value::Null
            }
            "merge_next" => {
                let (kind, id) = self.item(command)?;
                if !self.items_mut(kind).merge_next(id) {
                    return Err(problem("nothing_to_join", "There is nothing like it right after"));
                }
                Value::Null
            }
            "replace_text" => {
                let (find, with) = (command.text("find")?, command.text("with")?);
                let case = command.flag("match_case");
                let count = if find.is_empty() {
                    0
                } else {
                    self.captions.replace_text(find, with, case) + self.texts.replace_text(find, with, case)
                };
                json!({ "count": count })
            }
            _ => return Ok(None),
        };
        Ok(Some(answer))
    }

    pub(super) fn find(&self, command: &Command) -> Answer {
        let (text, case) = (command.text("text")?, command.flag("match_case"));
        if text.is_empty() {
            return Ok(json!({ "found": [] }));
        }
        let on = |kind: Kind| {
            let ids = self.items(kind).find_text(text, case).into_iter();
            ids.map(move |id| json!({ "kind": kind.name(), "id": id }))
        };
        Ok(json!({ "found": on(Kind::Caption).chain(on(Kind::Text)).collect::<Vec<_>>() }))
    }

    /// When and where a new text goes.
    fn spot(&self, command: &Command, usual: (f32, f32)) -> Result<(f64, f64, (f32, f32)), Problem> {
        let position: (f32, f32) = if command.has("position") { command.read("position")? } else { usual };
        let duration = command.number_or("duration", TEXT_DURATION)?.clamp(MIN_ITEM, 1e6);
        Ok((command.time("at")?, duration, (position.0.clamp(0.0, 1.0), position.1.clamp(0.0, 1.0))))
    }

    fn add_text(&mut self, command: &Command) -> Answer {
        let look = command.has("look").then(|| command.choice("look", &TextPreset::ALL)).transpose()?;
        let usual = match look {
            Some(TextPreset::SubtitleBar | TextPreset::News) => (0.5, 0.85),
            _ => (0.5, 0.5),
        };
        let (at, duration, position) = self.spot(command, usual)?;
        let base = match look {
            Some(look) => look.style(),
            None => CaptionStyle {
                background: false,
                font_size: command.number_or("size", 48.0)? as f32,
                bold: !command.has("bold") || command.flag("bold"),
                ..CaptionStyle::default()
            },
        };
        let text = command.optional_text("text")?.unwrap_or("Text").to_string();
        self.clear_selection();
        let id = self.texts.add_text(at, duration, text, base, position);
        // Through the engine's edits, which keep numbers within its limits.
        let mut changes = vec![StyleChange::FontSize(base.font_size)];
        if command.has("style") {
            let style: CaptionStyle = command.merged("style", &base)?;
            changes.extend(style_changes(command.value("style")?, &style));
        }
        style_one(&mut self.texts, id, &changes);
        self.keep_off_buttons(Kind::Text, &[id]);
        self.fit_words(Kind::Text, &[id]);
        if !command.has("position") {
            self.lift_text(id);
        }
        Ok(json!({ "id": id }))
    }

    /// To the item the command names, or to all selected.
    fn apply_changes(&mut self, command: &Command, changes: &[StyleChange]) -> Answer {
        let moved = changes.iter().any(|change| matches!(change, StyleChange::Position(_)));
        // Those with a place of their own go where the position says.
        let placed = |session: &mut Self, ids: Vec<CaptionId>| {
            if moved {
                let free = |id: &CaptionId| session.captions.get(*id).is_some_and(|item| item.anchor.is_some());
                let ids: Vec<CaptionId> = ids.into_iter().filter(free).collect();
                session.stand(&ids);
            }
        };
        if command.has("id") {
            let (kind, id) = self.item(command)?;
            style_one(self.items_mut(kind), id, changes);
            if kind == Kind::Caption {
                placed(self, vec![id]);
            }
            return Ok(Value::Null);
        }
        if self.captions.selection_len() + self.texts.selection_len() == 0 {
            return Err(problem("no_item", "Select a text or caption first"));
        }
        for change in changes {
            self.captions.apply_style(*change);
            self.texts.apply_style(*change);
        }
        let ids = self.captions.selected_captions().map(|item| item.id).collect();
        placed(self, ids);
        Ok(Value::Null)
    }

    fn set_shape(&mut self, command: &Command) -> Answer {
        let ids = if command.has("id") {
            vec![self.item_of(Kind::Text, command)?.1]
        } else {
            self.texts.selected_captions().map(|item| item.id).collect()
        };
        let shapes = ids.iter().filter_map(|id| Some((*id, self.texts.get(*id)?.shape?)));
        let shapes: Vec<(CaptionId, Shape)> = shapes.collect();
        if shapes.is_empty() {
            return Err(problem("no_item", "Select a shape first"));
        }
        for (id, shape) in shapes {
            let changed: Shape = command.merged("shape", &shape)?;
            self.style_shape(id, command.value("shape")?, &changed);
        }
        Ok(Value::Null)
    }

    fn style_shape(&mut self, id: CaptionId, patch: &Value, shape: &Shape) {
        let has = |name: &str| patch.get(name).is_some();
        let changes = [
            has("kind").then_some(StyleChange::ShapeKind(shape.kind)),
            (has("width") || has("height")).then_some(StyleChange::ShapeSize(shape.width, shape.height)),
            has("fill").then_some(StyleChange::ShapeFill(shape.fill.map(|color| color & 0xFFFFFF))),
            has("stroke_color").then_some(StyleChange::ShapeStrokeColor(shape.stroke_color & 0xFFFFFF)),
            has("stroke_width").then_some(StyleChange::ShapeStrokeWidth(shape.stroke_width)),
        ];
        style_one(&mut self.texts, id, &changes.into_iter().flatten().collect::<Vec<_>>());
    }

    /// For the selected captions, or all of them when none is.
    fn apply_template(&mut self, template: CaptionTemplate) -> Answer {
        if self.captions.captions().is_empty() {
            return Err(problem("no_captions", "Add captions first"));
        }
        let all = self.captions.selection_len() == 0;
        if all {
            self.captions.select_all();
        }
        let ids: Vec<CaptionId> = self.captions.selected_captions().map(|item| item.id).collect();
        self.keeping_edges(Kind::Caption, &ids, |session| {
            session.captions.apply_style(StyleChange::Template(template));
            session.fit_words(Kind::Caption, &ids);
        });
        if all {
            self.captions.clear_selection();
        }
        Ok(Value::Null)
    }
}
