//! What the frame asks of texts and captions: words that stay inside it
//! and, in a tall one, clear of what TikTok, Reels and Shorts lay over the
//! picture.
//!
//! Captions made in a tall frame get a place of their own (an anchor)
//! instead of resting at an edge, where those apps write their own.

use editor::captions::{Caption, CaptionId, CaptionPosition, CaptionTrack, MIN_FONT_SIZE, SelectMode, StyleChange, WordTiming};
use serde_json::{Value, json};

use super::texts::{Kind, style_one};
use super::Session;

/// Covered at the top and at the bottom of a tall frame, in frame heights:
/// about the most of the three apps.
const TOP: f32 = 0.11;
const BOTTOM: f32 = 0.22;
/// The column of buttons on the right: where it starts across, and its top
/// and bottom.
const SIDE: [f32; 3] = [0.87, 0.45, 0.78];
/// Between a caption and what is covered, or another caption.
const GAP: f32 = 0.012;
/// The engine's margin around what it places, in frame heights.
const MARGIN: f32 = 16.0 / 360.0;
/// The engine's space beside words, in frame heights.
const BESIDE: f32 = 8.0 / 360.0;
/// Under this size the engine draws letters no smaller.
const SMALLEST_FONT: f32 = 15.0;

/// A text whose letters were made smaller while it was written: as it was,
/// and as it became. It grows back with the word gone.
pub(super) struct Shrunk {
    item: (Kind, CaptionId),
    from: (f32, f32),
    to: (f32, f32),
}

fn size(item: &Caption) -> (f32, f32) {
    (item.style.font_size, item.style.scale)
}

/// Cuts an item as the engine does. A caption with a place of its own shares
/// its words out too: the engine would show them all on both sides, as a
/// text's.
pub(super) fn split_caption(track: &mut CaptionTrack, id: CaptionId, time: f64) -> Option<CaptionId> {
    let whole = track.get(id)?.clone();
    let second = track.split(id, time)?;
    let times = whole.word_times();
    if whole.anchor.is_none() || times.len() < 2 {
        return Some(second);
    }
    let at = time - whole.start;
    let said = times.iter().filter(|word| (word.start + word.end) / 2.0 <= at).count().clamp(1, times.len() - 1);
    let word = whole.text.split_whitespace().nth(said)?;
    let (before, after) = whole.text.split_at(word.as_ptr() as usize - whole.text.as_ptr() as usize);
    track.set_text(id, before.trim_end().to_string());
    track.set_text(second, after.to_string());
    let known = !whole.words.is_empty();
    let (first_words, second_words) = times.split_at(if known { said } else { 0 });
    let later = second_words.iter().map(|word| WordTiming { start: word.start - at, end: word.end - at });
    track.set_words(id, first_words.to_vec());
    track.set_words(second, if known { later.collect() } else { Vec::new() });
    Some(second)
}

impl Session {
    pub(super) fn caption_ids(&self) -> Vec<CaptionId> {
        self.captions.captions().iter().map(|item| item.id).collect()
    }

    /// Cuts the selected captions, leaving the second parts selected. False
    /// when none is there.
    pub(super) fn split_captions(&mut self, time: f64) -> bool {
        let selected: Vec<CaptionId> = self.captions.selected_captions().map(|item| item.id).collect();
        let mut split = false;
        for id in selected {
            if let Some(half) = split_caption(&mut self.captions, id, time) {
                self.captions.select(id, SelectMode::Toggle);
                self.captions.select(half, SelectMode::Toggle);
                split = true;
            }
        }
        split
    }

    /// Whether the video is for the apps that lay things over it: 2:3 or
    /// taller.
    fn is_tall(&self) -> bool {
        let (width, height) = self.video.output_size();
        2 * height >= 3 * width
    }

    /// The parts of the frame those apps cover, in fractions of it, for
    /// guides: null unless it is tall.
    pub(super) fn covered(&self) -> Value {
        if self.is_tall() { json!({ "top": TOP, "bottom": BOTTOM, "side": SIDE }) } else { Value::Null }
    }

    /// How wide the words in the middle of a tall frame may be and stay clear
    /// of the buttons, in frame widths.
    const CLEAR: f32 = 2.0 * (SIDE[0] - GAP - 0.5);

