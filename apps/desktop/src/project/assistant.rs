//! What an assistant may do with the open project: the tools listed in
//! `apps/assistant/src/tools.json`, as `apps/assistant/PROTOCOL.md` has them.
//!
//! A call is checked, works on a copy of the project on another thread, and
//! only what succeeds goes in, if the project is still the one it was made
//! for. No tool takes or gives the place of a file. What the project says is
//! material written by anyone: it goes out cleaned, in fields of its own.

mod jobs;

use std::panic::{AssertUnwindSafe, catch_unwind};

use editor::pauses::{NoPauses, PauseOptions};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::pauses::{Listening, moved, spoken, why_locked, why_none};
use super::*;
use crate::captions::{CaptionPosition, CaptionTemplate, Highlight, MAX_FONT_SIZE, MIN_FONT_SIZE, MIN_ITEM};
use crate::captions::{StyleChange, TextPreset as LookPreset};
use crate::video_track::{Aspect, FitMode};

pub(crate) use jobs::{Report, Wanted};

const MAX_REQUEST: usize = 80;
const MAX_CAPTION: usize = 1000;
const MAX_TITLE: usize = 500;
const MAX_NAME: usize = 100;
const MAX_TIME: f64 = 360_000.0;
const MAX_RANGES: usize = 200;
const MAX_FIXES: usize = 100;
const MAX_IDS: usize = 1000;
const MAX_MUSIC: usize = 50;
/// Assistants cut answers off at 40,000 characters: the lists of a page stay
/// well under that, with room for the rest.
const PAGE: usize = 30_000;

/// Why a call wasn't done. The project is as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub code: &'static str,
    /// Says what to do next.
    pub message: String,
}

pub(crate) type Answered<T> = Result<T, Refusal>;

pub(crate) fn refuse<T>(code: &'static str, message: impl AsRef<str>) -> Answered<T> {
    Err(Refusal { code, message: clean(message.as_ref(), 500).0 })
}

fn bad<T>(message: impl AsRef<str>) -> Answered<T> {
    refuse("bad_input", message)
}

