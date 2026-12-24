//! Caption track model: captions, their styles, and which ones are selected.
//!
//! Selection works like a file list: a plain click selects one caption,
//! Cmd/Ctrl-click toggles one, and Shift-click selects the range from the
//! last clicked caption. Style edits apply to every selected caption at once.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub use crate::fonts::{FontFamily, font_families};
pub use crate::shape::{Shape, ShapeKind};
pub use crate::text_animation::{TextAnimation, TextLoop, TextMotion};
pub use crate::text_style::{CaptionTemplate, Highlight, TextAlign, TextPreset};
use crate::shape::MAX_SHAPE_STROKE;
use crate::text_animation::{MAX_MOTION, MIN_MOTION};
use crate::video_track::Cuts;

pub type CaptionId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptionPosition {
    Top,
    Middle,
    #[default]
    Bottom,
}

impl CaptionPosition {
    pub const ALL: [Self; 3] = [Self::Top, Self::Middle, Self::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Middle => "Middle",
            Self::Bottom => "Bottom",
        }
    }
}

/// Text colors offered in the inspector, as 0xRRGGBB.
pub const CAPTION_COLORS: [u32; 8] = [
    0xFFFFFF, 0x000000, 0xFFD60A, 0xFF453A, 0x32D74B, 0x0A84FF, 0xBF5AF2, 0xFF9F0A,
];

pub const MIN_FONT_SIZE: f32 = 12.0;
pub const MAX_FONT_SIZE: f32 = 96.0;
pub const MIN_TEXT_SCALE: f32 = 0.1;
pub const MAX_TEXT_SCALE: f32 = 5.0;
pub const MIN_WRAP_WIDTH: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptionStyle {
    pub font_size: f32,
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
    pub background: bool,
    pub position: CaptionPosition,
    pub font_family: FontFamily,
    pub uppercase: bool,
    // Measures of the text itself are in text sizes, so they grow with it.
    /// Extra room between letters; negative pulls them together.
    pub letter_spacing: f32,
    /// 1 is the font's own.
    pub line_spacing: f32,
    pub align: TextAlign,
    /// Widest a line may get before it wraps, as a share of the frame
    /// inside its margins.
    pub wrap_width: f32,
    /// The outline around the letters; 0 for none.
    pub stroke_width: f32,
    pub stroke_color: u32,
    pub shadow: bool,
    pub shadow_color: u32,
    pub shadow_distance: f32,
    /// Degrees clockwise from the right: 90 falls straight down.
    pub shadow_angle: f32,
    pub shadow_blur: f32,
    pub shadow_opacity: f32,
    pub background_color: u32,
    pub background_opacity: f32,
    /// 0 for square corners, 1 for fully round ends.
    pub background_rounding: f32,
    /// Extra room around the text inside its box.
    pub background_padding: f32,
    /// 0 (invisible) to 1, for the item as a whole.
    pub opacity: f32,
    /// Degrees clockwise, around the item's center.
    pub rotation: f32,
    /// Size of the item as a whole; lines break where they do at 1.
    pub scale: f32,
    /// How the spoken word stands out.
    pub highlight: Highlight,
    pub highlight_color: u32,
    pub animation: TextAnimation,
}

impl CaptionStyle {
    /// This look in place of `current`'s, keeping what isn't look: size,
    /// placement and animation.
    fn replacing(self, current: &Self) -> Self {
        Self {
            font_size: current.font_size,
            position: current.position,
            wrap_width: current.wrap_width,
            opacity: current.opacity,
            rotation: current.rotation,
            scale: current.scale,
            animation: current.animation,
            ..self
        }
    }
}

impl Default for CaptionStyle {
    fn default() -> Self {
        Self {
            font_size: 32.0,
            color: 0xFFFFFF,
            bold: false,
            italic: false,
            background: true,
            position: CaptionPosition::Bottom,
            font_family: FontFamily::DEFAULT,
            uppercase: false,
            letter_spacing: 0.0,
            line_spacing: 1.0,
            align: TextAlign::Center,
            wrap_width: 1.0,
            stroke_width: 0.0,
            stroke_color: 0x000000,
            shadow: false,
            shadow_color: 0x000000,
            shadow_distance: 0.08,
            shadow_angle: 45.0,
            shadow_blur: 0.1,
            shadow_opacity: 0.7,
            background_color: 0x000000,
            background_opacity: 0.7,
            background_rounding: 0.0,
            background_padding: 0.0,
            opacity: 1.0,
            rotation: 0.0,
            scale: 1.0,
            highlight: Highlight::None,
            highlight_color: 0xFFD60A,
            animation: TextAnimation::default(),
        }
    }
}

/// One style edit, applied to every selected caption. The shape edits only
/// touch selected shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StyleChange {
    FontSizeBy(f32),
    FontSize(f32),
    Color(u32),
    Bold(bool),
    Italic(bool),
    Background(bool),
    Position(CaptionPosition),
    FontFamily(FontFamily),
    Uppercase(bool),
    LetterSpacing(f32),
    LineSpacing(f32),
    Align(TextAlign),
    WrapWidth(f32),
    StrokeWidth(f32),
    StrokeColor(u32),
    Shadow(bool),
    ShadowColor(u32),
    ShadowDistance(f32),
    ShadowAngle(f32),
    ShadowBlur(f32),
    ShadowOpacity(f32),
    BackgroundColor(u32),
    BackgroundOpacity(f32),
    BackgroundRounding(f32),
    BackgroundPadding(f32),
    Opacity(f32),
    Rotation(f32),
    Scale(f32),
    Highlight(Highlight),
    HighlightColor(u32),
    Enter(TextMotion),
    EnterLength(f32),
    Exit(TextMotion),
    ExitLength(f32),
    Repeat(TextLoop),
    RepeatLength(f32),
    /// A complete look; size, placement and animation stay.
    Preset(TextPreset),
    Template(CaptionTemplate),
    ShapeKind(ShapeKind),
    /// Width and height, in frame heights.
    ShapeSize(f32, f32),
    ShapeFill(Option<u32>),
    ShapeStrokeColor(u32),
    ShapeStrokeWidth(f32),
}