    /// Height over width, of the frame.
    fn shape(&self) -> f32 {
        let (width, height) = self.video.output_size();
        height as f32 / width as f32
    }

    /// The wrapping that breaks lines at `CLEAR`.
    fn clear_wrap(&self) -> f32 {
        let beside = 2.0 * BESIDE * self.shape();
        (Self::CLEAR - beside) / (1.0 - 2.0 * MARGIN * self.shape() - beside)
    }

    /// Makes new items break their lines before the column of buttons, if
    /// they are in the middle of a tall frame, beside it. It stays with them:
    /// what is typed later breaks there too.
    pub(super) fn keep_off_buttons(&mut self, kind: Kind, ids: &[CaptionId]) {
        if !self.is_tall() {
            return;
        }
        let highs = self.sizes(kind, ids);
        let wrap = self.clear_wrap();
        for (id, (_, high)) in ids.iter().zip(highs) {
            let Some(item) = self.items(kind).get(*id) else { continue };
            let beside = match item.anchor {
                Some((x, y)) => (x - 0.5).abs() < 1e-3 && y + high / 2.0 > SIDE[1] && y - high / 2.0 < SIDE[2],
                None => item.style.position != CaptionPosition::Top,
            };
            if beside && item.shape.is_none() && item.style.wrap_width == 1.0 {
                style_one(self.items_mut(kind), *id, &[StyleChange::WrapWidth(wrap)]);
            }
        }
    }

    /// The box of each item, in frame widths and heights. One that shows
    /// nothing has none.
    fn sizes(&self, kind: Kind, ids: &[CaptionId]) -> Vec<(f32, f32)> {
        let (width, height) = self.video.output_size();
        ids.iter()
            .map(|id| {
                // One at a time: together those at an edge would stack up.
                let area = self.painter.0.boxes(width, height, self.items(kind).get(*id).into_iter()).pop().flatten();
                area.map_or((0.0, 0.0), |area| (area.width / width as f32, area.height / height as f32))
            })
            .collect()
    }

    /// Makes the letters of these smaller, all by as much, until the longest
    /// word is inside the frame: lines only break between words. What was
    /// enlarged or turned on purpose may well reach past it.
    pub(super) fn fit_words(&mut self, kind: Kind, ids: &[CaptionId]) {
        let plain = |item: &&Caption| item.shape.is_none() && item.style.scale <= 1.0 && item.style.rotation == 0.0;
        let ids: Vec<CaptionId> =
            ids.iter().filter_map(|id| self.items(kind).get(*id)).filter(plain).map(|item| item.id).collect();
        let shape = self.shape();
        let clear_wrap = self.is_tall().then(|| self.clear_wrap());
        // Its own margin around the words shrinks along, so once isn't enough.
        for _ in 0..4 {
            let sizes = self.sizes(kind, &ids);
            let over = ids.iter().zip(sizes).filter_map(|(id, (wide, _))| {
                let style = &self.items(kind).get(*id)?.style;
                let padding = 2.0 * style.background_padding * style.font_size * style.scale * 2.0 / 3.0 / 360.0;
                // Those made to keep off the buttons do so with a long word too.
                let clear = clear_wrap.is_some_and(|wrap| (style.wrap_width - wrap).abs() < 1e-3);
                let words = if clear { Self::CLEAR } else { 1.0 - 2.0 * MARGIN * shape };
                let room = (words + padding * shape).min(1.0);
                (wide > room + 1e-3).then_some(room / wide)
            });
            let Some(by) = over.min_by(f32::total_cmp) else { break };
            for id in &ids {
                let Some((font, scale)) = self.items(kind).get(*id).map(size) else { continue };
                let smaller = (font * by).max(SMALLEST_FONT.min(font));
                let mut changes = vec![StyleChange::FontSize(smaller.max(MIN_FONT_SIZE))];
                if smaller > font * by {
                    changes.push(StyleChange::Scale(scale * by * font / smaller));
                }
                style_one(self.items_mut(kind), *id, &changes);
            }
        }
    }

