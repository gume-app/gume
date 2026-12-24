mod browser;
mod fine_model;
mod inspector;
mod preview;
mod timeline;

pub(crate) use browser::Browser;
pub(crate) use fine_model::fine_model;
pub(crate) use inspector::Inspector;
pub(crate) use preview::Preview;
pub(crate) use timeline::Timeline;

use gpui::{App, ClickEvent, Entity, Window};

use crate::project::Project;

/// Click handler that runs `action` on the project.
pub(crate) fn on_project(
    project: &Entity<Project>,
    action: impl Fn(&mut Project, &mut gpui::Context<Project>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let project = project.clone();
    move |_, _, cx| project.update(cx, |project, cx| action(project, cx))
}

pub(crate) fn format_duration(seconds: f64) -> String {
    crate::captions::format_timestamp(seconds)
}