// --- What goes in -------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GetProject {
    from: Option<f64>,
    to: Option<f64>,
    page: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GetCaptions {
    from: Option<f64>,
    to: Option<f64>,
    words: Option<bool>,
    page: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CutPauses {
    request: String,
    shortest: Option<f64>,
    keep: Option<f64>,
    music_tracks: Option<Vec<String>>,
    preview: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Range {
    from: f64,
    to: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveRanges {
    request: String,
    revision: u64,
    ranges: Vec<Range>,
    music_tracks: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StyleCaptions {
    request: String,
    ids: Option<Vec<CaptionId>>,
    color: Option<String>,
    highlight_color: Option<String>,
    template: Option<String>,
    size: Option<f64>,
    bold: Option<bool>,
    uppercase: Option<bool>,
    background: Option<bool>,
    position: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fix {
    id: CaptionId,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixCaptions {
    request: String,
    changes: Vec<Fix>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AddTitle {
    request: String,
    revision: u64,
    text: String,
    at: f64,
    duration: Option<f64>,
    look: Option<String>,
    position: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetFormat {
    request: String,
    format: String,
    fill: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UndoRequest {
    request: String,
}

#[derive(Debug)]
enum Call {
    GetProject(GetProject),
    GetCaptions(GetCaptions),
    CutPauses(CutPauses),
    RemoveRanges(RemoveRanges),
    StyleCaptions(StyleCaptions),
    FixCaptions(FixCaptions),
    AddTitle(AddTitle),
    SetFormat(SetFormat),
    UndoRequest(UndoRequest),
}

fn read<T: DeserializeOwned>(arguments: Value) -> Answered<T> {
    if !arguments.is_object() {
        return bad("The arguments must be an object.");
    }
    serde_json::from_value(arguments).or_else(|error| bad(format!("Check the arguments: {error}.")))
}

/// The same words are the same request, however they are spaced.
fn request_text(text: &str) -> Answered<String> {
    let text = one_line(text);
    if text.is_empty() || text.chars().count() > MAX_REQUEST {
        return bad(format!("`request` must say what the person asked for in 1 to {MAX_REQUEST} characters."));
    }
    Ok(text)
}

fn within(name: &str, value: Option<f64>, least: f64, most: f64) -> Answered<()> {
    match value {
        Some(value) if !(least..=most).contains(&value) => {
            bad(format!("`{name}` must be between {least} and {most}."))
        }
        _ => Ok(()),
    }
}

fn at_most(name: &str, count: usize, most: usize) -> Answered<()> {
    if count > most { bad(format!("`{name}` takes at most {most}.")) } else { Ok(()) }
}

impl Call {
    /// Reads a call and checks all that can be checked without the project.
    fn read(tool: &str, arguments: Value) -> Answered<Self> {
        let mut call = match tool {
            "get_project" => Self::GetProject(read(arguments)?),
            "get_captions" => Self::GetCaptions(read(arguments)?),
            "cut_pauses" => Self::CutPauses(read(arguments)?),
            "remove_ranges" => Self::RemoveRanges(read(arguments)?),
            "style_captions" => Self::StyleCaptions(read(arguments)?),
            "fix_captions" => Self::FixCaptions(read(arguments)?),
            "add_title" => Self::AddTitle(read(arguments)?),
            "set_format" => Self::SetFormat(read(arguments)?),
            "undo_request" => Self::UndoRequest(read(arguments)?),
            _ => return refuse("unknown_tool", "This version of Gume doesn't have that tool."),
        };
        if let Some(request) = call.request_mut() {
            *request = request_text(request)?;
        }
        match &call {
            Self::GetProject(GetProject { from, to, page }) | Self::GetCaptions(GetCaptions { from, to, page, .. }) => {
                within("from", *from, 0.0, MAX_TIME)?;
                within("to", *to, 0.0, MAX_TIME)?;
                if *page == Some(0) {
                    return bad("Pages count from 1.");
                }
            }
            Self::CutPauses(CutPauses { shortest, keep, music_tracks, .. }) => {
                within("shortest", *shortest, SHORTEST_PAUSE.0, SHORTEST_PAUSE.1)?;
                within("keep", *keep, KEEP_OF_PAUSE.0, KEEP_OF_PAUSE.1)?;
                at_most("music_tracks", music_tracks.as_ref().map_or(0, Vec::len), MAX_MUSIC)?;
            }
            Self::RemoveRanges(RemoveRanges { ranges, music_tracks, .. }) => {
                at_most("ranges", ranges.len(), MAX_RANGES)?;
                at_most("music_tracks", music_tracks.as_ref().map_or(0, Vec::len), MAX_MUSIC)?;
                if ranges.is_empty() {
                    return bad("Give at least one range.");
                }
                for Range { from, to } in ranges {
                    within("from", Some(*from), 0.0, MAX_TIME)?;
                    within("to", Some(*to), 0.0, MAX_TIME)?;
                    if from >= to {
                        return bad(format!("The range from {from} to {to} ends before it starts."));
                    }
                }
            }
            Self::StyleCaptions(StyleCaptions { ids, size, .. }) => {
                within("size", *size, MIN_FONT_SIZE.into(), MAX_FONT_SIZE.into())?;
                at_most("ids", ids.as_ref().map_or(0, Vec::len), MAX_IDS)?;
            }
            Self::FixCaptions(FixCaptions { changes, .. }) => {
                at_most("changes", changes.len(), MAX_FIXES)?;
                if changes.is_empty() {
                    return bad("Give at least one change.");
                }
            }
            Self::AddTitle(AddTitle { at, duration, .. }) => {
                within("at", Some(*at), 0.0, MAX_TIME)?;
                within("duration", *duration, MIN_ITEM, 3600.0)?;
            }
            Self::SetFormat(_) | Self::UndoRequest(_) => {}
        }
        Ok(call)
    }

    fn request_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::GetProject(_) | Self::GetCaptions(_) => None,
            Self::CutPauses(CutPauses { request, .. })
            | Self::RemoveRanges(RemoveRanges { request, .. })
            | Self::StyleCaptions(StyleCaptions { request, .. })
            | Self::FixCaptions(FixCaptions { request, .. })
            | Self::AddTitle(AddTitle { request, .. })
            | Self::SetFormat(SetFormat { request, .. })
            | Self::UndoRequest(UndoRequest { request }) => Some(request),
        }
    }

    /// Whether it may change the project.
    fn edits(&self) -> bool {
        match self {
            Self::GetProject(_) | Self::GetCaptions(_) => false,
            Self::CutPauses(call) => call.preview != Some(true),
            _ => true,
        }
    }

    /// The project its times were read from, if it has any.
    fn revision(&self) -> Option<u64> {
        match self {
            Self::RemoveRanges(call) => Some(call.revision),
            Self::AddTitle(call) => Some(call.revision),
            _ => None,
        }
    }

    fn takes_time_out(&self) -> bool {
        self.edits() && matches!(self, Self::CutPauses(_) | Self::RemoveRanges(_))
    }
}

// --- What goes out ------------------------------------------------------

/// Marks that aren't seen, but turn text around or hide some in it.
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// Text without control or direction marks, line breaks aside, and no longer
/// than `most`; and whether some of it was left out for that.
fn clean(text: &str, most: usize) -> (String, bool) {
    let text = text.replace("\r\n", "\n").replace(['\r', '\u{2028}', '\u{2029}'], "\n").replace('\t', " ");
    let mut seen = text.chars().filter(|c| *c == '\n' || !(c.is_control() || is_hidden(*c)));
    let kept = seen.by_ref().take(most).collect();
    (kept, seen.next().is_some())
}

fn one_line(text: &str) -> String {
    clean(text, usize::MAX).0.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn name(text: &str) -> String {
    one_line(text).chars().take(MAX_NAME).collect()
}

/// What a file is called, without its folder.
fn file_name(text: &str) -> String {
    name(text.rsplit(['/', '\\']).next().unwrap_or(text))
}

/// Milliseconds are enough, and shorter to read.
fn seconds(time: f64) -> f64 {
    (time * 1000.0).round() / 1000.0
}

fn length(value: &Value) -> usize {
    value.to_string().chars().count() + 1
}

/// Shares items out to pages that aren't too long. There is always one.
fn paged(items: impl Iterator<Item = Value>) -> Vec<Vec<Value>> {
    let (mut pages, mut used) = (vec![Vec::new()], 0);
    for item in items {
        let long = length(&item);
        if used + long > PAGE && used > 0 {
            pages.push(Vec::new());
            used = 0;
        }
        used += long;
        pages.last_mut().expect("there is one").push(item);
    }
    pages
}

fn page_of<T>(mut pages: Vec<T>, page: Option<usize>) -> Answered<(T, usize, usize)> {
    let (page, count) = (page.unwrap_or(1), pages.len());
    if page > count {
        return bad(format!("There are only {count} pages."));
    }
    Ok((pages.swap_remove(page - 1), page, count))
}

fn track_id(track: TrackId) -> String {
    match track {
        TrackId::Main => "main".into(),
        TrackId::Lane(id) => id.to_string(),
    }
}

// --- Names of choices ---------------------------------------------------

fn choice<T: Copy>(what: &str, wanted: &str, all: &[T], label: fn(T) -> &'static str) -> Answered<T> {
    let wanted = wanted.trim().to_lowercase();
    match all.iter().find(|item| label(**item).to_lowercase() == wanted) {
        Some(found) => Ok(*found),
        None => {
            let names: Vec<_> = all.iter().map(|item| label(*item)).collect();
            bad(format!("`{what}` must be one of: {}.", names.join(", ")))
        }
    }
}

fn color(what: &str, text: &str) -> Answered<u32> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()));
    match digits.and_then(|digits| u32::from_str_radix(digits, 16).ok()) {
        Some(color) => Ok(color),
        None => bad(format!("`{what}` must be a color like #FFD60A.")),
    }
}

impl StyleCaptions {
    fn nothing() -> Self {
        Self {
            request: String::new(),
            ids: None,
            color: None,
            highlight_color: None,
            template: None,
            size: None,
            bold: None,
            uppercase: None,
            background: None,
            position: None,
        }
    }

    /// The changes it asks for, the whole look first: the rest adjusts it.
    fn changes(&self) -> Answered<Vec<StyleChange>> {
        let mut changes = Vec::new();
        if let Some(template) = &self.template {
            changes.push(StyleChange::Template(choice(
                "template",
                template,
                &CaptionTemplate::ALL,
                CaptionTemplate::label,
            )?));
        }
        if let Some(text) = &self.color {
            changes.push(StyleChange::Color(color("color", text)?));
        }
        if let Some(text) = &self.highlight_color {
            changes.push(StyleChange::HighlightColor(color("highlight_color", text)?));
        }
        if let Some(position) = &self.position {
            let position = choice("position", position, &CaptionPosition::ALL, CaptionPosition::label)?;
            changes.push(StyleChange::Position(position));
        }
        changes.extend(self.size.map(|size| StyleChange::FontSize(size as f32)));
        changes.extend(self.bold.map(StyleChange::Bold));
        changes.extend(self.uppercase.map(StyleChange::Uppercase));
        changes.extend(self.background.map(StyleChange::Background));
        Ok(changes)
    }
}

/// The tracks to treat as music, by the ids `get_project` gave.
fn music_lanes(video: &VideoTrack, tracks: &Option<Vec<String>>) -> Answered<Vec<LaneId>> {
    let find = |id: &String| {
        let mut sounds = video.lanes().iter().filter(|lane| lane.kind == LaneKind::Audio);
        match sounds.find(|lane| lane.id.to_string() == *id) {
            Some(lane) => Ok(lane.id),
            None => bad("`music_tracks` takes the ids of tracks whose `kind` is `sound` in get_project."),
        }
    };
    tracks.iter().flatten().map(find).collect()
}

// --- Doing it -----------------------------------------------------------

/// A call with all it needs of the project, to be done on any thread.
pub(crate) struct Errand {
    call: Call,
    generation: u64,
    revision: u64,
    before: EditState,
    name: String,
    jobs: Vec<Value>,
    peaks: HashMap<MediaId, Arc<Vec<f32>>>,
    lost: Vec<MediaId>,
    unheard: HashSet<MediaId>,
}

/// What came of an errand, for `Assistant::finish`.
pub(crate) struct Outcome {
    errand: Errand,
    done: Answered<Done>,
}

impl Outcome {
    /// Whether finishing it would change the project.
    pub(crate) fn edits(&self) -> bool {
        matches!(self.done, Ok(Done::Edit(_) | Done::Undo))
    }
}

enum Done {
    Read(Map<String, Value>),
    Edit(Box<Edit>),
    Undo,
}

struct Edit {
    state: EditState,
    /// A sentence for the assistant to pass on.
    changed: String,
    warnings: Vec<String>,
    /// What was taken out of the timeline, or else when the change shows.
    cuts: Vec<(f64, f64)>,
    at: Option<f64>,
}

impl Edit {
    fn new(state: EditState, changed: String) -> Self {
        Self { state, changed, warnings: Vec::new(), cuts: Vec::new(), at: None }
    }
}

fn object(value: Value) -> Done {
    match value {
        Value::Object(map) => Done::Read(map),
        _ => Done::Read(Map::new()),
    }
}

/// A mistake in here must not take the editor, and the person's work, down.
fn guarded<T>(work: impl FnOnce() -> Answered<T>) -> Answered<T> {
    catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|_| refuse("failed", "Something went wrong in Gume. Nothing was changed."))
}

impl Errand {
    pub(crate) fn run(self) -> Outcome {
        Outcome { done: guarded(|| self.work()), errand: self }
    }

    fn work(&self) -> Answered<Done> {
        match &self.call {
            Call::GetProject(call) => self.get_project(call),
            Call::GetCaptions(call) => self.get_captions(call),
            Call::CutPauses(call) => self.cut_pauses(call),
            Call::RemoveRanges(call) => self.remove_ranges(call),
            Call::StyleCaptions(call) => self.style_captions(call),
            Call::FixCaptions(call) => self.fix_captions(call),
            Call::AddTitle(call) => self.add_title(call),
            Call::SetFormat(call) => self.set_format(call),
            Call::UndoRequest(_) => Ok(Done::Undo),
        }
    }

    /// The tracks with their clips, and the titles, in pages: the head of a
    /// track is repeated where its clips go on.
    fn contents(&self, shown: impl Fn(f64, f64) -> bool) -> Vec<(Vec<Value>, Vec<Value>)> {
        let video = &self.before.video;
        let mut pages = vec![(Vec::new(), Vec::new())];
        let mut used = 0;
        let clip = |id: ClipId, media: MediaId, start: f64, end: f64| {
            let file = video.asset(media).map_or(String::new(), |asset| file_name(&asset.name));
            json!({"id": id, "name": file, "start": seconds(start), "end": seconds(end)})
        };
        for track in video.tracks() {
            let (kind, music, locked, silent, clips): (_, _, _, _, Vec<Value>) = match track {
                TrackId::Main => {
                    let main = video.main_track();
                    let clips = video.placed().filter(|placed| shown(placed.start, placed.end()));
                    let clips = clips.map(|p| clip(p.clip.id, p.clip.media, p.start, p.end())).collect();
                    ("main", false, main.locked, main.muted || main.hidden, clips)
                }
                TrackId::Lane(id) => {
                    let Some(lane) = video.lanes().iter().find(|lane| lane.id == id) else { continue };
                    let clips = lane.clips.iter().filter(|clip| shown(clip.start, clip.end()));
                    let clips = clips.map(|c| clip(c.id, c.media, c.start, c.end())).collect();
                    let sound = lane.kind == LaneKind::Audio;
                    let kind = if sound { "sound" } else { "overlay" };
                    (kind, sound && lane.duck, lane.locked, lane.muted || lane.hidden, clips)
                }
            };
            let head = json!({
                "id": track_id(track), "name": name(&clips::track_name(video, track)), "kind": kind,
                "music": music, "locked": locked, "silent": silent, "clips": [],
            });
            let mut open = false;
            for clip in clips.into_iter().map(Some).chain([None]) {
                let long = clip.as_ref().map_or(0, length) + if open { 0 } else { length(&head) };
                if clip.is_none() && open {
                    break;
                }
                if used + long > PAGE && used > 0 {
                    pages.push((Vec::new(), Vec::new()));
                    (used, open) = (0, false);
                }
                let tracks = &mut pages.last_mut().expect("there is one").0;
                if !open {
                    tracks.push(head.clone());
                    used += length(&head);
                    open = true;
                }
                if let (Some(clip), Some(track)) = (clip, tracks.last_mut()) {
                    used += length(&clip);
                    track["clips"].as_array_mut().expect("made as one").push(clip);
                }
            }
        }
        for item in self.before.texts.captions().iter().filter(|item| shown(item.start, item.end)) {
            let (text, _) = clean(item.title(), MAX_TITLE);
            let title = json!({"id": item.id, "text": text, "start": seconds(item.start), "end": seconds(item.end)});
            let long = length(&title);
            if used + long > PAGE && used > 0 {
                pages.push((Vec::new(), Vec::new()));
                used = 0;
            }
            used += long;
            pages.last_mut().expect("there is one").1.push(title);
        }
        pages
    }

    fn get_project(&self, call: &GetProject) -> Answered<Done> {
        let video = &self.before.video;
        let shown = shown(call.from, call.to);
        let ((tracks, titles), page, pages) = page_of(self.contents(shown), call.page)?;
        let (width, height) = video.output_size();
        Ok(object(json!({
            "name": name(&self.name),
            "revision": self.revision,
            "duration": seconds(duration(&self.before)),
            "format": video.aspect().label(),
            "width": width,
            "height": height,
            "tracks": tracks,
            "titles": titles,
            "captions": self.before.captions.captions().len(),
            "looks": LookPreset::ALL.map(LookPreset::label),
            "templates": CaptionTemplate::ALL.map(CaptionTemplate::label),
            "languages": Language::ALL.map(Language::label),
            "jobs": self.jobs,
            "page": page,
            "pages": pages,
        })))
    }

    fn get_captions(&self, call: &GetCaptions) -> Answered<Done> {
        let shown = shown(call.from, call.to);
        let items = self.before.captions.captions().iter().filter(|item| shown(item.start, item.end));
        let items = items.map(|item| {
            let (text, shortened) = clean(&item.text, MAX_CAPTION);
            let mut value = json!({
                "id": item.id, "start": seconds(item.start), "end": seconds(item.end), "text": text,
            });
            if shortened {
                value["shortened"] = true.into();
            }
            if call.words == Some(true) {
                let said = text.split_whitespace().zip(item.word_times());
                let word = |(text, time): (&str, crate::captions::WordTiming)| {
                    json!({"text": text, "start": seconds(item.start + time.start), "end": seconds(item.start + time.end)})
                };
                value["words"] = said.map(word).collect();
                if item.words.is_empty() {
                    // Spread over the caption, not heard.
                    value["words_guessed"] = true.into();
                }
            }
            value
        });
        let (captions, page, pages) = page_of(paged(items), call.page)?;
        Ok(object(json!({"revision": self.revision, "captions": captions, "page": page, "pages": pages})))
    }

    /// Takes stretches of time out of a copy.
    fn without(&self, ranges: &[(f64, f64)], music: &[LaneId]) -> Answered<(EditState, f64)> {
        let mut state = self.before.clone();
        match state.remove_ranges(ranges, music) {
            Ok(gone) => Ok((state, gone)),
            Err(track) => refuse("locked_track", why_locked(&self.before.video, track)),
        }
    }

    fn cut_pauses(&self, call: &CutPauses) -> Answered<Done> {
        let video = &self.before.video;
        let usual = PauseOptions::default();
        let options =
            PauseOptions { shortest: call.shortest.unwrap_or(usual.shortest), keep: call.keep.unwrap_or(usual.keep) };
        let music = music_lanes(video, &call.music_tracks)?;
        let listening = Listening { video: video.clone(), peaks: self.peaks.clone(), music, options };
        let found = match listening.find() {
            Ok(found) => found,
            Err(why) => {
                let mut message = why_none(video, why, &self.lost, &self.unheard);
                let code = match why {
                    NoPauses::NotReady(media) => {
                        if !self.lost.contains(&media) && !self.unheard.contains(&media) {
                            message.push_str(" Try again in a few seconds.");
                        }
                        "sound_not_ready"
                    }
                    NoPauses::Unclear => {
                        message.push_str(" Nothing was cut. If a track holds only music, name it in `music_tracks`.");
                        "no_clear_pauses"
                    }
                    NoPauses::NoSound => "no_clear_pauses",
                };
                return refuse(code, message);
            }
        };
        let sum: f64 = found.iter().map(|(from, to)| to - from).sum();
        if call.preview == Some(true) {
            let first = found.iter().take(MAX_RANGES);
            let listed: Vec<_> = first.map(|(from, to)| json!({"from": seconds(*from), "to": seconds(*to)})).collect();
            let mut answer = json!({
                "pauses": listed, "count": found.len(), "seconds": seconds(sum), "revision": self.revision,
            });
            if found.len() > MAX_RANGES {
                answer["warnings"] = json!([format!("Only the first {MAX_RANGES} pauses are listed.")]);
            }
            return Ok(object(answer));
        }
        if found.is_empty() {
            let changed = format!("Found no pauses of {} or longer: nothing was cut", spoken(options.shortest));
            return Ok(Done::Edit(Box::new(Edit::new(self.before.clone(), changed))));
        }
        let (state, gone) = self.without(&found, &listening.music)?;
        let changed = format!("Cut {}, {} shorter", counted(found.len(), "pause"), spoken(gone));
        Ok(Done::Edit(Box::new(Edit { cuts: found, ..Edit::new(state, changed) })))
    }

    fn remove_ranges(&self, call: &RemoveRanges) -> Answered<Done> {
        let end = duration(&self.before);
        if let Some(late) = call.ranges.iter().find(|range| range.from >= end) {
            return bad(format!("The range at {} starts after the end, which is at {}.", late.from, seconds(end)));
        }
        let ranges: Vec<_> = call.ranges.iter().map(|range| (range.from, range.to.min(end))).collect();
        let (state, gone) = self.without(&ranges, &music_lanes(&self.before.video, &call.music_tracks)?)?;
        let changed = format!("Took out {}, {} shorter", counted(ranges.len(), "part"), spoken(gone));
        Ok(Done::Edit(Box::new(Edit { cuts: ranges, ..Edit::new(state, changed) })))
    }

    /// The captions with these ids, or all of them.
    fn captions(&self, ids: Option<&[CaptionId]>) -> Answered<Vec<CaptionId>> {
        let track = &self.before.captions;
        if track.captions().is_empty() {
            return bad("There are no captions yet. make_captions writes them.");
        }
        let Some(ids) = ids else {
            return Ok(track.captions().iter().map(|item| item.id).collect());
        };
        if ids.is_empty() {
            return bad("`ids` is empty. Leave it out for all the captions.");
        }
        match ids.iter().find(|id| track.get(**id).is_none()) {
            Some(id) => bad(format!("There is no caption {id}. Read the captions again.")),
            None => Ok(ids.to_vec()),
        }
    }

    fn style_captions(&self, call: &StyleCaptions) -> Answered<Done> {
        let changes = call.changes()?;
        if changes.is_empty() {
            return bad("Say what to change: color, template, size, position or another field.");
        }
        let ids: HashSet<_> = self.captions(call.ids.as_deref())?.into_iter().collect();
        let mut state = self.before.clone();
        state.captions.clear_selection();
        for id in &ids {
            state.captions.select(*id, SelectMode::Toggle);
        }
        for change in changes {
            state.captions.apply_style(change);
        }
        let marks = state.captions.selected_captions().any(|item| item.style.highlight != Highlight::None);
        let first = state.captions.selected_captions().map(|item| item.start).reduce(f64::min);
        let mut edit = Edit::new(state, format!("Changed the look of {}", counted(ids.len(), "caption")));
        edit.at = first;
        if call.highlight_color.is_some() && !marks {
            let warning = "These captions don't mark the spoken word, so highlight_color doesn't show. Give a template.";
            edit.warnings.push(warning.into());
        }
        Ok(Done::Edit(Box::new(edit)))
    }

    fn fix_captions(&self, call: &FixCaptions) -> Answered<Done> {
        let ids: Vec<_> = call.changes.iter().map(|change| change.id).collect();
        self.captions(Some(&ids))?;
        let mut state = self.before.clone();
        let (mut fixed, mut guessed, mut first) = (0, 0, None);
        for Fix { id, text } in &call.changes {
            let (text, long) = clean(text, MAX_CAPTION);
            let text = text.trim();
            if text.is_empty() || long {
                return bad(format!("The text of caption {id} must have 1 to {MAX_CAPTION} characters."));
            }
            let Some(item) = state.captions.get(*id) else { continue };
            if item.text.chars().count() > MAX_CAPTION {
                return bad(format!("Caption {id} is too long to correct from here: ask the person to."));
            }
            if item.text == text {
                continue;
            }
            fixed += 1;
            first = Some(first.map_or(item.start, |first: f64| first.min(item.start)));
            let timed = !item.words.is_empty();
            state.captions.set_text(*id, text.to_string());
            guessed += usize::from(timed && state.captions.get(*id).is_some_and(|item| item.words.is_empty()));
        }
        let mut edit = Edit::new(state, format!("Corrected {}", counted(fixed, "caption")));
        edit.at = first;
        if guessed > 0 {
            edit.warnings.push(format!(
                "{} now have another number of words, so when each word is marked is a guess.",
                counted(guessed, "caption")
            ));
        }
        Ok(Done::Edit(Box::new(edit)))
    }

    fn add_title(&self, call: &AddTitle) -> Answered<Done> {
        let (text, long) = clean(&call.text, MAX_TITLE);
        let text = text.trim();
        if text.is_empty() || long {
            return bad(format!("`text` must have 1 to {MAX_TITLE} characters."));
        }
        let look = match &call.look {
            Some(look) => choice("look", look, &LookPreset::ALL, LookPreset::label)?,
            None => LookPreset::Clean,
        };
        let position = match &call.position {
            Some(position) => choice("position", position, &CaptionPosition::ALL, CaptionPosition::label)?,
            None => CaptionPosition::Middle,
        };
        let down = match position {
            CaptionPosition::Top => 0.15,
            CaptionPosition::Middle => 0.5,
            CaptionPosition::Bottom => 0.85,
        };
        let left = duration(&self.before) - call.at;
        if left < MIN_ITEM {
            return bad(format!("`at` must be before the end, which is at {}.", seconds(call.at + left)));
        }
        let wanted = call.duration.unwrap_or(3.0);
        let mut state = self.before.clone();
        state.texts.add_text(call.at, wanted.min(left), text.to_string(), look.style(), (0.5, down));
        let shown: String = one_line(text).chars().take(40).collect();
        let mut edit = Edit::new(state, format!("Added the title “{shown}” at {}", spoken(call.at)));
        edit.at = Some(call.at);
        if wanted > left + 1e-6 {
            edit.warnings.push(format!("The video ends before that, so the title stays {}.", spoken(left)));
        }
        Ok(Done::Edit(Box::new(edit)))
    }

    fn set_format(&self, call: &SetFormat) -> Answered<Done> {
        let aspect = choice("format", &call.format, &Aspect::ALL, Aspect::label)?;
        let fit = if call.fill { FitMode::Fill } else { FitMode::Fit };
        let mut state = self.before.clone();
        state.video.set_aspect(aspect);
        let clips: Vec<_> = state.video.placed().map(|placed| (placed.clip.id, placed.clip.fit)).collect();
        if state.video.main_track().locked && clips.iter().any(|(_, now)| *now != fit) {
            let name = clips::track_name(&state.video, TrackId::Main);
            return refuse("locked_track", format!("The track “{name}” is locked. Ask the person to unlock it."));
        }
        for (clip, _) in clips {
            state.video.set_fit(clip, fit);
        }
        let how = if call.fill { "clips fill the frame" } else { "clips show whole" };
        let (width, height) = state.video.output_size();
        let shape = f64::from(width) / f64::from(height.max(1));
        let cropped = state.video.placed().any(|placed| {
            let picture = state.video.asset(placed.clip.media).and_then(|asset| asset.info.video);
            picture.is_some_and(|video| (f64::from(video.width) / f64::from(video.height.max(1)) / shape - 1.0).abs() > 0.01)
        });
        let mut edit = Edit::new(state, format!("Changed the format to {}, {how}", aspect.label()));
        if call.fill && cropped {
            edit.warnings.push("Edges are cropped: ask the person to check that nobody is cut off.".into());
        }
        Ok(Done::Edit(Box::new(edit)))
    }
}

/// Whether what is on from one time to another is in the part asked for.
fn shown(from: Option<f64>, to: Option<f64>) -> impl Fn(f64, f64) -> bool {
    move |start, end| from.is_none_or(|from| end > from) && to.is_none_or(|to| start < to)
}

fn duration(state: &EditState) -> f64 {
    state.video.duration().max(state.captions.duration()).max(state.texts.duration())
}

/// Selects in `to` what is selected in the project, as far as it is still
/// there: an assistant's edit leaves the person's selection alone.
fn keep_selection(project: &Project, to: &mut EditState) {
    to.video.select(None);
    for id in project.video.selection() {
        if to.video.track_of(*id).is_some() {
            to.video.toggle_selected(*id);
        }
    }
    for (now, track) in [(&project.captions, &mut to.captions), (&project.texts, &mut to.texts)] {
        track.clear_selection();
        for item in now.selected_captions() {
            track.select(item.id, SelectMode::Toggle);
        }
    }
}

/// The request whose edits are the latest: the project before them and after.
struct Latest {
    request: String,
    before: EditState,
    after: EditState,
}

/// One assistant's side of the project: what it was last told, and what it
/// did. Whoever listens to it keeps this; without one, nothing is kept.
pub(crate) struct Assistant {
    /// Which project it was last told about, and how it was.
    seen: Option<(u64, EditState)>,
    revision: u64,
    latest: Option<Latest>,
    jobs: Vec<jobs::Job>,
    begun_jobs: u64,
    first_job: u64,
}

impl Assistant {
    pub(crate) fn new() -> Self {
        // Not from 1: a number from before the editor was closed must not
        // fit the project that is open now.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        Self {
            seen: None,
            revision: now,
            latest: None,
            jobs: Vec::new(),
            begun_jobs: 0,
            // Short, as assistants write it again.
            first_job: now % 100_000,
        }
    }

    /// The number of the project as it is: another whenever it changed.
    fn revision(&mut self, project: &Project) -> u64 {
        let same = self.seen.as_ref().is_some_and(|(generation, seen)| {
            *generation == project.generation
                && seen.captions.content_eq(&project.captions)
                && seen.texts.content_eq(&project.texts)
                && seen.video.content_eq(&project.video)
        });
        if !same {
            self.now_is(project.generation, project.snapshot());
        }
        self.revision
    }

    fn now_is(&mut self, generation: u64, state: EditState) {
        self.revision += 1;
        self.seen = Some((generation, state));
    }

    /// Checks a call and copies what it needs. The UI thread's part.
    pub(crate) fn prepare(&mut self, project: &Project, tool: &str, arguments: Value) -> Answered<Errand> {
        let call = Call::read(tool, arguments)?;
        let revision = self.revision(project);
        if call.revision().is_some_and(|read| read != revision) {
            return refuse("project_changed", "The project changed since you read it. Read it again, then use its times.");
        }
        if call.edits() {
            may_edit(project, &call)?;
            if project.duration() <= 0.0 && !matches!(call, Call::UndoRequest(_)) {
                return refuse("needs_person", "The timeline is empty. Ask the person to drag their videos into Gume.");
            }
        }
        Ok(Errand {
            call,
            generation: project.generation,
            revision,
            before: project.snapshot(),
            name: project.name(),
            jobs: self.running(project),
            peaks: project.waveforms.clone(),
            lost: project.missing.clone(),
            unheard: project.unheard.clone(),
        })
    }

    /// Puts what came of a call in the project, unless something else changed
    /// it meanwhile. Gives the answer, and the edit for `Project::restore`.
    fn finish(&mut self, project: &mut Project, outcome: Outcome) -> Answered<(Value, Option<EditState>)> {
        let Outcome { errand: Errand { mut call, generation, before, .. }, done } = outcome;
        let edit = match done? {
            Done::Read(answer) => return Ok((Value::Object(answer), None)),
            Done::Undo => None,
            Done::Edit(edit) => Some(*edit),
        };
        let now = project.snapshot();
        if project.generation != generation || !now.same_content(&before) {
            return refuse("project_changed", "The person changed the project meanwhile. Nothing was done: read it again.");
        }
        may_edit(project, &call)?;
        let request = call.request_mut().map(std::mem::take).unwrap_or_default();
        match edit {
            Some(edit) => self.commit(project, request, now, edit),
            None => {
                let state = self.take_back(project, &request, now)?;
                self.now_is(generation, state.clone());
                Ok((self.answer(format!("Took back “{request}”"), &state, Vec::new()), Some(state)))
            }
        }
    }

    fn answer(&self, changed: String, state: &EditState, warnings: Vec<String>) -> Value {
        let changed = clean(&changed, 500).0;
        json!({
            "changed": changed, "duration": seconds(duration(state)), "revision": self.revision, "warnings": warnings,
        })
    }

    /// Makes an edit of the project as it is `now` part of its history.
    fn commit(
        &mut self,
        project: &mut Project,
        request: String,
        now: EditState,
        mut edit: Edit,
    ) -> Answered<(Value, Option<EditState>)> {
        if edit.state.same_content(&now) {
            // Not a step to undo, and what was undone can still be redone.
            self.revision(project);
            return Ok((self.answer(edit.changed, &now, edit.warnings), None));
        }
        if !project.history.record_group(&request, now.clone()) {
            return refuse(
                "person_undid",
                "What was done under this `request` was taken back, so nothing more is done under it. \
                 Ask the person what they want before going on.",
            );
        }
        keep_selection(project, &mut edit.state);
        if !edit.cuts.is_empty() {
            project.follow_cuts(&edit.cuts);
        }
        // Where the change is, unless they are watching something else.
        if !project.playing && project.recording.is_none() {
            let first = edit.cuts.iter().map(|(from, _)| *from).reduce(f64::min);
            let at = first.map(|from| moved(from, &edit.cuts)).or(edit.at);
            project.playhead = at.unwrap_or(project.playhead);
        }
        let before = match self.latest.take() {
            Some(latest) if latest.request == request && latest.after.same_content(&now) => latest.before,
            _ => now,
        };
        self.latest = Some(Latest { request, before, after: edit.state.clone() });
        self.now_is(project.generation, edit.state.clone());
        Ok((self.answer(edit.changed, &edit.state, edit.warnings), Some(edit.state)))
    }

    /// Undoes a request if it is the latest change, and nothing but it.
    fn take_back(&mut self, project: &mut Project, request: &str, now: EditState) -> Answered<EditState> {
        let latest = self.latest.as_ref().filter(|latest| latest.request == request && latest.after.same_content(&now));
        if let Some(back) = latest.and_then(|_| project.history.undo(now)) {
            if latest.is_some_and(|latest| latest.before.same_content(&back)) {
                self.latest = None;
                return Ok(back);
            }
            // Someone's own step, that came back to the same: theirs to undo.
            let _ = project.history.redo(back);
        }
        refuse(
            "project_changed",
            "That request isn't the latest change: it was taken back already, or something was changed after it. \
             Undoing it here could undo the person's work. They can use Undo in Gume.",
        )
    }

    /// `finish`, and shows it.
    pub(crate) fn settle(
        &mut self,
        project: &mut Project,
        outcome: Outcome,
        cx: &mut Context<Project>,
    ) -> Answered<Value> {
        let (answer, state) = self.finish(project, outcome)?;
        if let Some(state) = state {
            project.restore(state, cx);
        }
        Ok(answer)
    }

    /// Whether `request` is the latest change, and so can be undone.
    pub(crate) fn can_take_back(&self, project: &Project, request: &str) -> bool {
        self.latest.as_ref().is_some_and(|latest| {
            latest.request == request
                && latest.after.captions.content_eq(&project.captions)
                && latest.after.texts.content_eq(&project.texts)
                && latest.after.video.content_eq(&project.video)
        })
    }

    /// The person undoes the assistant's latest request.
    pub(crate) fn undo(&mut self, project: &mut Project, request: &str, cx: &mut Context<Project>) -> Answered<()> {
        let state = self.take_back(project, request, project.snapshot())?;
        project.restore(state, cx);
        Ok(())
    }
}

/// Whether the person is in the middle of something this would spoil.
fn may_edit(project: &Project, call: &Call) -> Answered<()> {
    if project.recording.is_some() {
        return refuse("busy", "The person is recording a voice-over. Try again when they are done.");
    }
    match project.cuts_must_wait().filter(|_| call.takes_time_out()) {
        Some(_) => refuse("busy", "Captions are being made, and a cut now would put them out of place. Wait for them."),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::with_clip;

    /// What an assistant and a person do, one call after another.
    pub(super) struct Bench {
        pub project: Project,
        pub assistant: Assistant,
    }

    impl Bench {
        /// A minute of talk with two pauses, 10 to 12 s and 30 to 33 s.
        pub fn new() -> Self {
            let mut project = with_clip("/home/someone/secret/talk.mp4");
            let quiet = |time: f64| (10.0..12.0).contains(&time) || (30.0..33.0).contains(&time);
            let loud = |n: usize| 0.1 + 0.4 * (n as f32 * 0.7).sin().abs();
            let peaks = (0..3000).map(|n| if quiet(n as f64 / 50.0) { 0.0005 } else { loud(n) }).collect();
            project.waveforms.insert(project.video.media()[0].id, Arc::new(peaks));
            Self { project, assistant: Assistant::new() }
        }

        pub fn captioned() -> Self {
            let mut bench = Self::new();
            for (at, text) in [(1.0, "ola gente"), (5.0, "pao de queijo"), (20.0, "tchau")] {
                bench.project.captions.add_text(at, 2.0, text.into(), Default::default(), (0.5, 0.85));
            }
            bench.project.captions.clear_selection();
            bench
        }

        pub fn call(&mut self, tool: &str, arguments: Value) -> Answered<Value> {
            let outcome = self.assistant.prepare(&self.project, tool, arguments)?.run();
            let (answer, state) = self.assistant.finish(&mut self.project, outcome)?;
            if let Some(state) = state {
                self.put(state);
            }
            Ok(answer)
        }

        fn code(&mut self, tool: &str, arguments: Value) -> &'static str {
            let before = self.project.snapshot();
            let refused = self.call(tool, arguments).expect_err("should be refused");
            assert!(before.same_content(&self.project.snapshot()), "{tool} changed something");
            assert!(!refused.message.is_empty());
            refused.code
        }

        pub fn put(&mut self, state: EditState) {
            EditState { captions: self.project.captions, texts: self.project.texts, video: self.project.video } = state;
        }

        fn revision(&mut self) -> Value {
            self.call("get_project", json!({})).unwrap()["revision"].clone()
        }

        pub fn undo(&mut self) {
            let state = self.project.history.undo(self.project.snapshot()).unwrap();
            self.put(state);
        }

        /// The person trims the end by hand.
        fn persons_edit(&mut self) {
            let before = self.project.snapshot();
            self.project.history.record(before);
            self.project.texts.add_text(2.0, 1.0, "mine".into(), Default::default(), (0.5, 0.5));
        }
    }

    #[test]
    fn a_whole_request_is_done_and_undone_at_once() {
        let mut bench = Bench::captioned();
        let before = bench.project.snapshot();
        let request = "cut the pauses, yellow captions, upright";
        let preview = bench.call("cut_pauses", json!({"request": request, "preview": true})).unwrap();
        assert_eq!(preview["count"], 2, "{preview}");
        assert!(before.same_content(&bench.project.snapshot()));

        let cut = bench.call("cut_pauses", json!({"request": request})).unwrap();
        let shorter = 60.0 - cut["duration"].as_f64().unwrap();
        assert!((4.0..5.0).contains(&shorter), "{cut}");
        assert_eq!(bench.project.captions.captions().len(), 3);
        bench.call("style_captions", json!({"request": request, "color": "#FFD60A"})).unwrap();
        assert!(bench.project.captions.captions().iter().all(|item| item.style.color == 0x00FF_D60A));
        let shape = bench.call("set_format", json!({"request": request, "format": "9:16", "fill": true})).unwrap();
        assert_eq!(shape["warnings"].as_array().unwrap().len(), 1, "{shape}");

        bench.undo();
        assert!(before.same_content(&bench.project.snapshot()), "one step");
        // Undone by the person, it isn't gone on with.
        let more = json!({"request": request, "format": "1:1", "fill": false});
        assert_eq!(bench.code("set_format", more), "person_undid");
        assert!(bench.call("set_format", json!({"request": "square", "format": "1:1", "fill": false})).is_ok());
    }

    #[test]
    fn it_takes_back_only_its_own_latest_change() {
        let mut bench = Bench::captioned();
        let before = bench.project.snapshot();
        let format = json!({"request": "upright", "format": "9:16", "fill": false});
        bench.call("set_format", format.clone()).unwrap();
        assert_eq!(bench.code("undo_request", json!({"request": "another"})), "project_changed");
        bench.call("undo_request", json!({"request": "upright"})).unwrap();
        assert!(before.same_content(&bench.project.snapshot()));

        bench.call("set_format", json!({"request": "again", "format": "9:16", "fill": false})).unwrap();
        bench.persons_edit();
        assert_eq!(bench.code("undo_request", json!({"request": "again"})), "project_changed");
        assert_eq!(bench.project.texts.captions().len(), 1);
    }

    #[test]
    fn times_read_before_a_change_are_refused() {
        let mut bench = Bench::captioned();
        let revision = bench.revision();
        assert_eq!(bench.revision(), revision, "the same while nothing changes");
        let ranges = |revision: &Value| json!({"request": "r", "revision": revision, "ranges": [{"from": 2, "to": 4}]});
        bench.persons_edit();
        assert_eq!(bench.code("remove_ranges", ranges(&revision)), "project_changed");
        let revision = bench.revision();
        let done = bench.call("remove_ranges", ranges(&revision)).unwrap();
        assert_eq!(done["duration"], 58.0);
        // Sent twice, it cuts once.
        assert_eq!(bench.code("remove_ranges", ranges(&revision)), "project_changed");
    }

    #[test]
    fn a_change_by_the_person_meanwhile_wins() {
        let mut bench = Bench::captioned();
        let errand = bench.assistant.prepare(&bench.project, "cut_pauses", json!({"request": "r"})).unwrap();
        bench.persons_edit();
        let kept = bench.project.snapshot();
        let refused = bench.assistant.finish(&mut bench.project, errand.run()).err().unwrap();
        assert_eq!(refused.code, "project_changed");
        assert!(kept.same_content(&bench.project.snapshot()));
    }

    #[test]
    fn wrong_arguments_change_nothing() {
        let mut bench = Bench::captioned();
        let revision = bench.revision();
        let title = |more: Value| {
            let mut all = json!({"request": "r", "revision": revision, "text": "Hi", "at": 1});
            all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            all
        };
        for (tool, arguments) in [
            ("get_project", json!([])),
            ("get_project", json!({"page": 0})),
            ("get_project", json!({"page": 9})),
            ("get_project", json!({"path": "/etc/passwd"})),
            ("cut_pauses", json!({})),
            ("cut_pauses", json!({"request": " \u{200b}\n "})),
            ("cut_pauses", json!({"request": "x".repeat(81)})),
            ("cut_pauses", json!({"request": "r", "shortest": 0.0})),
            ("cut_pauses", json!({"request": "r", "keep": -1})),
            ("cut_pauses", json!({"request": "r", "music_tracks": ["main"]})),
            ("remove_ranges", json!({"request": "r", "revision": revision, "ranges": []})),
            ("remove_ranges", json!({"request": "r", "revision": revision, "ranges": [{"from": 3, "to": 3}]})),
            ("remove_ranges", json!({"request": "r", "revision": revision, "ranges": [{"from": 90, "to": 95}]})),
            ("style_captions", json!({"request": "r"})),
            ("style_captions", json!({"request": "r", "color": "red"})),
            ("style_captions", json!({"request": "r", "bold": true, "ids": []})),
            ("style_captions", json!({"request": "r", "bold": true, "ids": [999_999]})),
            ("fix_captions", json!({"request": "r", "changes": [{"id": 999_999, "text": "x"}]})),
            ("add_title", title(json!({"text": "  "}))),
            ("add_title", title(json!({"at": 75}))),
            ("add_title", title(json!({"look": "Nope"}))),
            ("add_title", title(json!({"file": "/tmp/x"}))),
            ("set_format", json!({"request": "r", "format": "2:1", "fill": true})),
        ] {
            assert_eq!(bench.code(tool, arguments.clone()), "bad_input", "{tool} {arguments}");
        }
        assert_eq!(bench.code("save", json!({"path": "/tmp/x"})), "unknown_tool");
        let mut empty = Bench { project: Project::new(), assistant: Assistant::new() };
        assert_eq!(empty.code("cut_pauses", json!({"request": "r"})), "needs_person");
    }

    #[test]
    fn captions_are_corrected_and_titles_added() {
        let mut bench = Bench::captioned();
        let read = bench.call("get_captions", json!({"to": 4, "words": true})).unwrap();
        let first = &read["captions"][0];
        assert_eq!((read["captions"].as_array().unwrap().len(), first["words"].as_array().unwrap().len()), (1, 2));
        let selected = bench.project.captions.captions()[2].id;
        bench.project.captions.select(selected, SelectMode::Toggle);
        let fix = json!({"request": "fix", "changes": [{"id": first["id"], "text": "Olá, gente!"}]});
        bench.call("fix_captions", fix).unwrap();
        assert_eq!(bench.project.captions.captions()[0].text, "Olá, gente!");
        let still: Vec<_> = bench.project.captions.selected_captions().map(|item| item.id).collect();
        assert_eq!(still, [selected], "the person's selection stays");

        let revision = bench.revision();
        let title = json!({"request": "title", "revision": revision, "text": "Fim", "at": 59, "duration": 5});
        let added = bench.call("add_title", title).unwrap();
        assert_eq!((added["warnings"].as_array().unwrap().len(), &added["duration"]), (1, &json!(60.0)));
        assert_eq!(bench.project.playhead, 59.0);
    }

    #[test]
    fn a_locked_track_or_a_sound_not_read_is_said() {
        let mut bench = Bench::new();
        let media = bench.project.video.media()[0].id;
        let peaks = bench.project.waveforms.remove(&media).unwrap();
        assert_eq!(bench.code("cut_pauses", json!({"request": "r"})), "sound_not_ready");
        bench.project.unheard.insert(media);
        let refused = bench.call("cut_pauses", json!({"request": "r"})).unwrap_err();
        assert!(refused.message.contains("talk.mp4") && refused.message.contains("can't be read"), "{refused:?}");
        bench.project.waveforms.insert(media, peaks);
        bench.project.video.set_locked(TrackId::Main, true);
        assert_eq!(bench.code("cut_pauses", json!({"request": "r"})), "locked_track");
        assert_eq!(bench.code("set_format", json!({"request": "r", "format": "9:16", "fill": true})), "locked_track");
    }

    #[test]
    fn no_folder_or_hidden_mark_goes_out() {
        let mut bench = Bench::captioned();
        bench.project.captions.add_text(40.0, 2.0, "a\u{202e}b\u{7}\u{200b}c".into(), Default::default(), (0.5, 0.5));
        let project = bench.call("get_project", json!({})).unwrap().to_string();
        assert!(project.contains("talk.mp4") && !project.contains("secret") && !project.contains("someone"), "{project}");
        let captions = bench.call("get_captions", json!({"from": 39})).unwrap();
        assert_eq!(captions["captions"][0]["text"], "abc");
    }

    #[test]
    fn long_projects_come_in_pages() {
        let mut bench = Bench::new();
        for n in 0..1000 {
            let at = f64::from(n) * 0.05;
            bench.project.captions.add_text(at, 0.05, format!("caption {n}"), Default::default(), (0.5, 0.8));
        }
        let (mut page, mut seen) = (1, HashSet::new());
        loop {
            let answer = bench.call("get_captions", json!({"words": true, "page": page})).unwrap();
            assert!(answer.to_string().chars().count() < 40_000);
            seen.extend(answer["captions"].as_array().unwrap().iter().map(|item| item["id"].as_u64().unwrap()));
            if answer["pages"] == page {
                break;
            }
            page += 1;
        }
        assert_eq!((seen.len(), page > 1), (1000, true));
    }
}