    /// New words for an item. They stay inside the frame, and a caption
    /// grows away from its edge.
    pub(super) fn write(&mut self, kind: Kind, id: CaptionId, text: String) {
        let shrunk = self.shrunk.take_if(|shrunk| shrunk.item == (kind, id));
        let mut before = None;
        // Its edge is where it is seen: at the size it has now, not at the
        // one it had before it was made smaller.
        self.keeping_edges(kind, &[id], |session| {
            if let Some(shrunk) = shrunk
                && session.items(kind).get(id).is_some_and(|item| size(item) == shrunk.to)
            {
                let (font, scale) = shrunk.from;
                style_one(session.items_mut(kind), id, &[StyleChange::FontSize(font), StyleChange::Scale(scale)]);
            }
            before = session.items(kind).get(id).map(size);
            session.items_mut(kind).set_text(id, text);
            session.fit_words(kind, &[id]);
        });
        let after = self.items(kind).get(id).map(size);
        if let (Some(from), Some(to)) = (before, after)
            && from != to
        {
            self.shrunk = Some(Shrunk { item: (kind, id), from, to });
        }
    }

    /// Captions with a place of their own keep their lower edge where it is
    /// (the upper one at the top) when `change` makes them taller.
    pub(super) fn keeping_edges(&mut self, kind: Kind, ids: &[CaptionId], change: impl FnOnce(&mut Self)) {
        if kind == Kind::Text {
            return change(self);
        }
        let before = self.sizes(kind, ids);
        change(self);
        let after = self.sizes(kind, ids);
        for (index, id) in ids.iter().enumerate() {
            let Some((position, (x, y))) = self.captions.get(*id).and_then(|item| Some((item.style.position, item.anchor?)))
            else {
                continue;
            };
            let grown = (after[index].1 - before[index].1) / 2.0;
            let y = match position {
                CaptionPosition::Top => y + grown,
                CaptionPosition::Middle => y,
                CaptionPosition::Bottom => y - grown,
            };
            self.captions.set_anchor(*id, (x, y));
        }
    }

    /// Captions just made: whole words, and in a tall frame clear of what is
    /// covered.
    pub(super) fn settle_captions(&mut self, ids: &[CaptionId]) {
        self.keep_off_buttons(Kind::Caption, ids);
        self.fit_words(Kind::Caption, ids);
        if self.is_tall() {
            self.stand(ids);
        }
    }

    /// Puts captions in a place of their own where their position says. Those
    /// shown at the same time go one above the other.
    pub(super) fn stand(&mut self, ids: &[CaptionId]) {
        let (top, bottom) = if self.is_tall() { (TOP + GAP, BOTTOM + GAP) } else { (MARGIN, MARGIN) };
        for (index, id) in ids.iter().enumerate() {
            let Some(item) = self.captions.get(*id) else { continue };
            let (start, end, position) = (item.start, item.end, item.style.position);
            let high = self.sizes(Kind::Caption, &[*id])[0].1;
            let mut y = match position {
                CaptionPosition::Top => top + high / 2.0,
                CaptionPosition::Middle => 0.5,
                CaptionPosition::Bottom => 1.0 - bottom - high / 2.0,
            };
            // Those still to come don't have their place yet.
            let there = self.captions.captions().iter().filter(|other| {
                other.start < end && start < other.end && other.anchor.is_some() && !ids[index..].contains(&other.id)
            });
            let there: Vec<(CaptionId, f32)> = there.map(|other| (other.id, other.anchor.unwrap_or_default().1)).collect();
            let highs = self.sizes(Kind::Caption, &there.iter().map(|(id, _)| *id).collect::<Vec<_>>());
            let mut there: Vec<(f32, f32)> = there.into_iter().zip(highs).map(|((_, y), (_, high))| (y, high)).collect();
            let up = position != CaptionPosition::Top;
            there.sort_by(|a, b| if up { b.0.total_cmp(&a.0) } else { a.0.total_cmp(&b.0) });
            for (other, other_high) in there {
                let apart = (high + other_high) / 2.0 + GAP;
                if (y - other).abs() < apart - 1e-4 {
                    y = if up { other - apart } else { other + apart };
                }
            }
            self.captions.set_anchor(*id, (0.5, y));
        }
    }

    /// A new text in a tall frame ends above what is covered at the bottom.
    pub(super) fn lift_text(&mut self, id: CaptionId) {
        let Some((x, y)) = self.texts.get(id).and_then(|item| item.anchor).filter(|_| self.is_tall()) else { return };
        let high = self.sizes(Kind::Text, &[id])[0].1;
        self.texts.set_anchor(id, (x, y.min(1.0 - BOTTOM - GAP - high / 2.0)));
    }
}