/// An angle in -180..180, so a full turn is no turn.
fn half_turns(degrees: f32) -> f32 {
    let degrees = if degrees.is_finite() { degrees } else { 0.0 };
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

impl StyleChange {
    fn apply(self, item: &mut Caption) {
        let style = &mut item.style;
        match self {
            Self::FontSizeBy(delta) => {
                style.font_size = (style.font_size + delta).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
            }
            Self::FontSize(size) => style.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
            Self::Color(color) => style.color = color,
            Self::Bold(bold) => style.bold = bold,
            Self::Italic(italic) => style.italic = italic,
            Self::Background(background) => style.background = background,
            Self::Position(position) => style.position = position,
            Self::FontFamily(value) => style.font_family = value,
            Self::Uppercase(value) => style.uppercase = value,
            Self::LetterSpacing(value) => style.letter_spacing = value.clamp(-0.2, 2.0),
            Self::LineSpacing(value) => style.line_spacing = value.clamp(0.5, 3.0),
            Self::Align(value) => style.align = value,
            Self::WrapWidth(value) => style.wrap_width = value.clamp(MIN_WRAP_WIDTH, 1.0),
            Self::StrokeWidth(value) => style.stroke_width = value.clamp(0.0, 0.3),
            Self::StrokeColor(value) => style.stroke_color = value,
            Self::Shadow(value) => style.shadow = value,
            Self::ShadowColor(value) => style.shadow_color = value,
            Self::ShadowDistance(value) => style.shadow_distance = value.clamp(0.0, 1.0),
            Self::ShadowAngle(value) => style.shadow_angle = half_turns(value),
            Self::ShadowBlur(value) => style.shadow_blur = value.clamp(0.0, 1.0),
            Self::ShadowOpacity(value) => style.shadow_opacity = value.clamp(0.0, 1.0),
            Self::BackgroundColor(value) => style.background_color = value,
            Self::BackgroundOpacity(value) => style.background_opacity = value.clamp(0.0, 1.0),
            Self::BackgroundRounding(value) => style.background_rounding = value.clamp(0.0, 1.0),
            Self::BackgroundPadding(value) => style.background_padding = value.clamp(0.0, 2.0),
            Self::Opacity(value) => style.opacity = value.clamp(0.0, 1.0),
            Self::Rotation(value) => style.rotation = half_turns(value),
            Self::Scale(value) => style.scale = value.clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE),
            Self::Highlight(value) => style.highlight = value,
            Self::HighlightColor(value) => style.highlight_color = value,
            Self::Enter(value) => style.animation.enter = value,
            Self::EnterLength(value) => style.animation.enter_length = value.clamp(MIN_MOTION, MAX_MOTION),
            Self::Exit(value) => style.animation.exit = value,
            Self::ExitLength(value) => style.animation.exit_length = value.clamp(MIN_MOTION, MAX_MOTION),
            Self::Repeat(value) => style.animation.repeat = value,
            Self::RepeatLength(value) => style.animation.repeat_length = value.clamp(MIN_MOTION, MAX_MOTION),
            Self::Preset(preset) => *style = preset.style().replacing(style),
            Self::Template(template) => *style = template.style().replacing(style),
            Self::ShapeKind(_)
            | Self::ShapeSize(..)
            | Self::ShapeFill(_)
            | Self::ShapeStrokeColor(_)
            | Self::ShapeStrokeWidth(_) => {
                if let Some(shape) = &mut item.shape {
                    self.apply_to_shape(shape);
                }
            }
        }
    }

    fn apply_to_shape(self, shape: &mut Shape) {
        match self {
            Self::ShapeKind(kind) => shape.kind = kind,
            Self::ShapeSize(width, height) => *shape = shape.sized(width, height),
            Self::ShapeFill(fill) => shape.fill = fill,
            Self::ShapeStrokeColor(color) => shape.stroke_color = color,
            Self::ShapeStrokeWidth(width) => shape.stroke_width = width.clamp(0.0, MAX_SHAPE_STROKE),
            _ => {}
        }
    }
}

/// A style field across the selection: one shared value, or mixed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shared<T> {
    Same(T),
    Mixed,
}

impl<T: PartialEq + Copy> Shared<T> {
    /// The value `get` reads from each item; `None` without items.
    fn of<I>(items: &[I], get: impl Fn(&I) -> T) -> Option<Self> {
        let first = get(items.first()?);
        Some(if items.iter().all(|item| get(item) == first) {
            Self::Same(first)
        } else {
            Self::Mixed
        })
    }

    pub fn is(self, value: T) -> bool {
        self == Self::Same(value)
    }
}

/// The style of the selection, field by field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionStyle {
    pub font_size: Shared<f32>,
    pub color: Shared<u32>,
    pub bold: Shared<bool>,
    pub italic: Shared<bool>,
    pub background: Shared<bool>,
    pub position: Shared<CaptionPosition>,
    pub font_family: Shared<FontFamily>,
    pub uppercase: Shared<bool>,
    pub letter_spacing: Shared<f32>,
    pub line_spacing: Shared<f32>,
    pub align: Shared<TextAlign>,
    pub wrap_width: Shared<f32>,
    pub stroke_width: Shared<f32>,
    pub stroke_color: Shared<u32>,
    pub shadow: Shared<bool>,
    pub shadow_color: Shared<u32>,
    pub shadow_distance: Shared<f32>,
    pub shadow_angle: Shared<f32>,
    pub shadow_blur: Shared<f32>,
    pub shadow_opacity: Shared<f32>,
    pub background_color: Shared<u32>,
    pub background_opacity: Shared<f32>,
    pub background_rounding: Shared<f32>,
    pub background_padding: Shared<f32>,
    pub opacity: Shared<f32>,
    pub rotation: Shared<f32>,
    pub scale: Shared<f32>,
    pub highlight: Shared<Highlight>,
    pub highlight_color: Shared<u32>,
    pub enter: Shared<TextMotion>,
    pub enter_length: Shared<f32>,
    pub exit: Shared<TextMotion>,
    pub exit_length: Shared<f32>,
    pub repeat: Shared<TextLoop>,
    pub repeat_length: Shared<f32>,
}

/// The selected shapes, field by field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionShape {
    pub kind: Shared<ShapeKind>,
    pub width: Shared<f32>,
    pub height: Shared<f32>,
    pub fill: Shared<Option<u32>>,
    pub stroke_color: Shared<u32>,
    pub stroke_width: Shared<f32>,
}

/// When one word is said, in seconds from the start of its caption. Trimming
/// the start can leave words before zero; they come back when it is undone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WordTiming {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Caption {
    pub id: CaptionId,
    /// Seconds from the start of the timeline.
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub style: CaptionStyle,
    /// Free placement as the text's center, 0..1 across and down the frame.
    /// Captions leave it empty and sit in their top/middle/bottom slot.
    #[serde(default)]
    pub anchor: Option<(f32, f32)>,
    /// One per word of the text, when known; empty spreads them by length.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTiming>,
    /// A shape instead of plain text; any text is written inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// Seconds its loop had been running where it starts: a split's second
    /// part goes on from the first.
    #[serde(default)]
    pub phase: f64,
}

