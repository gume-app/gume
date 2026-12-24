//! What the app is built with that asks for its licence to come along.

use gpui::{AnyElement, Context, Window, div, prelude::*, px};

use super::Shell;
use crate::components::{Section, dialog};
use crate::theme::ActiveTheme;

const APACHE: &str = include_str!("../../../../crates/editor/models/LICENSE-APACHE");

/// Its section, name, where it comes from, and its licence.
const LICENCES: [(&str, &str, &str, &str); 4] = [
    (
        "licence-selfie",
        "MediaPipe selfie segmentation (Apache 2.0)",
        "Finds people for Remove background, Fast. By Google; part of the app, as converted at \
         huggingface.co/onnx-community/mediapipe_selfie_segmentation.",
        APACHE,
    ),
    (
        "licence-modnet",
        "MODNet (Apache 2.0)",
        "Finds people for Remove background, Fine. By Zhanghan Ke and others; downloaded when asked for, from \
         huggingface.co/Xenova/modnet.",
        APACHE,
    ),
    ("licence-inter", "Inter (SIL Open Font License)", "The font.", include_str!("../../assets/fonts/LICENSE")),
    ("licence-lucide", "Lucide (ISC)", "The icons.", include_str!("../../assets/icons/LICENSE")),
];

impl Shell {
    pub(super) fn licences_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = window.theme().colors.muted_foreground;
        let small = move |text: &'static str| div().text_size(px(11.)).text_color(muted).child(text);
        let content = div()
            .flex()
            .flex_col()
            .child(small("OpenCut is open source, under the MIT licence. FFmpeg's licence is in the app's FFmpeg folder."))
            .children(LICENCES.map(|(id, name, about, licence)| {
                Section::new(id, name).closed().child(small(about)).child(small(licence))
            }));
        let shell = cx.entity();
        dialog("licences-backdrop", 620., 0., "Licences", content, window, move |_, cx| {
            shell.update(cx, |this, cx| {
                this.licences_open = false;
                cx.notify();
            })
        })
    }
}
