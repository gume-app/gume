//! What takes an assistant's calls longer than an answer may: captions and
//! exports. The call gives the name of a job, and later ones ask after it.

use super::*;
use crate::autocaption::Cue;
use crate::export::{ExportFormat, ExportOptions, ExportQuality, OutputOptions, Resolution, needs_fine_model};
use crate::video_track::TranscriptionPlan;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MakeCaptions {
    request: String,
    language: Option<String>,
    source: Option<String>,
    color: Option<String>,
    template: Option<String>,
    position: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportVideo {
    name: Option<String>,
    resolution: Option<String>,
    quality: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OneJob {
    job: String,
}

/// Finished jobs remembered, for whoever asks late.
const REMEMBERED: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Captions,
    Export,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Captions => "captions",
            Self::Export => "export",
        }
    }

    fn progress(self, project: &Project) -> Option<&ExportProgress> {
        match self {
            Self::Captions => project.autocaption.as_ref(),
            Self::Export => project.export.as_ref(),
        }
    }
}

/// One job, running until it has an end.
pub(super) struct Job {
    id: String,
    kind: Kind,
    cancel: Arc<AtomicBool>,
    end: Option<Answered<Value>>,
}

impl Job {
    fn state(&self) -> &'static str {
        match &self.end {
            Some(Ok(_)) => "done",
            // Whoever stopped it: the assistant, or the person.
            _ if self.cancel.load(Ordering::SeqCst) => "cancelled",
            Some(Err(_)) => "failed",
            None => "running",
        }
    }

    fn report(&self, project: &Project) -> Value {
        let state = self.state();
        let mut value = json!({"job": self.id, "state": state});
        match &self.end {
            Some(Ok(result)) => value["result"] = result.clone(),
            Some(Err(error)) if state == "failed" => {
                value["error"] = json!({"code": error.code, "message": error.message});
            }
            None if state == "running" => value["percent"] = percent(self.kind.progress(project)),
            _ => {}
        }
        value
    }
}

fn percent(progress: Option<&ExportProgress>) -> Value {
    let fraction = progress.map_or(0.0, |progress| progress.fraction.clamp(0.0, 1.0));
    ((fraction * 100.0).round() as u32).into()
}

/// What captions were asked for, until they are heard.
pub(crate) struct Wanted {
    request: String,
    source: CaptionSource,
    plan: TranscriptionPlan,
    changes: Vec<StyleChange>,
}

/// Gets the end of a job, once it is there.
pub(crate) type Report<T> = Box<dyn FnOnce(&mut Project, T, &mut Context<Project>)>;

/// Where each piece of sound sits, however loud it is.
fn same_timing(a: &TranscriptionPlan, b: &TranscriptionPlan) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    near(a.start, b.start)
        && near(a.end, b.end)
        && a.sources.len() == b.sources.len()
        && a.sources.iter().zip(&b.sources).all(|(a, b)| {
            a.path == b.path
                && a.reversed == b.reversed
                && near(a.start, b.start)
                && near(a.source_start, b.source_start)
                && near(a.duration, b.duration)
                && near(a.speed, b.speed)
        })
}

/// A name for a file from what an assistant gave, or why not.
fn wanted_name(text: &str) -> Answered<String> {
    if text.contains(['/', '\\']) {
        return bad("`name` is only a name: Gume always saves in the person's Videos folder.");
    }
    let text = name(text);
    let text = match text.to_lowercase().strip_suffix(".mp4") {
        // Lowering may change how long letters are, but not ".mp4".
        Some(_) => text[..text.len() - 4].to_string(),
        None => text,
    };
    let mut kept = String::new();
    for c in text.chars() {
        let c = if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c };
        // Files' names are limited in bytes, and a number may follow.
        if kept.len() + c.len_utf8() > 200 {
            break;
        }
        kept.push(c);
    }
    let kept = kept.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if kept.is_empty() {
        return bad("`name` must have letters or numbers.");
    }
    // Windows keeps these for devices, whatever comes after a dot.
    let stem = kept.split('.').next().unwrap_or(kept).trim().to_uppercase();
    let numbered = |of: &str| stem.strip_prefix(of).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT");
    Ok(if device { format!("Video {kept}") } else { kept.to_string() })
}