/// What a new caption says and, when known, when each word is said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CueText {
    pub text: String,
    /// One per word, from the start of the caption, or empty.
    pub words: Vec<WordTiming>,
}

impl From<String> for CueText {
    fn from(text: String) -> Self {
        Self { text, words: Vec::new() }
    }
}

impl std::ops::Deref for CueText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl Caption {
    /// What to call the item in a list or on the timeline.
    pub fn title(&self) -> &str {
        match self.shape {
            Some(shape) if self.text.trim().is_empty() => shape.kind.label(),
            _ => &self.text,
        }
    }

    /// When each word is said: as known, or spread over the caption with
    /// longer words taking longer.
    pub fn word_times(&self) -> Vec<WordTiming> {
        let count = self.text.split_whitespace().count();
        if self.words.len() == count {
            return self.words.clone();
        }
        let weight = |word: &str| word.chars().count() as f64 + 1.0;
        let total: f64 = self.text.split_whitespace().map(weight).sum();
        let mut said = 0.0;
        self.text
            .split_whitespace()
            .map(|word| {
                let start = said;
                said += weight(word) / total * (self.end - self.start);
                WordTiming { start, end: said }
            })
            .collect()
    }

    /// Timings only mean something with one per word.
    fn drop_stale_words(&mut self) {
        if self.words.len() != self.text.split_whitespace().count() {
            self.words.clear();
        }
    }

    /// Closes the item up after `cuts` were taken out of the timeline. With
    /// `said`, the words said in them go too, where it is known when each
    /// is; a guess could lose words that are still heard. False if nothing
    /// is left of the item: too little of it, and not because it was that
    /// short before.
    fn close_up(&mut self, cuts: &Cuts, said: bool) -> bool {
        let (start, before) = (self.start, cuts.before(self.start));
        let is_gone = |from: f64, to: f64| {
            let left = cuts.moved(to) - cuts.moved(from);
            left < MIN_ITEM && left <= (to - from) / 2.0
        };
        let gone = cuts.before(self.end) > before && is_gone(self.start, self.end);
        self.start -= before;
        self.end = cuts.moved(self.end);
        if gone {
            return false;
        }
        let mut lost = Vec::new();
        for word in &mut self.words {
            let (from, to) = (start + word.start, start + word.end);
            let cut = cuts.has(from) || cuts.before(to) > cuts.before(from);
            word.start -= cuts.before(from) - before;
            word.end -= cuts.before(to) - before;
            lost.push(said && cut && is_gone(from, to));
        }
        if lost.contains(&true) && lost.len() == self.text.split_whitespace().count() {
            // Each word with the space after it, line breaks too.
            let starts = self.text.split_whitespace().map(|word| word.as_ptr() as usize - self.text.as_ptr() as usize);
            let ends = starts.clone().skip(1).chain([self.text.len()]);
            let kept = starts.zip(ends).zip(&lost).filter(|(_, lost)| !**lost);
            let text: String = kept.map(|((from, to), _)| &self.text[from..to]).collect();
            self.text = text.trim_end().to_string();
            let mut lost = lost.into_iter();
            self.words.retain(|_| lost.next() == Some(false));
            return !self.words.is_empty();
        }
        true
    }

    /// The word being said `t` seconds in; between two words, the last one.
    pub(crate) fn word_at(&self, t: f64) -> Option<(usize, WordTiming)> {
        self.word_times().into_iter().enumerate().take_while(|(_, word)| word.start <= t).last()
    }
}

