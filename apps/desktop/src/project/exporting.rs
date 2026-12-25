//! Writing the timeline to a file.

use super::assistant::Report;
use super::*;
use crate::export::{ExportEvent, ExportFormat, ExportJob, ExportOptions, OutputOptions, needs_fine_model};

impl Project {
    /// Opens the export window, set to `format` if given.
    pub(crate) fn open_export(&mut self, format: Option<ExportFormat>, cx: &mut Context<Self>) {
        if self.duration() <= 0.0 {
            return self.say("Nothing to export: the timeline is empty", cx);
        }
        self.export_dialog = true;
        if let Some(format) = format {
            self.export_output.format = format;
        }
        cx.notify();
        if self.export_formats.is_empty() {
            // Trying HEVC takes a moment.
            let asking = cx.background_spawn(async {
                ExportFormat::ALL.into_iter().filter(|format| format.is_available()).collect()
            });
            cx.spawn(async move |this, cx| {
                let formats: Vec<ExportFormat> = asking.await;
                let _ = this.update(cx, |project, cx| {
                    project.export_formats = formats;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// What the export window's choices amount to now.
    pub(crate) fn output_now(&self) -> OutputOptions {
        let range = match self.export_output.format {
            ExportFormat::Png => Some((self.playhead, self.playhead)),
            _ => self.marked_range().filter(|_| self.export_marks),
        };
        OutputOptions { range, ..self.export_output }
    }

    /// Asks where to save, then renders in the background what the export
    /// window says.
    pub(crate) fn export(&mut self, cx: &mut Context<Self>) {
        self.export_as(self.output_now(), cx)
    }

    /// Saves the frame at the playhead as a picture.
    pub(crate) fn save_frame(&mut self, cx: &mut Context<Self>) {
        let range = Some((self.playhead, self.playhead));
        self.export_as(OutputOptions { format: ExportFormat::Png, range, ..OutputOptions::default() }, cx)
    }

    fn export_as(&mut self, output: OutputOptions, cx: &mut Context<Self>) {
        if needs_fine_model(&self.video, &output) {
            // The window offers the download.
            return self.open_export(Some(output.format), cx);
        }
        self.export_dialog = false;
        cx.notify();
        if self.export.is_some() {
            return;
        }
        if self.duration() <= 0.0 {
            return self.say("Nothing to export: the timeline is empty", cx);
        }
        let directory = crate::paths::videos_dir();
        let extension = output.format.extension();
        let name = match &self.file {
            Some(_) => format!("{}.{extension}", self.name()),
            None => format!("Gume export.{extension}"),
        };
        let chosen = cx.prompt_for_new_path(&directory, Some(&name));
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let mut path = match chosen.await {
                Ok(Ok(Some(path))) => path,
                // No file dialogs on this desktop (Linux without a portal):
                // save under a free name in the videos folder.
                Ok(Err(_)) => crate::paths::unused(directory.join(name)),
                _ => return,
            };
            if path.extension().is_none() {
                path.set_extension(extension);
                path = crate::paths::unused(path);
            }
            let _ = this.update(cx, |project, cx| {
                if project.generation == generation {
                    project.start_export(path, output, cx)
                }
            });
        })
        .detach();
    }

    fn start_export(&mut self, path: PathBuf, output: OutputOptions, cx: &mut Context<Self>) {
        if self.uses_file(&path) {
            return self.say(FILE_IN_USE, cx);
        }
        // An assistant may have begun one while the person chose the name.
        if self.export.is_some() {
            return self.say("Not exported: another export is still being written. Try again after it", cx);
        }
        self.write_file(path, output, self.export_options, Box::new(|_, _, _| {}), cx);
    }

    /// Writes the timeline to `path` and tells `report` how that ended.
    /// Whoever sets what this returns cancels it.
    pub(super) fn write_file(
        &mut self,
        path: PathBuf,
        output: OutputOptions,
        options: ExportOptions,
        report: Report<Result<(), String>>,
        cx: &mut Context<Self>,
    ) -> Arc<AtomicBool> {
        self.pause_or_stop(cx);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = ExportJob {
            video: self.video.clone(),
            captions: self.captions.clone(),
            texts: self.texts.clone(),
            duration: self.duration(),
            options,
        };
        let events = crate::export::spawn_as(job, output, path.clone(), cancel.clone());
        self.export = Some(ExportProgress { fraction: 0.0, cancel: cancel.clone() });
        self.exported = None;
        self.say("Exporting…", cx);

        cx.spawn(async move |this, cx| {
            let done = loop {
                match events.recv_async().await {
                    Ok(ExportEvent::Progress(fraction)) => {
                        let _ = this.update(cx, |project, cx| {
                            if let Some(export) = &mut project.export {
                                export.fraction = fraction;
                            }
                            cx.notify();
                        });
                    }
                    Ok(ExportEvent::Done { encoder }) => break Ok(encoder),
                    Ok(ExportEvent::Failed(error)) => break Err(error),
                    Err(_) => break Err("The export stopped unexpectedly".into()),
                }
            };
            let _ = this.update(cx, |project, cx| {
                project.export = None;
                project.status = Some(match &done {
                    Ok(encoder) => format!("Exported {} ({encoder})", path.display()).into(),
                    Err(error) => error.clone().into(),
                });
                if done.is_ok() {
                    project.exported = Some(path);
                }
                report(project, done.map(|_| ()), cx);
                cx.notify();
            });
        })
        .detach();
        cancel
    }
}