/// Makes a new empty file of that name, so that nothing else can take it:
/// "name 2.mp4" and so on if there is one already.
fn reserved(folder: &Path, name: &str, project: &Project) -> Answered<PathBuf> {
    for number in 1..1000 {
        let numbered = if number == 1 { format!("{name}.mp4") } else { format!("{name} {number}.mp4") };
        let path = folder.join(numbered);
        // One the project misses, and may find again.
        if project.uses_file(&path) {
            continue;
        }
        match std::fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return refuse("failed", "The Videos folder can't be written to. Ask the person to export from Gume."),
        }
    }
    refuse("failed", "There are too many files with that name. Give another `name`.")
}

/// Removes the file made to keep the name, if nothing came of it.
fn release_name(path: &Path) {
    if std::fs::metadata(path).is_ok_and(|file| file.is_file() && file.len() == 0) {
        let _ = std::fs::remove_file(path);
    }
}

fn best_model() -> Option<Quality> {
    Quality::ALL.into_iter().rev().find(|quality| quality.is_downloaded())
}

fn language(wanted: &str) -> Answered<Language> {
    let wanted = wanted.trim().to_lowercase();
    // "pt-BR" is "pt".
    let code = wanted.split(['-', '_']).next().unwrap_or_default();
    let mut all = Language::ALL.into_iter();
    match all.find(|item| item.label().to_lowercase() == wanted || item.code_str() == code) {
        Some(found) => Ok(found),
        None => bad("Gume doesn't know that `language`. Use a name from get_project `languages`, or leave it out."),
    }
}

impl Assistant {
    /// Whether a tool is one of those here.
    pub(crate) fn is_about_jobs(tool: &str) -> bool {
        matches!(tool, "make_captions" | "export_video" | "check_job" | "cancel_job")
    }

    /// What `get_project` says is running, the person's own work too.
    pub(super) fn running(&self, project: &Project) -> Vec<Value> {
        let mut running = Vec::new();
        for kind in [Kind::Captions, Kind::Export] {
            let Some(progress) = kind.progress(project) else { continue };
            let own = self.jobs.iter().find(|job| job.kind == kind && job.end.is_none());
            let id = own.map_or(kind.name(), |job| &job.id);
            running.push(json!({"job": id, "state": "running", "percent": percent(Some(progress))}));
        }
        running
    }

    fn begun(&mut self, kind: Kind, cancel: Arc<AtomicBool>) -> String {
        self.begun_jobs += 1;
        // Another number than the last time Gume was open.
        let id = format!("{}-{}", kind.name(), self.first_job + self.begun_jobs);
        self.jobs.push(Job { id: id.clone(), kind, cancel, end: None });
        if self.jobs.len() > REMEMBERED {
            // One still running has to be found, to be followed and stopped.
            if let Some(oldest) = self.jobs.iter().position(|job| job.end.is_some()) {
                self.jobs.remove(oldest);
            }
        }
        id
    }

    /// The job of this kind that is running came to its end.
    fn ended(&mut self, kind: Kind, end: Answered<Value>) {
        if let Some(job) = self.jobs.iter_mut().rev().find(|job| job.kind == kind && job.end.is_none()) {
            job.end = Some(end);
        }
    }

    pub(crate) fn check_job(&self, project: &Project, arguments: Value) -> Answered<Value> {
        let OneJob { job: id } = read(arguments)?;
        if let Some(job) = self.jobs.iter().find(|job| job.id == id) {
            return Ok(job.report(project));
        }
        // One the person started has no more to it than this.
        let own = [Kind::Captions, Kind::Export].into_iter().find(|kind| kind.name() == id);
        match own.and_then(|kind| kind.progress(project)) {
            Some(progress) => Ok(json!({"job": id, "state": "running", "percent": percent(Some(progress))})),
            None => bad("There is no such job. Call get_project to see what is running."),
        }
    }

