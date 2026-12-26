//! What can be dragged from the browser to the timeline or the preview.
//!
//! On the thing dragged: `.on_drag(DragItem::new(..), drag_preview)`. Where
//! it can land: `.on_drag_move::<DragItem>(..)` and `.on_drop::<DragItem>(..)`.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, ObjectFit, Pixels, Point, Render, RenderImage, SharedString, Window, div,
    img, prelude::*, px,
};

use crate::assets::{FONT, Icon};
use crate::captions::{CaptionTemplate, ShapeKind, TextPreset};
use crate::components::{icon_view, one_line};
use crate::look::FilterKind;
use crate::project::{DropPlace, Project};
use crate::theme::ActiveTheme;
use crate::video_track::{ClipId, MediaId, TransitionKind};
use editor::effects::EffectKind;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Dragged {
    Media(MediaId),
    Text(TextPreset),
    Template(CaptionTemplate),
    Shape(ShapeKind),
    Transition(TransitionKind),
    Effect(EffectKind),
    Filter(FilterKind),
}

/// Something being dragged, and how to show it under the mouse.
#[derive(Clone)]
pub(crate) struct DragItem {
    pub what: Dragged,
    pub label: SharedString,
    pub icon: Icon,
    pub picture: Option<Arc<RenderImage>>,
}

impl DragItem {
    /// Named and pictured after what it is; for media use
    /// `Project::drag_media`.
    pub(crate) fn new(what: Dragged) -> Self {
        let (label, icon) = match what {
            Dragged::Media(_) => ("Media", Icon::Film),
            Dragged::Text(preset) => (preset.label(), Icon::Type),
            Dragged::Template(template) => (template.label(), Icon::Captions),
            Dragged::Shape(kind) => (kind.label(), Icon::Shapes),
            Dragged::Transition(kind) => (kind.label(), Icon::Blend),
            Dragged::Effect(kind) => (kind.label(), Icon::Sparkles),
            Dragged::Filter(kind) => (kind.label(), Icon::Palette),
        };
        Self { what, label: label.into(), icon, picture: None }
    }
}

/// Where on the timeline the mouse let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Landing {
    pub place: DropPlace,
    /// The clip under the mouse, for effects and filters.
    pub clip: Option<ClipId>,
    /// Timeline seconds.
    pub time: f64,
}

impl Project {
    /// A media item to drag, with its name and thumbnail.
    pub(crate) fn drag_media(&self, media: MediaId) -> DragItem {
        let asset = self.video.asset(media);
        let still = asset.is_some_and(|asset| asset.info.still);
        let several = self.picked_with(media).len();
        let icon = match asset.map(|asset| asset.info.video.is_some()) {
            Some(false) => Icon::Music,
            _ if still => Icon::Image,
            _ => Icon::Film,
        };
        DragItem {
            what: Dragged::Media(media),
            label: match asset {
                _ if several > 1 => format!("{several} files").into(),
                Some(asset) => asset.name.clone().into(),
                None => "Media".into(),
            },
            icon,
            picture: self.thumbnails.get(&media).cloned(),
        }
    }

    /// What goes along when a media item is dragged: all those selected, if
    /// it is one of them.
    pub(crate) fn picked_with(&self, media: MediaId) -> Vec<MediaId> {
        if self.ui.selected_media.contains(&media) { self.ui.selected_media.clone() } else { vec![media] }
    }

    /// Does what dropping `what` on the timeline means. Effects and filters
    /// go on the clip under the mouse, transitions on the nearest cut.
    pub(crate) fn drop_on_timeline(&mut self, what: Dragged, landing: Landing, cx: &mut Context<Self>) {
        match what {
            Dragged::Media(media) => match self.picked_with(media).as_slice() {
                [_] => {
                    self.drop_media(media, landing.place, landing.time, cx);
                }
                several => self.drop_all_media(several, landing.place, landing.time, cx),
            },
            Dragged::Text(preset) => {
                self.add_styled_text(preset, Some(landing.time), cx);
            }
            Dragged::Shape(kind) => {
                self.add_shape(kind, Some(landing.time), cx);
            }
            Dragged::Template(template) => self.apply_template(template, cx),
            Dragged::Transition(kind) => self.drop_transition(kind, landing.time, cx),
            Dragged::Effect(kind) => {
                if let Some(clip) = self.landing_clip(landing.clip, cx) {
                    self.add_effect(clip, kind, cx);
                }
            }
            Dragged::Filter(kind) => {
                if let Some(clip) = self.landing_clip(landing.clip, cx) {
                    self.set_filter(clip, Some(kind), cx);
                }
            }
        }
    }

    /// What a click on `what` in the browser does: at the playhead, or on
    /// the selected clip.
    pub(crate) fn use_item(&mut self, what: Dragged, cx: &mut Context<Self>) {
        let clip = self.picture_target();
        if clip.is_none() && matches!(what, Dragged::Effect(_) | Dragged::Filter(_)) {
            self.status = Some("Select a clip first".into());
            return cx.notify();
        }
        if let (Some(clip), Dragged::Effect(_) | Dragged::Filter(_)) = (clip, what)
            && !self.video.is_selected(clip)
        {
            self.select_clip(clip, cx);
        }
        self.drop_on_timeline(what, Landing { place: DropPlace::Main, clip, time: self.playhead }, cx);
    }

    fn landing_clip(&mut self, clip: Option<ClipId>, cx: &mut Context<Self>) -> Option<ClipId> {
        let Some(clip) = clip else {
            self.status = Some("Drop it on a clip".into());
            cx.notify();
            return None;
        };
        if !self.video.is_selected(clip) {
            self.select_clip(clip, cx);
        }
        Some(clip)
    }
}

/// What follows the mouse.
pub(crate) struct DragPreview {
    item: DragItem,
    /// Where on the dragged thing the mouse took it.
    grabbed: Point<Pixels>,
}

/// The constructor `on_drag` asks for.
pub(crate) fn drag_preview(
    item: &DragItem,
    grabbed: Point<Pixels>,
    _: &mut Window,
    cx: &mut App,
) -> Entity<DragPreview> {
    let item = item.clone();
    cx.new(|_| DragPreview { item, grabbed })
}

impl Render for DragPreview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = window.theme().colors;
        // GPUI keeps the corner where the dragged thing was: come to the mouse.
        div().pl(self.grabbed.x + px(10.)).pt(self.grabbed.y + px(6.)).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .max_w(px(200.))
                .p_1()
                .pr_2()
                .rounded(px(8.))
                .border_1()
                .border_color(colors.primary)
                .bg(colors.popover.opacity(0.95))
                .text_color(colors.popover_foreground)
                .font_family(FONT)
                .text_xs()
                .shadow_lg()
                .child(match self.item.picture.clone() {
                    Some(picture) => img(picture)
                        .w(px(56.))
                        .h(px(32.))
                        .rounded(px(5.))
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.))
                        .child(icon_view(self.item.icon, 15., colors.muted_foreground))
                        .into_any_element(),
                })
                .child(one_line(self.item.label.clone())),
        )
    }
}
