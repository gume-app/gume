//! Removing the background behind people: its settings, and the model its
//! fine quality downloads.

use super::*;
use editor::cutout::{self, Cutout, DownloadEvent};

/// Clips of a selection that had it on already keep their settings.
fn switch(look: &mut Look, on: bool) {
    look.cutout = on.then(|| look.cutout.unwrap_or_default());
}

impl Project {
    /// Removes the background of a clip (and of those selected with it), or
    /// brings it back.
    pub(crate) fn remove_background(&mut self, clip: ClipId, on: bool, cx: &mut Context<Self>) {
        self.edit_looks(clip, true, cx, |look| switch(look, on));
    }

    /// Changes how the background is removed, in the selected clips where
    /// it is.
    pub(crate) fn edit_cutouts(
        &mut self,
        clip: ClipId,
        new_step: bool,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Cutout),
    ) {
        self.edit_looks(clip, new_step, cx, |look| {
            if let Some(cutout) = &mut look.cutout {
                change(cutout);
            }
        });
    }

    /// How far along the download of the fine model is, while there is one.
    pub(crate) fn fine_model_download(&self) -> Option<f32> {
        self.fine_model_download.as_ref().map(|job| job.fraction)
    }

    pub(crate) fn cancel_fine_model(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.fine_model_download {
            job.cancel.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    pub(crate) fn download_fine_model(&mut self, cx: &mut Context<Self>) {
        if self.fine_model_download.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let events = cutout::spawn_download(cutout::Quality::Fine, cancel.clone());
        self.fine_model_download = Some(ExportProgress { fraction: 0.0, cancel });
        cx.notify();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv_async().await {
                let _ = this.update(cx, |project, cx| {
                    project.fine_model_event(event);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn fine_model_event(&mut self, event: DownloadEvent) {
        let status = match event {
            DownloadEvent::Progress(fraction) => {
                if let Some(job) = &mut self.fine_model_download {
                    job.fraction = fraction;
                }
                return;
            }
            DownloadEvent::Done => "Fine background removal is ready".into(),
            DownloadEvent::Failed(error) => error.into(),
        };
        self.fine_model_download = None;
        self.status = Some(status);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::with_clip;
    use super::*;
    use editor::cutout::Quality;

    #[test]
    fn backgrounds_go_from_several_clips_at_once() {
        let mut project = with_clip("a.mp4");
        let main = project.video.selected().unwrap();
        let media = project.video.media()[0].id;
        let over = project.video.add_to_lane(LaneKind::Video, media, 0.0).unwrap();
        let fine = Cutout { quality: Quality::Fine, edge: 0.5, softness: 0.1 };
        project.change_looks(&[over], |look| look.cutout = Some(fine));

        project.change_looks(&[main, over], |look| switch(look, true));
        let cutout = |project: &Project, clip| project.look_now(clip).unwrap().cutout;
        assert_eq!(cutout(&project, main), Some(Cutout::default()));
        assert_eq!(cutout(&project, over), Some(fine), "what was set stays");
        project.change_looks(&[main, over], |look| switch(look, false));
        assert_eq!((cutout(&project, main), cutout(&project, over)), (None, None));
    }

    #[test]
    fn a_model_download_ends_with_a_message() {
        let mut project = Project::new();
        let job = || Some(ExportProgress { fraction: 0.0, cancel: Arc::default() });
        project.fine_model_download = job();
        project.fine_model_event(DownloadEvent::Progress(0.5));
        assert_eq!((project.fine_model_download(), project.status.is_some()), (Some(0.5), false));
        project.fine_model_event(DownloadEvent::Done);
        assert_eq!((project.fine_model_download(), project.status.is_some()), (None, true));
        project.fine_model_download = job();
        project.fine_model_event(DownloadEvent::Failed("Cancelled".into()));
        assert_eq!((project.fine_model_download(), project.status), (None, Some("Cancelled".into())));
    }
}