    pub(crate) fn cancel_job(&mut self, arguments: Value) -> Answered<Value> {
        let OneJob { job: id } = read(arguments)?;
        match self.jobs.iter().find(|job| job.id == id) {
            Some(job) => {
                if job.end.is_none() {
                    job.cancel.store(true, Ordering::SeqCst);
                }
                Ok(json!({"job": id, "state": job.state()}))
            }
            None => bad("There is no such job of yours. What the person started is theirs to stop."),
        }
    }

    /// The person pressed Stop.
    pub(crate) fn cancel_all(&mut self) {
        for job in self.jobs.iter().filter(|job| job.end.is_none()) {
            job.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// What to listen to, and how the captions are to look.
    fn wanted(project: &Project, arguments: Value) -> Answered<(Wanted, Language)> {
        let MakeCaptions { request, language: spoken, source, color, template, position } = read(arguments)?;
        let request = request_text(&request)?;
        let changes = StyleCaptions { color, template, position, ..StyleCaptions::nothing() }.changes()?;
        let spoken = spoken.map_or(Ok(project.caption_language), |wanted| language(&wanted))?;
        let source = match source.as_deref() {
            None | Some("all") => CaptionSource::All,
            Some("main") => CaptionSource::Main,
            Some(id) => match project.video.lanes().iter().find(|lane| lane.id.to_string() == id) {
                Some(lane) => CaptionSource::Lane(lane.id),
                None => return bad("`source` must be `all`, `main` or the id of a track in get_project."),
            },
        };
        if project.recording.is_some() {
            return refuse("busy", "The person is recording a voice-over. Try again when they are done.");
        }
        if project.autocaption.is_some() {
            return refuse("busy", "Captions are already being made. Wait for them.");
        }
        let Some(plan) = project.video.transcription_plan(source) else {
            return bad("There is no sound to listen to there.");
        };
        Ok((Wanted { request, source, plan, changes }, spoken))
    }

    /// Starts listening. `report` is to bring the outcome back to `heard`.
    pub(crate) fn make_captions(
        &mut self,
        project: &mut Project,
        arguments: Value,
        report: impl FnOnce(Wanted) -> Report<Option<Result<Vec<Cue>, String>>>,
        cx: &mut Context<Project>,
    ) -> Answered<Value> {
        let (wanted, language) = Self::wanted(project, arguments)?;
        let Some(quality) = best_model() else {
            project.open_browser(BrowserTab::Captions, cx);
            return refuse(
                "model_missing",
                "Gume needs a speech model first, a one time download. Its Captions tab is open now: \
                 ask the person to choose one there and press download, then try again.",
            );
        };
        let plan = wanted.plan.clone();
        let cancel = project.write_captions(plan, quality, language, report(wanted), cx);
        Ok(json!({"job": self.begun(Kind::Captions, cancel)}))
    }

    /// Captions came, or didn't. Gives the state for `Project::restore`.
    fn place(
        &mut self,
        project: &mut Project,
        wanted: Wanted,
        heard: Option<Result<Vec<Cue>, String>>,
    ) -> Answered<(Value, Option<EditState>)> {
        let cues = match heard {
            None => return refuse("project_changed", "The person opened another project. No captions were made."),
            Some(Err(error)) => return refuse("failed", format!("{error}. No captions were made.")),
            Some(Ok(cues)) => cues,
        };
        let now = project.video.transcription_plan(wanted.source);
        if !now.is_some_and(|now| same_timing(&now, &wanted.plan)) {
            return refuse(
                "timeline_changed",
                "The clips were moved or cut while Gume was listening, so the captions would be out of place \
                 and weren't added. Read the project again, then make them anew.",
            );
        }
        let before = project.snapshot();
        let mut state = before.clone();
        let count = cues.len();
        let first = cues.first().map(|cue| cue.0);
        let mut edit = if count == 0 {
            Edit::new(state, "No speech was found: the captions are as they were".into())
        } else {
            let TranscriptionPlan { start, end, .. } = wanted.plan;
            if wanted.source == CaptionSource::All {
                state.captions.replace_all(cues);
            } else {
                state.captions.replace_range(start, end, cues);
            }
            let there = |item: &&crate::captions::Caption| item.start < end && item.end > start;
            let made: Vec<_> = state.captions.captions().iter().filter(there).map(|item| item.id).collect();
            state.captions.clear_selection();
            for id in made {
                state.captions.select(id, SelectMode::Toggle);
            }
            for change in wanted.changes {
                state.captions.apply_style(change);
            }
            Edit::new(state, format!("Made {}", counted(count, "caption")))
        };
        edit.at = first;
        self.commit(project, wanted.request, before, edit)
    }

    /// `place`, and the job is over. Gives its answer and the state to show.
    pub(crate) fn heard(
        &mut self,
        project: &mut Project,
        wanted: Wanted,
        heard: Option<Result<Vec<Cue>, String>>,
    ) -> (Answered<Value>, Option<EditState>) {
        // Heard to the end just before it was stopped.
        let running = self.jobs.iter().rev().find(|job| job.kind == Kind::Captions && job.end.is_none());
        let cancelled = running.is_some_and(|job| job.cancel.load(Ordering::SeqCst));
        let placed = match heard {
            Some(Ok(_)) if cancelled => refuse("cancelled", "It was cancelled. No captions were made."),
            heard => self.place(project, wanted, heard),
        };
        let (end, state) = match placed {
            Ok((answer, state)) => (Ok(answer), state),
            Err(error) => (Err(error), None),
        };
        self.ended(Kind::Captions, end.clone());
        (end, state)
    }

    /// Starts writing a new file. `report` is to bring the outcome back to
    /// `exported`.
    pub(crate) fn export_video(
        &mut self,
        project: &mut Project,
        arguments: Value,
        report: impl FnOnce(PathBuf) -> Report<Result<(), String>>,
        cx: &mut Context<Project>,
    ) -> Answered<Value> {
        let ExportVideo { name: given, resolution, quality } = read(arguments)?;
        let resolution = match resolution.as_deref() {
            None | Some("1080p") => Resolution::P1080,
            Some("720p") => Resolution::P720,
            Some("2K") => Resolution::P1440,
            Some("4K") => Resolution::P2160,
            Some("source") => Resolution::Source,
            Some(_) => return bad("`resolution` must be one of: 720p, 1080p, 2K, 4K, source."),
        };
        let quality = match quality.as_deref() {
            None | Some("recommended") => ExportQuality::Recommended,
            Some("smaller") => ExportQuality::Smaller,
            Some("higher") => ExportQuality::Higher,
            Some(_) => return bad("`quality` must be one of: smaller, recommended, higher."),
        };
        let name = match &given {
            Some(given) => wanted_name(given)?,
            None => wanted_name(&project.name().replace(['/', '\\'], "-")).unwrap_or_else(|_| "Video".into()),
        };
        if project.recording.is_some() {
            return refuse("busy", "The person is recording a voice-over. Try again when they are done.");
        }
        if project.export.is_some() {
            return refuse("busy", "A video is being exported already. Wait for it.");
        }
        if project.duration() <= 0.0 {
            return refuse("needs_person", "The timeline is empty. Ask the person to drag their videos into Gume.");
        }
        let output = OutputOptions { format: ExportFormat::Mp4, ..OutputOptions::default() };
        if needs_fine_model(&project.video, &output) {
            project.open_export(Some(ExportFormat::Mp4), cx);
            return refuse(
                "model_missing",
                "Removing a background in fine quality needs a one time download. \
                 Ask the person to press download in the window that is open in Gume, then try again.",
            );
        }
        let path = reserved(&crate::paths::videos_dir(), &name, project)?;
        let file = file_name(&path.to_string_lossy());
        let options = ExportOptions { resolution, quality, frame_rate: None };
        let cancel = project.write_file(path.clone(), output, options, report(path), cx);
        Ok(json!({"job": self.begun(Kind::Export, cancel), "file": file}))
    }

    pub(crate) fn exported(&mut self, path: &Path, done: Result<(), String>) {
        let end = match done {
            Ok(()) => Ok(json!({"file": file_name(&path.to_string_lossy()), "where": "the person's Videos folder"})),
            Err(error) => {
                release_name(path);
                refuse("failed", format!("{error}. No file was made."))
            }
        };
        self.ended(Kind::Export, end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::assistant::tests::Bench;

    fn cues() -> Vec<Cue> {
        [(1.0, 3.0, "ola"), (20.0, 22.0, "gente")].map(|(a, b, text)| (a, b, text.to_string().into())).into()
    }

    /// Asks for captions without anyone listening for real.
    fn asked(bench: &mut Bench, arguments: Value) -> Answered<Wanted> {
        // Nothing can be heard in a file that isn't there, unless it is said.
        let (wanted, _) = Assistant::wanted(&bench.project, arguments)?;
        bench.assistant.begun(Kind::Captions, Arc::default());
        Ok(wanted)
    }

    fn placed(bench: &mut Bench, wanted: Wanted, heard: Option<Result<Vec<Cue>, String>>) -> Answered<Value> {
        let (end, state) = bench.assistant.heard(&mut bench.project, wanted, heard);
        if let Some(state) = state {
            bench.put(state);
        }
        end
    }

    fn last(bench: &Bench) -> Value {
        bench.assistant.jobs.last().unwrap().report(&bench.project)
    }

    #[test]
    fn captions_come_styled_and_are_part_of_the_request() {
        let mut bench = Bench::captioned();
        let before = bench.project.snapshot();
        let request = "upright with yellow captions";
        bench.call("set_format", json!({"request": request, "format": "9:16", "fill": false})).unwrap();
        let wanted = asked(&mut bench, json!({"request": request, "color": "#FFD60A", "language": "pt-BR"})).unwrap();
        assert_eq!(last(&bench)["state"], "running");
        let answer = placed(&mut bench, wanted, Some(Ok(cues()))).unwrap();
        assert_eq!(answer["changed"], "Made 2 captions");
        let made = bench.project.captions.captions();
        assert!(made.len() == 2 && made.iter().all(|item| item.style.color == 0x00FF_D60A));
        let report = last(&bench);
        assert_eq!((report["state"].as_str(), &report["result"]), (Some("done"), &answer));
        bench.undo();
        assert!(before.same_content(&bench.project.snapshot()), "one step");
    }

    #[test]
    fn captions_that_would_be_out_of_place_are_not_added() {
        let mut bench = Bench::captioned();
        let ask = json!({"request": "captions"});
        let wanted = asked(&mut bench, ask.clone()).unwrap();
        let clip = bench.project.video.selected().unwrap();
        // Louder is no reason, faster is.
        bench.project.video.set_volume(clip, 0.5);
        let louder = asked(&mut bench, ask.clone()).unwrap();
        assert!(same_timing(&wanted.plan, &louder.plan));
        bench.project.video.set_speed(clip, 2.0);
        let before = bench.project.snapshot();
        assert_eq!(placed(&mut bench, wanted, Some(Ok(cues()))).unwrap_err().code, "timeline_changed");
        assert_eq!(placed(&mut bench, louder, None).unwrap_err().code, "project_changed");
        let wanted = asked(&mut bench, ask.clone()).unwrap();
        assert_eq!(placed(&mut bench, wanted, Some(Err("Out of memory".into()))).unwrap_err().code, "failed");
        assert_eq!(last(&bench)["error"]["code"], "failed");
        // Nothing heard leaves what there was.
        let wanted = asked(&mut bench, ask).unwrap();
        assert!(placed(&mut bench, wanted, Some(Ok(Vec::new()))).is_ok());
        assert!(before.same_content(&bench.project.snapshot()));
    }

    #[test]
    fn wrong_wishes_are_refused_before_listening() {
        let mut bench = Bench::new();
        for wrong in [
            json!({}),
            json!({"request": "x", "color": "yellow"}),
            json!({"request": "x", "language": "klingon"}),
            json!({"request": "x", "source": "99"}),
            json!({"request": "x", "folder": "/tmp"}),
        ] {
            assert_eq!(asked(&mut bench, wrong.clone()).err().map(|error| error.code), Some("bad_input"), "{wrong}");
        }
        assert!(bench.assistant.jobs.is_empty());
        assert_eq!(language("português").unwrap().code_str(), "pt");
    }

    #[test]
    fn jobs_are_followed_and_stopped() {
        let mut bench = Bench::new();
        let cancel = Arc::new(AtomicBool::new(false));
        bench.project.export = Some(ExportProgress { fraction: 0.42, cancel: cancel.clone() });
        assert_eq!(bench.assistant.check_job(&bench.project, json!({"job": "export"})).unwrap()["percent"], 42);
        assert!(bench.assistant.cancel_job(json!({"job": "export"})).is_err(), "the person's own");
        let job = bench.assistant.begun(Kind::Export, cancel.clone());
        let listed = bench.call("get_project", json!({})).unwrap()["jobs"].clone();
        assert_eq!(listed, json!([{"job": job, "state": "running", "percent": 42}]));
        let ask = json!({"job": job});
        assert_eq!(bench.assistant.cancel_job(ask.clone()).unwrap()["state"], "cancelled");
        assert!(cancel.load(Ordering::SeqCst));
        bench.assistant.ended(Kind::Export, refuse("failed", "Export cancelled"));
        let report = bench.assistant.check_job(&bench.project, ask).unwrap();
        assert!(report["state"] == "cancelled" && report.get("error").is_none(), "{report}");
        assert!(bench.assistant.check_job(&bench.project, json!({"job": "export-1"})).is_err());
    }

    #[test]
    fn exports_never_take_a_name_in_use() {
        let folder = std::env::temp_dir().join(format!("gume-names-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("trip.mp4"), "the person's").unwrap();
        let mut bench = Bench::new();
        let project = crate::project::tests::with_clip(folder.join("trip 2.mp4"));
        let path = reserved(&folder, "trip", &project).unwrap();
        assert_eq!(path, folder.join("trip 3.mp4"), "2 is missing, but in the project");
        assert_eq!(reserved(&folder, "trip", &project).unwrap(), folder.join("trip 4.mp4"));
        // Failing leaves nothing behind, and touches nothing else.
        bench.assistant.begun(Kind::Export, Arc::default());
        bench.assistant.exported(&path, Err("The disk is full".into()));
        assert!(!path.exists() && last(&bench)["state"] == "failed");
        release_name(&folder.join("trip.mp4"));
        assert_eq!(std::fs::read_to_string(folder.join("trip.mp4")).unwrap(), "the person's");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_have_no_folder_and_fit_every_system() {
        for wrong in ["../x", "a/b", "C:\\x", "", " . ", "\u{202e}"] {
            assert!(wanted_name(wrong).is_err(), "{wrong}");
        }
        for (given, made) in [
            ("Férias 2026.mp4", "Férias 2026"),
            ("a: b?", "a- b-"),
            (".hidden", "hidden"),
            ("con", "Video con"),
            ("Lpt1.x", "Video Lpt1.x"),
            ("LPT10", "LPT10"),
        ] {
            assert_eq!(wanted_name(given).unwrap(), made);
        }
        assert!(wanted_name(&"é".repeat(400)).unwrap().len() <= 200);
    }
}