/// Swaps every `find` in `text` for `with`; returns how many there were.
fn replace_in(text: &str, find: &str, with: &str, match_case: bool) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(length) = found_at(rest, find, match_case) {
            out.push_str(with);
            count += 1;
            rest = &rest[length..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    (out, count)
}

/// Bytes `find` takes up at the start of `text`, if it is there.
fn found_at(text: &str, find: &str, match_case: bool) -> Option<usize> {
    let mut chars = text.chars();
    for wanted in find.chars() {
        let c = chars.next()?;
        if c != wanted && (match_case || !c.to_lowercase().eq(wanted.to_lowercase())) {
            return None;
        }
    }
    (!find.is_empty()).then(|| text.len() - chars.as_str().len())
}

/// Shortest item a trim may leave, in seconds.
pub const MIN_ITEM: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectMode {
    /// Select only this caption.
    Replace,
    /// Add or remove this caption (Cmd/Ctrl-click).
    Toggle,
    /// Select from the anchor to this caption (Shift-click).
    Range,
}

impl SelectMode {
    pub fn from_modifiers(shift: bool, secondary: bool) -> Self {
        if shift {
            Self::Range
        } else if secondary {
            Self::Toggle
        } else {
            Self::Replace
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CaptionTrack {
    /// Kept sorted by start time.
    captions: Vec<Caption>,
    #[serde(skip)]
    selected: BTreeSet<CaptionId>,
    #[serde(skip)]
    anchor: Option<CaptionId>,
    next_id: CaptionId,
}

impl CaptionTrack {
    #[cfg(test)]
    pub fn demo() -> Self {
        let mut track = Self::default();
        let lines = [
            "Welcome to OpenCut.",
            "Click a caption to select it.",
            "Shift-click to select a range,",
            "or Cmd/Ctrl-click to pick several.",
            "Then change the style in the inspector",
            "and every selected caption updates at once.",
            "Import an .srt file to edit your own captions.",
        ];
        for (index, text) in lines.iter().enumerate() {
            let start = index as f64 * 2.5;
            track.push(
                start,
                start + 2.2,
                text.to_string(),
                CaptionStyle::default(),
            );
        }
        track
    }

    pub fn captions(&self) -> &[Caption] {
        &self.captions
    }

    pub fn duration(&self) -> f64 {
        self.captions
            .iter()
            .map(|caption| caption.end)
            .fold(0.0, f64::max)
    }

    fn push(&mut self, start: f64, end: f64, text: String, style: CaptionStyle) -> CaptionId {
        let id = self.next_id;
        self.next_id += 1;
        self.captions.push(Caption {
            id,
            start,
            end,
            text,
            style,
            anchor: None,
            words: Vec::new(),
            shape: None,
            phase: 0.0,
        });
        self.sort();
        id
    }

    fn sort(&mut self) {
        self.captions
            .sort_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
    }

    /// Same captions, ignoring the selection.
    pub fn content_eq(&self, other: &Self) -> bool {
        self.captions == other.captions
    }

    pub fn get(&self, id: CaptionId) -> Option<&Caption> {
        self.captions.iter().find(|caption| caption.id == id)
    }

    /// Adds a free-standing text item and selects it alone.
    pub fn add_text(
        &mut self,
        start: f64,
        duration: f64,
        text: String,
        style: CaptionStyle,
        anchor: (f32, f32),
    ) -> CaptionId {
        let id = self.push(start, start + duration, text, style);
        if let Some(item) = self.captions.iter_mut().find(|item| item.id == id) {
            item.anchor = Some(anchor);
        }
        self.select(id, SelectMode::Replace);
        id
    }

    /// Pastes copies of items so the first starts at `start`, and selects
    /// them.
    pub fn paste(&mut self, items: &[Caption], start: f64) {
        let Some(first) = items.iter().map(|item| item.start).min_by(f64::total_cmp) else {
            return;
        };
        self.selected.clear();
        for item in items {
            let from = item.start - first + start;
            let id = self.next_id;
            self.next_id += 1;
            self.captions.push(Caption { id, start: from, end: from + item.end - item.start, ..item.clone() });
            self.selected.insert(id);
        }
        self.sort();
    }

    pub fn set_text(&mut self, id: CaptionId, text: String) {
        if let Some(item) = self.captions.iter_mut().find(|item| item.id == id) {
            item.text = text;
            item.drop_stale_words();
        }
    }

    /// Says when each word is spoken, from the start of the caption; ignored
    /// unless there is one per word.
    pub fn set_words(&mut self, id: CaptionId, words: Vec<WordTiming>) {
        if let Some(item) = self.captions.iter_mut().find(|item| item.id == id) {
            item.words = words;
            item.drop_stale_words();
        }
    }

    /// Adds a shape and selects it alone.
    pub fn add_shape(&mut self, start: f64, duration: f64, shape: Shape, anchor: (f32, f32)) -> CaptionId {
        let style = CaptionStyle { background: false, ..CaptionStyle::default() };
        let id = self.add_text(start, duration, String::new(), style, anchor);
        if let Some(item) = self.captions.iter_mut().find(|item| item.id == id) {
            item.shape = Some(shape);
        }
        id
    }

    /// Cuts an item in two at `time` and returns the second part. A caption
    /// shares its words out by when they are said; a text or shape shows the
    /// same on both sides.
    pub fn split(&mut self, id: CaptionId, time: f64) -> Option<CaptionId> {
        let index = self.index_of(id)?;
        let item = &mut self.captions[index];
        if time - item.start < MIN_ITEM || item.end - time < MIN_ITEM {
            return None;
        }
        let at = time - item.start;
        let times = item.word_times();
        if item.anchor.is_some() && item.style.highlight != Highlight::None {
            // Shown on both sides, the words go on where they were instead
            // of being spread over each part anew.
            item.words = times.clone();
        }
        let phase = item.phase + at;
        let mut second = Caption { id: self.next_id, start: time, phase, ..item.clone() };
        item.end = time;
        if item.anchor.is_none() && times.len() > 1 {
            let said = times.iter().filter(|word| (word.start + word.end) / 2.0 <= at).count();
            let cut = said.clamp(1, times.len() - 1);
            let word = item.text.split_whitespace().nth(cut).expect("cut is a word");
            let offset = word.as_ptr() as usize - item.text.as_ptr() as usize;
            second.text = item.text[offset..].to_string();
            item.text.truncate(offset);
            item.text.truncate(item.text.trim_end().len());
            if !item.words.is_empty() {
                second.words = item.words.split_off(cut);
            }
        }
        for word in &mut second.words {
            word.start -= at;
            word.end -= at;
        }
        // The cut itself shouldn't animate.
        item.style.animation.exit = TextMotion::None;
        second.style.animation.enter = TextMotion::None;
        self.next_id += 1;
        let new = second.id;
        self.captions.push(second);
        self.sort();
        Some(new)
    }

    /// Splits every selected item under `time`, leaving the second parts
    /// selected. Returns how many were split.
    pub fn split_selected(&mut self, time: f64) -> usize {
        let ids: Vec<CaptionId> = self.selected.iter().copied().collect();
        let mut count = 0;
        for id in ids {
            if let Some(new) = self.split(id, time) {
                self.selected.remove(&id);
                self.selected.insert(new);
                self.anchor = Some(new);
                count += 1;
            }
        }
        count
    }

    /// Joins an item with the one after it. False when there is none, or
    /// when they aren't the same kind of thing.
    pub fn merge_next(&mut self, id: CaptionId) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let Some(second) = self.captions.get(index + 1).cloned() else { return false };
        let first = &mut self.captions[index];
        if first.shape != second.shape || first.anchor.is_some() != second.anchor.is_some() {
            return false;
        }
        // The two halves of a split text say the same.
        if first.anchor.is_none() || first.text != second.text {
            if !first.words.is_empty() || !second.words.is_empty() {
                let shift = second.start - first.start;
                let later = second.word_times().into_iter();
                first.words = first.word_times();
                first.words.extend(
                    later.map(|word| WordTiming { start: word.start + shift, end: word.end + shift }),
                );
            }
            first.text = [first.text.trim_end(), second.text.trim_start()].join(" ").trim().to_string();
        }
        first.end = first.end.max(second.end);
        let (animation, last) = (&mut first.style.animation, second.style.animation);
        (animation.exit, animation.exit_length) = (last.exit, last.exit_length);
        self.captions.remove(index + 1);
        if self.selected.remove(&second.id) {
            self.selected.insert(id);
        }
        if self.anchor == Some(second.id) {
            self.anchor = Some(id);
        }
        true
    }

    /// Joins the selected items into one. They must be neighbours, and all
    /// captions, all texts or the same shape; otherwise nothing changes.
    pub fn merge_selected(&mut self) -> bool {
        let chosen: Vec<usize> =
            (0..self.captions.len()).filter(|&index| self.selected.contains(&self.captions[index].id)).collect();
        let alike = |pair: &[usize]| {
            let (a, b) = (&self.captions[pair[0]], &self.captions[pair[1]]);
            pair[1] == pair[0] + 1 && a.shape == b.shape && a.anchor.is_some() == b.anchor.is_some()
        };
        if chosen.len() < 2 || !chosen.windows(2).all(alike) {
            return false;
        }
        let first = self.captions[chosen[0]].id;
        (1..chosen.len()).all(|_| self.merge_next(first))
    }

    /// Items whose text has `find` in it.
    pub fn find_text(&self, find: &str, match_case: bool) -> Vec<CaptionId> {
        self.captions
            .iter()
            .filter(|item| {
                item.text.char_indices().any(|(at, _)| found_at(&item.text[at..], find, match_case).is_some())
            })
            .map(|item| item.id)
            .collect()
    }

    /// Replaces `find` everywhere on the track; returns how many times.
    pub fn replace_text(&mut self, find: &str, with: &str, match_case: bool) -> usize {
        let mut total = 0;
        for item in &mut self.captions {
            let (text, count) = replace_in(&item.text, find, with, match_case);
            if count > 0 {
                item.text = text;
                item.drop_stale_words();
                total += count;
            }
        }
        total
    }

    pub fn set_anchor(&mut self, id: CaptionId, anchor: (f32, f32)) {
        if let Some(item) = self.captions.iter_mut().find(|item| item.id == id) {
            item.anchor = Some((anchor.0.clamp(0.0, 1.0), anchor.1.clamp(0.0, 1.0)));
        }
    }

    /// Moves every selected item by `delta` seconds, keeping their lengths
    /// and spacing; none goes before zero.
    pub fn move_selected(&mut self, delta: f64) {
        let earliest = self
            .selected_captions()
            .map(|item| item.start)
            .fold(f64::INFINITY, f64::min);
        if !earliest.is_finite() {
            return;
        }
        let delta = delta.max(-earliest);
        for item in &mut self.captions {
            if self.selected.contains(&item.id) {
                item.start += delta;
                item.end += delta;
            }
        }
        self.sort();
    }

    /// Moves one edge of an item by `delta` seconds.
    pub fn trim(&mut self, id: CaptionId, edge: Edge, delta: f64) {
        if let Some(item) = self.captions.iter_mut().find(|item| item.id == id) {
            match edge {
                Edge::Start => {
                    // An imported cue may be shorter than the minimum, at zero.
                    let start = (item.start + delta).min(item.end - MIN_ITEM).max(0.0);
                    // The words stay where they are said.
                    for word in &mut item.words {
                        word.start -= start - item.start;
                        word.end -= start - item.start;
                    }
                    item.start = start;
                }
                Edge::End => item.end = (item.end + delta).max(item.start + MIN_ITEM),
            }
        }
        self.sort();
    }

    /// Adds a two-second caption at `start`, styled like the selection's first caption.
    pub fn add_caption(&mut self, start: f64) -> CaptionId {
        let style = self
            .selected_captions()
            .next()
            .map(|caption| caption.style)
            .unwrap_or_default();
        let number = self.captions.len() + 1;
        let id = self.push(start, start + 2.0, format!("Caption {number}"), style);
        self.select(id, SelectMode::Replace);
        id
    }

    /// Replaces the captions that overlap `start..end` with `cues`, keeping
    /// the rest: transcribing one clip doesn't wipe the others' captions.
    pub fn replace_range(&mut self, start: f64, end: f64, cues: Vec<(f64, f64, impl Into<CueText>)>) {
        self.captions
            .retain(|caption| caption.end <= start || caption.start >= end);
        self.selected.clear();
        self.anchor = None;
        self.push_cues(cues);
    }

    fn push_cues(&mut self, cues: Vec<(f64, f64, impl Into<CueText>)>) {
        for (start, end, cue) in cues {
            let CueText { text, words } = cue.into();
            let id = self.push(start, end, text, CaptionStyle::default());
            self.set_words(id, words);
        }
    }

    pub fn replace_all(&mut self, cues: Vec<(f64, f64, impl Into<CueText>)>) {
        self.captions.clear();
        self.selected.clear();
        self.anchor = None;
        self.push_cues(cues);
    }

    pub fn is_selected(&self, id: CaptionId) -> bool {
        self.selected.contains(&id)
    }

    pub fn selection_len(&self) -> usize {
        self.selected.len()
    }

    pub fn selected_captions(&self) -> impl Iterator<Item = &Caption> {
        self.captions
            .iter()
            .filter(|caption| self.selected.contains(&caption.id))
    }

    fn index_of(&self, id: CaptionId) -> Option<usize> {
        self.captions.iter().position(|caption| caption.id == id)
    }

    /// Updates the selection. Returns the clicked caption's start when the
    /// playhead should jump to it (it was selected, not deselected).
    pub fn select(&mut self, id: CaptionId, mode: SelectMode) -> Option<f64> {
        let index = self.index_of(id)?;
        let start = self.captions[index].start;
        match mode {
            SelectMode::Replace => {
                self.selected.clear();
                self.selected.insert(id);
                self.anchor = Some(id);
                Some(start)
            }
            SelectMode::Toggle => {
                self.anchor = Some(id);
                if self.selected.remove(&id) {
                    None
                } else {
                    self.selected.insert(id);
                    Some(start)
                }
            }
            SelectMode::Range => {
                let anchor = self.anchor.and_then(|anchor| self.index_of(anchor));
                let Some(anchor) = anchor else {
                    return self.select(id, SelectMode::Replace);
                };
                let (from, to) = (anchor.min(index), anchor.max(index));
                self.selected.clear();
                self.selected
                    .extend(self.captions[from..=to].iter().map(|caption| caption.id));
                Some(start)
            }
        }
    }

    pub fn select_all(&mut self) {
        self.selected = self.captions.iter().map(|caption| caption.id).collect();
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    pub fn delete_selected(&mut self) {
        let selected = std::mem::take(&mut self.selected);
        self.captions
            .retain(|caption| !selected.contains(&caption.id));
        self.anchor = None;
    }

    /// Closes the track up after `cuts` were taken out of the timeline: items
    /// move back, get shorter or go. With `said` they are captions, and lose
    /// the words said in the cuts; a title keeps its text.
    pub(crate) fn remove_ranges(&mut self, cuts: &Cuts, said: bool) {
        self.captions.retain_mut(|item| item.close_up(cuts, said));
        let left: BTreeSet<CaptionId> = self.captions.iter().map(|item| item.id).collect();
        self.selected.retain(|id| left.contains(id));
        self.anchor = self.anchor.filter(|id| left.contains(id));
        self.sort();
    }

    /// Applies one style change to every selected caption.
    pub fn apply_style(&mut self, change: StyleChange) {
        // A typed "nan" differs even from itself. Saved, it would leave a
        // project that can't be opened.
        #[allow(clippy::eq_op)]
        if change != change {
            return;
        }
        for caption in &mut self.captions {
            if self.selected.contains(&caption.id) {
                change.apply(caption);
            }
        }
    }

    /// The selection's style, or `None` when nothing is selected.
    pub fn selection_style(&self) -> Option<SelectionStyle> {
        let styles: Vec<CaptionStyle> = self.selected_captions().map(|caption| caption.style).collect();
        Some(SelectionStyle {
            font_size: Shared::of(&styles, |style| style.font_size)?,
            color: Shared::of(&styles, |style| style.color)?,
            bold: Shared::of(&styles, |style| style.bold)?,
            italic: Shared::of(&styles, |style| style.italic)?,
            background: Shared::of(&styles, |style| style.background)?,
            position: Shared::of(&styles, |style| style.position)?,
            font_family: Shared::of(&styles, |style| style.font_family)?,
            uppercase: Shared::of(&styles, |style| style.uppercase)?,
            letter_spacing: Shared::of(&styles, |style| style.letter_spacing)?,
            line_spacing: Shared::of(&styles, |style| style.line_spacing)?,
            align: Shared::of(&styles, |style| style.align)?,
            wrap_width: Shared::of(&styles, |style| style.wrap_width)?,
            stroke_width: Shared::of(&styles, |style| style.stroke_width)?,
            stroke_color: Shared::of(&styles, |style| style.stroke_color)?,
            shadow: Shared::of(&styles, |style| style.shadow)?,
            shadow_color: Shared::of(&styles, |style| style.shadow_color)?,
            shadow_distance: Shared::of(&styles, |style| style.shadow_distance)?,
            shadow_angle: Shared::of(&styles, |style| style.shadow_angle)?,
            shadow_blur: Shared::of(&styles, |style| style.shadow_blur)?,
            shadow_opacity: Shared::of(&styles, |style| style.shadow_opacity)?,
            background_color: Shared::of(&styles, |style| style.background_color)?,
            background_opacity: Shared::of(&styles, |style| style.background_opacity)?,
            background_rounding: Shared::of(&styles, |style| style.background_rounding)?,
            background_padding: Shared::of(&styles, |style| style.background_padding)?,
            opacity: Shared::of(&styles, |style| style.opacity)?,
            rotation: Shared::of(&styles, |style| style.rotation)?,
            scale: Shared::of(&styles, |style| style.scale)?,
            highlight: Shared::of(&styles, |style| style.highlight)?,
            highlight_color: Shared::of(&styles, |style| style.highlight_color)?,
            enter: Shared::of(&styles, |style| style.animation.enter)?,
            enter_length: Shared::of(&styles, |style| style.animation.enter_length)?,
            exit: Shared::of(&styles, |style| style.animation.exit)?,
            exit_length: Shared::of(&styles, |style| style.animation.exit_length)?,
            repeat: Shared::of(&styles, |style| style.animation.repeat)?,
            repeat_length: Shared::of(&styles, |style| style.animation.repeat_length)?,
        })
    }

    /// The selected shapes' settings, or `None` when no shape is selected.
    pub fn selection_shape(&self) -> Option<SelectionShape> {
        let shapes: Vec<Shape> = self.selected_captions().filter_map(|caption| caption.shape).collect();
        Some(SelectionShape {
            kind: Shared::of(&shapes, |shape| shape.kind)?,
            width: Shared::of(&shapes, |shape| shape.width)?,
            height: Shared::of(&shapes, |shape| shape.height)?,
            fill: Shared::of(&shapes, |shape| shape.fill)?,
            stroke_color: Shared::of(&shapes, |shape| shape.stroke_color)?,
            stroke_width: Shared::of(&shapes, |shape| shape.stroke_width)?,
        })
    }

    /// Captions visible at the playhead.
    pub fn active_at(&self, time: f64) -> impl Iterator<Item = &Caption> {
        self.captions
            .iter()
            .filter(move |caption| caption.start <= time && time < caption.end)
    }

    pub fn to_srt(&self) -> String {
        srt::write(
            self.captions
                .iter()
                // An empty cue would end the block early for some players.
                .filter(|caption| !caption.text.trim().is_empty())
                .map(|caption| (caption.start, caption.end, caption.text.as_str())),
        )
    }
}

pub fn format_timestamp(seconds: f64) -> String {
    let total = (seconds.max(0.0) * 10.0).round() as u64;
    format!("{:02}:{:02}.{}", total / 600, (total / 10) % 60, total % 10)
}

pub mod srt {
    /// Parses SubRip text into (start, end, text) cues. Malformed blocks are skipped.
    pub fn parse(input: &str) -> Vec<(f64, f64, String)> {
        let input = input.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        input
            .split("\n\n")
            .filter_map(|block| {
                let mut lines = block
                    .lines()
                    .map(str::trim_end)
                    .skip_while(|l| l.is_empty());
                let mut line = lines.next()?;
                if !line.contains("-->") {
                    line = lines.next()?;
                }
                let (start, end) = line.split_once("-->")?;
                let start = parse_time(start.trim())?;
                let end = parse_time(end.split_whitespace().next()?)?;
                let text = lines.collect::<Vec<_>>().join("\n");
                (!text.trim().is_empty()).then_some((start, end.max(start), text))
            })
            .collect()
    }

    fn parse_time(value: &str) -> Option<f64> {
        let (clock, millis) = value.split_once([',', '.']).unwrap_or((value, "0"));
        let mut parts = clock.split(':').rev();
        let seconds: f64 = parts.next()?.trim().parse().ok()?;
        let minutes: f64 = parts.next().unwrap_or("0").trim().parse().ok()?;
        let hours: f64 = parts.next().unwrap_or("0").trim().parse().ok()?;
        let millis: f64 = format!("0.{}", millis.trim()).parse().ok()?;
        Some(hours * 3600.0 + minutes * 60.0 + seconds + millis)
    }

    fn format_time(seconds: f64) -> String {
        let millis = (seconds.max(0.0) * 1000.0).round() as u64;
        format!(
            "{:02}:{:02}:{:02},{:03}",
            millis / 3_600_000,
            (millis / 60_000) % 60,
            (millis / 1000) % 60,
            millis % 1000
        )
    }

    pub fn write<'a>(cues: impl Iterator<Item = (f64, f64, &'a str)>) -> String {
        let mut out = String::new();
        for (index, (start, end, text)) in cues.enumerate() {
            out.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                index + 1,
                format_time(start),
                format_time(end),
                text
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(track: &CaptionTrack) -> Vec<CaptionId> {
        track.selected_captions().map(|c| c.id).collect()
    }

    #[test]
    fn replace_toggle_and_range_selection() {
        let mut track = CaptionTrack::demo();
        track.select(1, SelectMode::Replace);
        assert_eq!(ids(&track), [1]);
        track.select(3, SelectMode::Toggle);
        assert_eq!(ids(&track), [1, 3]);
        track.select(5, SelectMode::Range);
        assert_eq!(ids(&track), [3, 4, 5]);
        track.select(2, SelectMode::Range);
        assert_eq!(ids(&track), [2, 3]);
        track.select(2, SelectMode::Toggle);
        assert_eq!(ids(&track), [3]);
    }

    #[test]
    fn style_changes_apply_to_every_selected_caption() {
        let mut track = CaptionTrack::demo();
        track.select(0, SelectMode::Replace);
        track.select(2, SelectMode::Range);
        track.apply_style(StyleChange::Color(0xFFD60A));
        track.apply_style(StyleChange::Bold(true));
        track.apply_style(StyleChange::FontSizeBy(4.0));

        for caption in track.captions() {
            let selected = caption.id <= 2;
            assert_eq!(caption.style.bold, selected);
            assert_eq!(caption.style.color == 0xFFD60A, selected);
            assert_eq!(caption.style.font_size == 36.0, selected);
        }
    }

    #[test]
    fn selection_style_reports_mixed_values() {
        let mut track = CaptionTrack::demo();
        assert_eq!(track.selection_style(), None);
        track.select(0, SelectMode::Replace);
        track.apply_style(StyleChange::Italic(true));
        track.select(1, SelectMode::Toggle);
        let style = track.selection_style().unwrap();
        assert_eq!(style.italic, Shared::Mixed);
        assert_eq!(style.color, Shared::Same(0xFFFFFF));
    }

    #[test]
    fn font_size_is_clamped() {
        let mut track = CaptionTrack::demo();
        track.select_all();
        track.apply_style(StyleChange::FontSizeBy(1000.0));
        assert!(
            track
                .captions()
                .iter()
                .all(|c| c.style.font_size == MAX_FONT_SIZE)
        );
    }

    #[test]
    fn srt_round_trip() {
        let input = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\nHello\r\nworld\r\n\r\n2\r\n00:01:00,000 --> 00:01:02,250 X1:0\r\nBye\r\n";
        let cues = srt::parse(input);
        assert_eq!(
            cues,
            [
                (1.5, 3.0, "Hello\nworld".to_string()),
                (60.0, 62.25, "Bye".to_string())
            ]
        );
        let mut track = CaptionTrack::default();
        track.replace_all(cues.clone());
        assert_eq!(srt::parse(&track.to_srt()), cues);
    }

    #[test]
    fn delete_selected_removes_only_selection() {
        let mut track = CaptionTrack::demo();
        let before = track.captions().len();
        track.select(0, SelectMode::Replace);
        track.select(1, SelectMode::Toggle);
        track.delete_selected();
        assert_eq!(track.captions().len(), before - 2);
        assert_eq!(track.selection_len(), 0);
    }

    #[test]
    fn moving_keeps_spacing_and_stops_at_zero() {
        let mut track = CaptionTrack::demo();
        track.select(1, SelectMode::Replace);
        track.select(2, SelectMode::Toggle);
        track.move_selected(1.0);
        let starts: Vec<f64> = track.selected_captions().map(|c| c.start).collect();
        assert_eq!(starts, [3.5, 6.0]);
        track.move_selected(-100.0);
        let starts: Vec<f64> = track.selected_captions().map(|c| c.start).collect();
        assert_eq!(starts, [0.0, 2.5]);
    }

    #[test]
    fn trimming_keeps_a_minimum_length() {
        let mut track = CaptionTrack::demo();
        track.trim(0, Edge::End, -10.0);
        let item = track.get(0).unwrap();
        assert!((item.end - item.start - MIN_ITEM).abs() < 1e-9);
        track.trim(0, Edge::Start, -10.0);
        assert_eq!(track.get(0).unwrap().start, 0.0);
    }

    #[test]
    fn text_items_have_a_free_position() {
        let mut track = CaptionTrack::default();
        let id = track.add_text(1.0, 3.0, "Title".into(), CaptionStyle::default(), (0.5, 0.5));
        track.set_anchor(id, (1.4, 0.2));
        assert_eq!(track.get(id).unwrap().anchor, Some((1.0, 0.2)));
        assert!(track.is_selected(id));
    }

    #[test]
    fn replacing_a_range_keeps_the_rest() {
        let mut track = CaptionTrack::demo(); // 0, 2.5, 5, 7.5, ...
        track.replace_range(2.4, 5.1, vec![(3.0, 4.0, "new".to_string())]);
        let texts: Vec<_> = track.captions().iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts[0], "Welcome to OpenCut.");
        assert_eq!(texts[1], "new");
        assert_eq!(texts.len(), 7 - 2 + 1);
    }

    #[test]
    fn pasting_keeps_spacing_style_and_place() {
        let mut track = CaptionTrack::default();
        let style = CaptionStyle { bold: true, ..CaptionStyle::default() };
        track.add_text(1.0, 2.0, "a".into(), style, (0.2, 0.3));
        track.add_text(4.0, 1.0, "b".into(), style, (0.5, 0.5));
        track.select_all();
        let copied: Vec<Caption> = track.selected_captions().cloned().collect();
        track.paste(&copied, 10.0);
        let pasted: Vec<_> = track.selected_captions().map(|c| (c.start, c.end, c.anchor, c.style.bold)).collect();
        assert_eq!(pasted, [(10.0, 12.0, Some((0.2, 0.3)), true), (13.0, 14.0, Some((0.5, 0.5)), true)]);
        assert_eq!(track.captions().len(), 4);
    }

    #[test]
    fn an_old_project_keeps_its_looks() {
        let json = r#"{"id":3,"start":1.0,"end":2.0,"text":"hi","style":{"font_size":40.0,"color":255,
            "bold":true,"italic":false,"background":false,"position":"Top"}}"#;
        let caption: Caption = serde_json::from_str(json).unwrap();
        let style = CaptionStyle {
            font_size: 40.0,
            color: 255,
            bold: true,
            background: false,
            position: CaptionPosition::Top,
            ..CaptionStyle::default()
        };
        assert_eq!((caption.style, caption.words.len(), caption.shape), (style, 0, None));
        let again: Caption = serde_json::from_str(&serde_json::to_string(&caption).unwrap()).unwrap();
        assert_eq!(again, caption);
    }

    #[test]
    fn a_preset_changes_the_look_and_not_the_placement() {
        let mut track = CaptionTrack::demo();
        let before = track.clone();
        track.select_all();
        track.apply_style(StyleChange::Position(CaptionPosition::Top));
        track.apply_style(StyleChange::Rotation(370.0));
        track.apply_style(StyleChange::Enter(TextMotion::Pop));
        track.apply_style(StyleChange::Preset(TextPreset::Neon));
        let style = track.selection_style().unwrap();
        assert!(style.shadow.is(true) && style.position.is(CaptionPosition::Top));
        assert!(style.rotation.is(10.0) && style.font_size.is(32.0) && style.enter.is(TextMotion::Pop));
        assert!(!track.content_eq(&before));
    }

    #[test]
    fn splitting_shares_the_words_and_merging_brings_them_back() {
        let mut track = CaptionTrack::default();
        track.replace_all(vec![(10.0, 14.0, "one two\nthree four".to_string())]);
        let times: Vec<WordTiming> =
            (0..4).map(|n| WordTiming { start: n as f64, end: n as f64 + 1.0 }).collect();
        track.set_words(0, times.clone());
        assert_eq!(track.split(0, 10.05), None);
        track.select(0, SelectMode::Replace);
        assert_eq!(track.split_selected(12.0), 1);
        let [first, second] = track.captions() else { panic!() };
        assert_eq!((first.text.as_str(), second.text.as_str()), ("one two", "three four"));
        assert_eq!((first.end, second.start, second.words[0].start), (12.0, 12.0, 0.0));
        assert!(track.is_selected(second.id));

        track.select_all();
        assert!(track.merge_selected());
        let [whole] = track.captions() else { panic!() };
        assert_eq!((whole.text.as_str(), whole.start, whole.end), ("one two three four", 10.0, 14.0));
        assert_eq!(whole.words, times);
        assert!(!track.merge_next(0));
    }

    #[test]
    fn a_split_text_says_the_same_twice() {
        let mut track = CaptionTrack::default();
        let id = track.add_text(0.0, 4.0, "Big title".into(), CaptionStyle::default(), (0.5, 0.5));
        track.split(id, 1.0).unwrap();
        assert!(track.captions().iter().all(|item| item.text == "Big title"));
        assert!(track.merge_next(id));
        assert_eq!((track.captions()[0].text.as_str(), track.duration()), ("Big title", 4.0));
        track.add_shape(5.0, 1.0, Shape::new(ShapeKind::Star), (0.5, 0.5));
        assert!(!track.merge_next(id), "a shape isn't text");
        assert_eq!(track.captions()[1].title(), "Star");
        assert!(!track.to_srt().contains("00:00:05"));
    }

    #[test]
    fn a_split_text_goes_on_moving_and_speaking() {
        let mut track = CaptionTrack::default();
        let style = CaptionStyle { highlight: Highlight::Word, ..CaptionStyle::default() };
        let id = track.add_text(0.0, 4.0, "one two three four".into(), style, (0.5, 0.5));
        let before = track.get(id).unwrap().clone();
        let second = track.split(id, 1.0).unwrap();
        let third = track.split(second, 3.0).unwrap();
        assert_eq!([id, second, third].map(|id| track.get(id).unwrap().phase), [0.0, 1.0, 3.0]);
        for time in [0.1, 0.9, 1.1, 2.0, 2.9, 3.1, 3.9] {
            let item = track.active_at(time).next().unwrap();
            let word = |item: &Caption| item.word_at(time - item.start).map(|(word, _)| word);
            assert_eq!(word(item), word(&before), "at {time}");
        }
    }

    #[test]
    fn cues_bring_their_word_timings() {
        let mut track = CaptionTrack::default();
        let words = vec![WordTiming { start: 0.0, end: 0.2 }, WordTiming { start: 1.0, end: 1.5 }];
        let cue = |text: &str| CueText { text: text.to_string(), words: words.clone() };
        track.replace_all(vec![(2.0, 4.0, cue("hello there")), (4.0, 5.0, cue("miscounted"))]);
        assert_eq!(track.captions()[0].words, words);
        assert!(track.captions()[1].words.is_empty());
        track.replace_range(4.0, 6.0, vec![(4.5, 6.0, cue("once more"))]);
        assert_eq!((track.captions().len(), &track.captions()[1].words), (2, &words));
    }

    #[test]
    fn find_and_replace_on_the_whole_track() {
        let mut track = CaptionTrack::default();
        track.replace_all(vec![(0.0, 1.0, "Olá ÁGUA água".to_string()), (1.0, 2.0, "nada".to_string())]);
        assert_eq!(track.find_text("água", false), [0]);
        assert_eq!(track.clone().replace_text("água", "x", true), 1);
        assert_eq!(track.replace_text("água", "mar", false), 2);
        assert_eq!(track.captions()[0].text, "Olá mar mar");
        assert_eq!(track.replace_text("", "x", false), 0);
    }

    #[test]
    fn unknown_word_times_spread_by_length() {
        let mut track = CaptionTrack::default();
        track.replace_all(vec![(5.0, 6.0, "a longer".to_string())]);
        let caption = &track.captions()[0];
        let times = caption.word_times();
        assert!(times[0].end < 0.3 && (times[1].end - 1.0).abs() < 1e-9);
        assert_eq!(caption.word_at(0.1).unwrap().0, 0);
        assert_eq!(caption.word_at(0.9).unwrap().0, 1);
    }

    #[test]
    fn shape_edits_leave_text_alone() {
        let mut track = CaptionTrack::default();
        track.add_text(0.0, 1.0, "a".into(), CaptionStyle::default(), (0.5, 0.5));
        assert_eq!(track.selection_shape(), None);
        track.add_shape(0.0, 1.0, Shape::new(ShapeKind::Arrow), (0.5, 0.5));
        track.select_all();
        track.apply_style(StyleChange::ShapeSize(1.0, 0.0));
        track.apply_style(StyleChange::ShapeFill(None));
        let shape = track.selection_shape().unwrap();
        assert!(shape.width.is(1.0) && shape.fill.is(None) && shape.kind.is(ShapeKind::Arrow));
        assert!(track.captions().iter().any(|item| item.shape.is_none()));
    }

    #[test]
    fn odd_numbers_never_reach_the_project() {
        let mut track = CaptionTrack::demo();
        let before = track.clone();
        track.select_all();
        track.apply_style(StyleChange::Scale(f32::NAN));
        track.apply_style(StyleChange::ShapeSize(1.0, f32::NAN));
        track.apply_style(StyleChange::Rotation(f32::INFINITY));
        assert!(track.content_eq(&before));
    }

    #[test]
    fn trimming_a_cue_with_no_length() {
        let mut track = CaptionTrack::default();
        track.replace_all(vec![(0.0, 0.0, "flash".to_string())]);
        track.trim(0, Edge::Start, 1.0);
        assert_eq!(track.get(0).unwrap().start, 0.0);
        track.trim(0, Edge::End, 1.0);
        assert_eq!(track.get(0).unwrap().end, 1.0);
    }
}
