//! Getting the model for fine background removal: in the inspector where it
//! is chosen, and in the export window where it is needed.

use editor::cutout::Quality;
use gpui::{AnyElement, Entity, Window, div, prelude::*};

use super::on_project;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant, progress_bar};
use crate::project::Project;

/// The download button, or how far along the download is. Only for when
/// the model isn't here yet.
pub(crate) fn fine_model(entity: &Entity<Project>, project: &Project, window: &Window) -> AnyElement {
    let Some(part) = project.fine_model_download() else {
        return div()
            .flex()
            .child(
                Button::new("download-fine", format!("Download the Fine model ({} MB)", Quality::Fine.megabytes()))
                    .with_icon(Icon::Download)
                    .size(ButtonSize::Small)
                    .variant(ButtonVariant::Outline)
                    .on_click(on_project(entity, |project, cx| project.download_fine_model(cx))),
            )
            .into_any_element();
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .child(progress_bar(part, window))
        .child(format!("{:.0}%", part * 100.0))
        .child(
            Button::new("cancel-fine", "Cancel")
                .size(ButtonSize::Small)
                .variant(ButtonVariant::Ghost)
                .on_click(on_project(entity, |project, cx| project.cancel_fine_model(cx))),
        )
        .into_any_element()
}
