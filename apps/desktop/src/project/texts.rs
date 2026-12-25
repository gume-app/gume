//! Texts, shapes and captions. See `motion` for `new_step`.

use super::*;
use crate::captions::{CaptionTemplate, Shape, ShapeKind, StyleChange, TextPreset as LookPreset};

/// How long a new text or shape shows.
const TEXT_DURATION: f64 = 3.0;

impl Project {
    /// Adds a text with a ready-made look at `time` (`None`: the playhead)
    /// and selects it.
    pub(crate) fn add_styled_text(
        &mut self,
        preset: LookPreset,
        time: Option<f64>,
        cx: &mut Context<Self>,
    ) -> CaptionId {
        let start = time.unwrap_or(self.playhead);
        // Where such a text usually goes.
        let anchor = match preset {
            LookPreset::SubtitleBar | LookPreset::News => (0.5, 0.85),
            _ => (0.5, 0.5),
        };
        self.checkpoint();
        self.clear_selection(cx);
        let id = self.texts.add_text(start, TEXT_DURATION, "Text".into(), preset.style(), anchor);
        self.ui.inspector_tab = InspectorTab::Text;
        self.edited(cx);
        id
    }

    /// Adds a shape at `time` (`None`: the playhead) and selects it.
    pub(crate) fn add_shape(&mut self, kind: ShapeKind, time: Option<f64>, cx: &mut Context<Self>) -> CaptionId {
        let start = time.unwrap_or(self.playhead);
        self.checkpoint();
        self.clear_selection(cx);
        let id = self.texts.add_shape(start, TEXT_DURATION, Shape::new(kind), (0.5, 0.5));
        self.ui.inspector_tab = InspectorTab::Text;
        self.edited(cx);
        id
    }

    /// `apply_style` for sliders: one undo step for a whole drag.
    pub(crate) fn change_style(&mut self, change: StyleChange, new_step: bool, cx: &mut Context<Self>) {
        if new_step {
            self.checkpoint();
        }
        self.captions.apply_style(change);
        self.texts.apply_style(change);
        cx.notify();
    }

    /// A look that follows the spoken words: for the selected captions, or
    /// all of them when none is selected.
    pub(crate) fn apply_template(&mut self, template: CaptionTemplate, cx: &mut Context<Self>) {
        if self.captions.captions().is_empty() {
            return self.say("Add captions first, or let Gume write them", cx);
        }
        self.edit(cx, |project| {
            let selected = project.selected();
            if selected.captions.is_empty() {
                project.captions.select_all();
            }
            project.captions.apply_style(StyleChange::Template(template));
            if selected.captions.is_empty() {
                project.captions.clear_selection();
            }
        });
    }

    /// Moves a text's center, in fractions of the frame, live while
    /// dragging: call `checkpoint` when the drag begins.
    pub(crate) fn place_text(&mut self, id: CaptionId, anchor: (f32, f32), cx: &mut Context<Self>) {
        self.texts.set_anchor(id, anchor);
        cx.notify();
    }

    /// Joins the selected neighbours into one.
    pub(crate) fn merge_selected(&mut self, cx: &mut Context<Self>) {
        self.checkpoint();
        let merged = [&mut self.captions, &mut self.texts]
            .into_iter()
            .any(|track| track.selection_len() > 1 && track.merge_selected());
        self.edited(cx);
        if !merged {
            self.say("Select captions next to each other to join them", cx);
        }
    }

    pub(crate) fn merge_with_next(&mut self, track: TextTrack, id: CaptionId, cx: &mut Context<Self>) {
        if !self.edit(cx, |project| project.track_mut(track).merge_next(id)) {
            self.say("There is nothing like it right after to join", cx);
        }
    }

    /// Splits one text or caption at the playhead.
    pub(crate) fn split_item(&mut self, track: TextTrack, id: CaptionId, cx: &mut Context<Self>) {
        let at = self.playhead;
        if self.edit(cx, |project| project.track_mut(track).split(id, at)).is_none() {
            self.say("Put the playhead inside it to split it", cx);
        }
    }

    /// Sets when a text or caption shows, in timeline seconds.
    pub(crate) fn set_item_span(
        &mut self,
        track: TextTrack,
        id: CaptionId,
        start: f64,
        end: f64,
        cx: &mut Context<Self>,
    ) {
        self.edit(cx, |project| retime(project.track_mut(track), id, start, end));
    }

    /// Where `find` is, on both tracks.
    pub(crate) fn find_text(&self, find: &str, match_case: bool) -> Vec<(TextTrack, CaptionId)> {
        if find.is_empty() {
            return Vec::new();
        }
        let on = |which| self.track(which).find_text(find, match_case).into_iter().map(move |id| (which, id));
        on(TextTrack::Captions).chain(on(TextTrack::Texts)).collect()
    }

    /// Replaces `find` in every caption and text; returns how many times.
    pub(crate) fn replace_text(
        &mut self,
        find: &str,
        with: &str,
        match_case: bool,
        cx: &mut Context<Self>,
    ) -> usize {
        if find.is_empty() {
            return 0;
        }
        let count = self.edit(cx, |project| {
            project.captions.replace_text(find, with, match_case)
                + project.texts.replace_text(find, with, match_case)
        });
        self.say(if count == 0 { "Nothing found".into() } else { format!("Replaced {count}") }, cx);
        count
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_can_move_anywhere() {
        let mut track = CaptionTrack::default();
        let id = track.add_caption(4.0);
        for (start, end) in [(10.0, 12.0), (1.0, 2.0), (1.5, 9.0), (0.0, 1.0)] {
            retime(&mut track, id, start, end);
            let item = track.get(id).unwrap();
            assert!((item.start - start).abs() < 1e-9 && (item.end - end).abs() < 1e-9, "{start}..{end}");
        }
    }
}
