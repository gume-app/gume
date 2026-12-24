use super::*;
use editor::text_style::{CaptionTemplate, TextPreset};
use editor::video_track::CaptionSource;

fn fixture(name: &str) -> String {
    format!("{}/../../../crates/media/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// A path nothing else uses, gone afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("android-{}-{name}", std::process::id())))
    }

    fn text(&self) -> String {
        self.0.display().to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Twelve seconds of quiet tone, with a click every half second.
fn sound(name: &str) -> Scratch {
    let file = Scratch::new(name);
    let mut wav = editor::record::WavWriter::create(&file.0, 48_000, 1).unwrap();
    let samples = (0..48_000 * 12).map(|n| {
        let since = (n % 24_000) as f32 / 48_000.0;
        (n as f32 * 0.4).sin() * 0.25 * (-since * 30.0).exp()
    });
    wav.write(&samples.collect::<Vec<_>>()).unwrap();
    wav.finish().unwrap();
    file
}

#[derive(Default)]
struct App(Bridge);

impl App {
    /// With the three-second video on the main track, split at 1 and 2.
    fn with_clips() -> (Self, [u64; 3]) {
        let app = Self::default();
        app.run(json!({"op": "import", "path": fixture("rgb-3s.mp4"), "target": "main"}));
        app.run(json!({"op": "split", "at": 1.0}));
        let state = app.run(json!({"op": "split", "at": 2.0}));
        app.run(json!({"op": "select", "kind": "none"}));
        let ids = [0, 1, 2].map(|index| state["main"][index]["id"].as_u64().unwrap());
        (app, ids)
    }

    fn run(&self, command: Value) -> Value {
        self.0.command(&command.to_string()).unwrap_or_else(|problem| panic!("{command}: {problem:?}"))
    }

    fn fails(&self, command: Value) -> &'static str {
        let before = self.edit();
        let code = self.0.command(&command.to_string()).expect_err(&command.to_string()).code;
        assert_eq!(self.edit(), before, "{command} failed but changed something");
        code
    }

    fn state(&self) -> Value {
        self.run(json!({"op": "state"}))
    }

    /// The state without what changes from one answer to the next.
    fn edit(&self) -> Value {
        let mut state = self.state();
        state["revision"] = Value::Null;
        state
    }

    /// Runs an edit, checks that it is a single undo step, and gives the
    /// state after it.
    fn step(&self, command: Value) -> Value {
        let content = |state: &Value| {
            ["main", "lanes", "captions", "texts", "media", "main_track", "aspect", "master_volume"]
                .map(|part| unselected(&state[part]))
        };
        let before = self.state();
        let after = self.run(command.clone());
        assert_ne!(content(&before), content(&after), "{command} changed nothing");
        let undone = self.run(json!({"op": "undo"}));
        assert_eq!(content(&undone), content(&before), "{command} doesn't undo");
        let redone = self.run(json!({"op": "redo"}));
        assert_eq!(content(&redone), content(&after), "{command} doesn't redo");
        redone
    }

    /// Asks for the jobs until none runs.
    fn wait(&self) -> Vec<Value> {
        let mut notes = Vec::new();
        for _ in 0..3000 {
            let jobs = self.run(json!({"op": "jobs"}));
            notes.extend(jobs["notes"].as_array().unwrap().iter().cloned());
            if jobs["busy"] == false {
                return notes;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the jobs never end");
    }
}

fn unselected(part: &Value) -> Value {
    let mut part = part.clone();
    for item in part.as_array_mut().into_iter().flatten() {
        if let Some(item) = item.as_object_mut() {
            item.remove("selected");
        }
    }
    part
}

fn close(value: &Value, wanted: f64) -> bool {
    (value.as_f64().unwrap() - wanted).abs() < 0.05
}

fn count(value: &Value) -> usize {
    value.as_array().unwrap().len()
}

#[test]
fn commands_edit_and_report_the_timeline() {
    let app = App::default();
    let state = app.run(json!({"op": "import", "path": fixture("rgb-3s.mp4"), "target": "main"}));
    assert_eq!(count(&state["main"]), 1);
    assert!(close(&state["duration"], 3.0));
    let state = app.run(json!({"op": "split", "at": 1.0}));
    let second = state["main"][1]["id"].as_u64().unwrap();
    let state = app.step(json!({"op": "speed", "id": second, "value": 2.0}));
    assert!(close(&state["duration"], 2.0));
    app.run(json!({"op": "add_caption", "at": 0.0, "text": "Olá"}));
    app.run(json!({"op": "aspect", "value": "9:16"}));
    let state = app.run(json!({"op": "undo"}));
    assert_eq!(state["aspect"], "Original");
    assert_eq!(state["captions"][0]["text"], "Olá");

    let (w, h, pixels) = app.0.render_frame(0.5, 320, 320, false);
    assert_eq!((w, h), (160, 90));
    // RGBA: the red second.
    assert!(pixels[0] > 150 && pixels[2] < 80, "{:?}", &pixels[..4]);
    // The end shows the last picture, not black.
    let (.., pixels) = app.0.render_frame(state["duration"].as_f64().unwrap(), 320, 320, false);
    assert!(pixels[2] > 150, "{:?}", &pixels[..4]);

    let mut audio = editor::mixer::TrackAudio::new(app.0.audio_plan(0.0), 48_000);
    assert!(!audio.next_chunk().unwrap_or_default().is_empty());
}

#[test]
fn mistakes_are_told_and_change_nothing() {
    let (app, [first, ..]) = App::with_clips();
    let gone = 999;
    for (command, code) in [
        (json!({"op": "nope"}), "bad_command"),
        (json!({}), "bad_command"),
        (json!({"op": "speed", "id": gone, "value": 2.0}), "no_clip"),
        (json!({"op": "speed", "id": first}), "bad_command"),
        (json!({"op": "speed", "id": "x", "value": 2.0}), "bad_command"),
        (json!({"op": "speed", "id": first, "value": 1e300}), "bad_command"),
        (json!({"op": "set_look", "id": first, "look": {"zom": 2.0}}), "bad_command"),
        (json!({"op": "set_look", "id": first, "look": {"zoom": "big"}}), "bad_command"),
        (json!({"op": "set_look", "id": first, "look": {"filter": {"kind": "Nope"}}}), "bad_command"),
        (json!({"op": "set_effects", "id": first, "effects": [{"kind": "Blur"}]}), "bad_command"),
        (json!({"op": "select", "kind": "text", "id": 5}), "no_item"),
        (json!({"op": "set_text", "kind": "caption", "id": 5, "text": ""}), "no_item"),
        (json!({"op": "set_style", "style": {"bold": true}}), "no_item"),
        (json!({"op": "set_track", "track": gone, "muted": true}), "no_track"),
        (json!({"op": "set_track", "track": 0, "muted": true, "duck": true}), "wrong_track"),
        (json!({"op": "add_media", "media": gone}), "no_media"),
        (json!({"op": "paste", "at": 0}), "nothing_copied"),
        (json!({"op": "split", "at": 50}), "nothing_to_split"),
        (json!({"op": "trim_to", "edge": "end", "at": 50}), "nothing_to_trim"),
        (json!({"op": "freeze", "at": 50}), "nothing_to_freeze"),
        (json!({"op": "merge_selected"}), "nothing_to_join"),
        (json!({"op": "apply_template", "template": "Karaoke"}), "no_captions"),
        (json!({"op": "import", "path": "/nowhere.mp4"}), "cannot_read"),
        (json!({"op": "open", "path": "/nowhere.opencut"}), "cannot_open"),
        (json!({"op": "save", "path": "/proc/nowhere/a.opencut"}), "cannot_save"),
        (json!({"op": "captions", "source": "777"}), "no_clip"),
        (json!({"op": "export", "path": fixture("rgb-3s.mp4")}), "cannot_save"),
        (json!({"op": "cancel", "job": "nope"}), "bad_command"),
    ] {
        assert_eq!(app.fails(command.clone()), code, "{command}");
    }
    for json in ["", "nope", "[]", "3", "{\"op\":", "null", "{\"op\": 3}"] {
        assert_eq!(app.0.command(json).unwrap_err().code, "bad_command", "{json}");
    }
    // A failure doesn't cost the redo.
    app.run(json!({"op": "aspect", "value": "1:1"}));
    app.run(json!({"op": "undo"}));
    app.fails(json!({"op": "nope"}));
    assert_eq!(app.state()["can_redo"], true);
}

#[test]
fn a_drag_is_one_undo_step() {
    let (app, [first, ..]) = App::with_clips();
    let zoom = |app: &App| app.state()["main"][0]["look"]["zoom"].as_f64().unwrap_or(1.0);
    for step in 1..=20 {
        let zoom = 1.0 + f64::from(step) * 0.1;
        app.run(json!({"op": "set_look", "id": first, "look": {"zoom": zoom}, "at": 0.5, "coalesce": "drag 1"}));
        // Looking at things meanwhile doesn't end it.
        app.run(json!({"op": "jobs"}));
        app.state();
    }
    assert!((zoom(&app) - 3.0).abs() < 1e-6);
    app.run(json!({"op": "set_look", "id": first, "look": {"zoom": 1.5}, "at": 0.5, "coalesce": "drag 2"}));
    app.run(json!({"op": "undo"}));
    assert!((zoom(&app) - 3.0).abs() < 1e-6);
    app.run(json!({"op": "undo"}));
    assert_eq!(zoom(&app), 1.0);
    app.run(json!({"op": "redo"}));
    assert!((zoom(&app) - 3.0).abs() < 1e-6);
    // The same key after an undo is a new drag.
    app.run(json!({"op": "set_look", "id": first, "look": {"zoom": 4.0}, "coalesce": "drag 1"}));
    app.run(json!({"op": "undo"}));
    assert!((zoom(&app) - 3.0).abs() < 1e-6);
}

#[test]
fn a_drag_over_several_clips_is_one_undo_step() {
    let (app, clips) = App::with_clips();
    let before = app.state()["main"].clone();
    for step in 1..=3 {
        for (index, id) in clips.iter().enumerate() {
            let effects = json!([{"kind": "Blur", "intensity": 0.1 * f64::from(step) + 0.1 * index as f64}]);
            app.run(json!({"op": "set_effects", "id": id, "effects": effects, "coalesce": "drag 1"}));
            let enter = json!({"enter": {"duration": 0.2 * f64::from(step)}});
            app.run(json!({"op": "set_animations", "id": id, "animations": enter, "coalesce": "drag 1"}));
        }
    }
    let state = app.state();
    assert!(close(&state["main"][2]["effects"][0]["intensity"], 0.5));
    assert!(close(&state["main"][2]["animations"]["enter"]["duration"], 0.6));
    app.run(json!({"op": "undo"}));
    assert_eq!(app.state()["main"], before);
}

#[test]
fn a_drag_with_totals_starts_over_each_time() {
    let (app, [_, second, _]) = App::with_clips();
    let trim = |delta: f64| {
        app.run(json!({
            "op": "trim", "id": second, "edge": "end", "delta": delta, "coalesce": "drag 1", "rebase": true,
        }))
    };
    for step in 1..=5 {
        trim(-0.1 * f64::from(step));
    }
    assert!(close(&trim(-0.3)["main"][1]["duration"], 0.7));
    // A mistake in the middle leaves the drag as it was.
    app.fails(json!({"op": "trim", "id": second, "edge": "up", "delta": 1, "coalesce": "drag 1", "rebase": true}));
    assert!(close(&trim(-0.2)["main"][1]["duration"], 0.8));
    let state = app.run(json!({"op": "undo"}));
    assert!(close(&state["main"][1]["duration"], 1.0));
}

/// One command of a trim under the finger: the total since it began.
fn trim_live(app: &App, clip: u64, delta: f64) -> Value {
    app.run(json!({
        "op": "trim", "id": clip, "edge": "end", "delta": delta, "coalesce": "drag 1", "rebase": true,
    }))
}

#[test]
fn what_arrives_in_the_middle_of_a_drag_goes_in_before_it() {
    let (app, [_, second, _]) = App::with_clips();
    app.run(json!({"op": "select", "kind": "clip", "id": second}));
    trim_live(&app, second, -0.2);
    let cues = vec![(0.0, 1.0, "One".to_string().into())];
    lock(&app.0.session).bring_captions(cues, (0.0, 3.0), CaptionSource::All);
    let state = app.state();
    assert!(close(&state["main"][1]["duration"], 0.8) && count(&state["captions"]) == 1);
    // A file whose reading took until now.
    app.run(json!({"op": "import", "path": fixture("rgb-3s.mp4"), "target": "overlay", "at": 0}));
    let state = trim_live(&app, second, -0.3);
    assert!(close(&state["main"][1]["duration"], 0.7), "{}", state["main"][1]["duration"]);
    assert_eq!((count(&state["captions"]), count(&state["lanes"]), &state["selected"]), (1, 1, &json!(second)));

    // Undone the other way around: the drag, the import, the captions.
    let state = app.run(json!({"op": "undo"}));
    assert!(close(&state["main"][1]["duration"], 1.0));
    assert_eq!((count(&state["captions"]), count(&state["lanes"])), (1, 1));
    let state = app.run(json!({"op": "undo"}));
    assert_eq!((count(&state["captions"]), count(&state["lanes"])), (1, 0));
    let state = app.run(json!({"op": "undo"}));
    assert_eq!((count(&state["captions"]), count(&state["main"])), (0, 3));
}

#[test]
fn what_arrives_after_a_drag_is_undone_first() {
    let (app, [_, second, _]) = App::with_clips();
    trim_live(&app, second, -0.2);
    app.run(json!({"op": "end_drag"}));
    lock(&app.0.session).bring_captions(vec![(0.0, 1.0, "One".to_string().into())], (0.0, 3.0), CaptionSource::All);
    let state = app.run(json!({"op": "undo"}));
    assert_eq!(count(&state["captions"]), 0);
    assert!(close(&state["main"][1]["duration"], 0.8));
}

#[test]
fn a_drag_that_was_ended_never_adds_its_total_again() {
    let (app, [first, second, _]) = App::with_clips();
    trim_live(&app, second, -0.2);
    app.run(json!({"op": "speed", "id": first, "value": 2.0}));
    assert!(close(&trim_live(&app, second, -0.3)["main"][1]["duration"], 0.8));
    // However long the finger rests.
    let trim = |delta: f64| {
        app.run(json!({"op": "trim", "id": second, "edge": "end", "delta": delta, "coalesce": "drag 2", "rebase": true}))
    };
    trim(-0.1);
    lock(&app.0.session).drag.as_mut().unwrap().last -= 2 * DRAG_REST;
    assert!(close(&trim(-0.2)["main"][1]["duration"], 0.6));
}

#[test]
fn every_transition_goes_on_a_cut() {
    let (app, [first, second, last]) = App::with_clips();
    for kind in catalog::catalog()["transitions"].as_array().unwrap() {
        let kind = &kind["value"];
        let state = app.step(json!({"op": "transition", "id": first, "kind": kind, "duration": 0.4}));
        assert_eq!(state["main"][0]["transition"], json!({"kind": kind, "duration": 0.4}));
        app.0.render_frame(1.0, 160, 160, false);
    }
    // Its length stays when only the kind changes, and the old names work.
    let state = app.run(json!({"op": "transition", "id": first, "kind": "fade"}));
    assert_eq!(state["main"][0]["transition"], json!({"kind": "FadeBlack", "duration": 0.4}));
    let state = app.step(json!({"op": "transition_to_all", "kind": "Zoom", "duration": 0.3}));
    assert_eq!(state["main"][1]["transition"]["kind"], "Zoom");
    let state = app.step(json!({"op": "transition", "id": second, "kind": "none"}));
    assert!(state["main"][1]["transition"].is_null());
    assert_eq!(app.fails(json!({"op": "transition", "id": last, "kind": "Zoom"})), "no_cut");
}

#[test]
fn looks_change_field_by_field() {
    let (app, [first, second, _]) = App::with_clips();
    assert_eq!(app.state()["main"][0]["look"], json!({}));
    let look = json!({
        "zoom": 1.5, "offset": [0.25, 0.0], "rotation": 45, "flip_h": true, "opacity": 0.5,
        "color": {"brightness": 0.25}, "crop": {"left": 0.125}, "mask": {"shape": "Star"},
        "key": {"color": "Blue"}, "filter": {"kind": "Neon"}, "blend": "Screen",
    });
    app.step(json!({"op": "set_look", "id": first, "look": look}));
    let state = app.step(json!({"op": "set_look", "id": first, "look": {"color": {"tint": 0.5}, "mask": null}}));
    let look = &state["main"][0]["look"];
    assert_eq!(look["color"], json!({"brightness": 0.25, "tint": 0.5}));
    assert_eq!(look["crop"], json!({"left": 0.125}));
    assert_eq!(look["key"], json!({"color": "Blue", "strength": 0.5}));
    assert_eq!(look["filter"], json!({"kind": "Neon", "strength": 1.0}));
    assert!(look.get("mask").is_none());
    let state = app.step(json!({"op": "colors_to_all", "id": first}));
    assert_eq!(state["main"][1]["look"]["filter"]["kind"], "Neon");
    // Selected clips together, or only this one.
    app.run(json!({"op": "select", "kind": "clip", "id": first}));
    app.run(json!({"op": "select", "kind": "clip", "id": second, "mode": "toggle"}));
    let state = app.step(json!({"op": "set_look", "id": first, "look": {"zoom": 2}, "together": true}));
    assert_eq!((&state["main"][0]["look"]["zoom"], &state["main"][1]["look"]["zoom"]), (&json!(2.0), &json!(2.0)));
    let state = app.step(json!({"op": "set_look", "id": first, "look": {"zoom": 3}}));
    assert_eq!(state["main"][1]["look"]["zoom"], 2.0);
}

#[test]
fn the_background_is_removed_field_by_field() {
    let (app, [first, second, _]) = App::with_clips();
    let cutout = |state: &Value, clip: usize| state["main"][clip]["look"]["cutout"].clone();
    let state = app.step(json!({"op": "set_look", "id": first, "look": {"cutout": {}}}));
    let on = cutout(&state, 0);
    assert_eq!((&on["quality"], &on["edge"]), (&json!("Fast"), &json!(0.0)));
    assert!((on["softness"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    // Also at a moment, past the limits, and among keyframes.
    app.run(json!({"op": "add_keyframe", "id": first, "property": "Zoom", "at": 0.5}));
    let change = json!({"cutout": {"quality": "Fine", "edge": -3, "softness": 0.5}});
    let state = app.step(json!({"op": "set_look", "id": first, "look": change, "at": 0.25}));
    assert_eq!(cutout(&state, 0), json!({"quality": "Fine", "edge": -1.0, "softness": 0.5}));
    assert_eq!(count(&state["main"][0]["keyframe_times"]), 1);
    let state = app.step(json!({"op": "set_look", "id": first, "look": {"cutout": {"edge": 0.5}}}));
    assert_eq!(cutout(&state, 0), json!({"quality": "Fine", "edge": 0.5, "softness": 0.5}));
    // Other changes leave it alone, and it goes to the selected ones together.
    app.run(json!({"op": "select", "kind": "clip", "id": first}));
    app.run(json!({"op": "select", "kind": "clip", "id": second, "mode": "toggle"}));
    let state = app.step(json!({"op": "set_look", "id": first, "look": {"zoom": 2}, "together": true}));
    assert_eq!((&cutout(&state, 0)["edge"], cutout(&state, 1)), (&json!(0.5), Value::Null));
    let state = app.step(json!({"op": "set_look", "id": first, "look": {"cutout": {"softness": 0}}, "together": true}));
    assert_eq!(cutout(&state, 0), json!({"quality": "Fine", "edge": 0.5, "softness": 0.0}));
    assert_eq!(cutout(&state, 1), json!({"quality": "Fast", "edge": 0.0, "softness": 0.0}));
    let state = app.step(json!({"op": "set_look", "id": first, "look": {"cutout": null}, "together": true}));
    assert_eq!((cutout(&state, 0), cutout(&state, 1)), (Value::Null, Value::Null));
    for wrong in [json!({"quality": "Best"}), json!({"edges": 1}), json!(true)] {
        assert_eq!(app.fails(json!({"op": "set_look", "id": first, "look": {"cutout": wrong}})), "bad_command");
    }
}

#[test]
fn playing_shows_edits_at_once_where_a_background_goes() {
    let (app, [first, ..]) = App::with_clips();
    // Nobody is in it: only what is put behind is left.
    app.run(json!({"op": "set_look", "id": first, "look": {"cutout": {}}}));
    let behind = |color: u32| app.run(json!({"op": "set_background", "id": first, "background": {"Color": color}}));
    let middle = |time: f64, side: u32, playing: bool| {
        let (width, height, pixels) = app.0.render_frame(time, side, side, playing);
        assert_eq!(width, side);
        let at = ((height / 2 * width + width / 2) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    };
    behind(0x00C850);
    // As a screen asks: twice for each picture of the video.
    for tick in 0..20 {
        assert_eq!(middle(tick as f64 / 60.0, 80, true), [0, 0xC8, 0x50], "tick {tick}");
    }
    behind(0xF00010);
    for tick in 20..30 {
        assert_eq!(middle(tick as f64 / 60.0, 80, true), [0xF0, 0, 0x10], "tick {tick}");
    }
    assert_eq!(middle(0.5, 160, false), [0xF0, 0, 0x10], "stopped");
    // On into the next clip, which keeps its background: all of it green.
    for tick in 55..70 {
        let [r, g, b] = middle(tick as f64 / 60.0, 80, true);
        if tick < 59 {
            assert_eq!([r, g, b], [0xF0, 0, 0x10], "tick {tick}");
        } else if tick > 61 {
            assert!(g > 100 && r < 80 && b < 80, "tick {tick}: {r} {g} {b}");
        }
    }
}

#[test]
fn what_is_behind_a_person_shows_in_the_preview() {
    let person = format!("{}/../../../crates/editor/tests/fixtures/person.jpg", env!("CARGO_MANIFEST_DIR"));
    let pixel = |app: &App, x: f64, y: f64| {
        let (width, height, pixels) = app.0.render_frame(0.5, 640, 360, false);
        let at = ((y * height as f64) as usize * width as usize + (x * width as f64) as usize) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    };
    let app = App::default();
    let state = app.run(json!({"op": "import", "path": person, "target": "main"}));
    let id = state["main"][0]["id"].clone();
    app.run(json!({"op": "set_background", "id": id, "background": {"Color": 0x00C850}}));
    let (corner, face) = (pixel(&app, 0.05, 0.05), pixel(&app, 0.48, 0.3));
    app.run(json!({"op": "set_look", "id": id, "look": {"cutout": {"quality": "Fine"}}}));
    assert_ne!(corner, [0, 0xC8, 0x50]);
    // Fine too: the preview is always the fast one.
    assert_eq!(pixel(&app, 0.05, 0.05), [0, 0xC8, 0x50]);
    let near = pixel(&app, 0.48, 0.3).iter().zip(face).all(|(now, before)| now.abs_diff(before) < 8);
    assert!(near, "the person stays");

    // Over another clip, that one shows.
    let (app, _) = App::with_clips();
    let below = pixel(&app, 0.05, 0.05);
    let state = app.run(json!({"op": "import", "path": person, "target": "overlay", "at": 0}));
    let id = state["lanes"][0]["clips"][0]["id"].clone();
    app.run(json!({"op": "set_overlay", "id": id, "scale": 1}));
    assert_ne!(pixel(&app, 0.05, 0.05), below);
    app.run(json!({"op": "set_look", "id": id, "look": {"cutout": {}}}));
    assert_eq!(pixel(&app, 0.05, 0.05), below);
    assert_ne!(pixel(&app, 0.48, 0.3), below);
}

#[test]
fn effects_animations_and_backgrounds() {
    let (app, [first, second, _]) = App::with_clips();
    let effects = json!([{"kind": "Blur", "intensity": 0.5}, {"kind": "Grain", "intensity": 0.25}]);
    let state = app.step(json!({"op": "set_effects", "id": first, "effects": effects}));
    assert_eq!(state["main"][0]["effects"], effects);
    let state = app.step(json!({"op": "set_effects", "id": first, "effects": []}));
    assert_eq!(state["main"][0]["effects"], json!([]));

    app.step(json!({"op": "set_animations", "id": first, "animations": {"enter": {"kind": "Spin"}}}));
    let more = json!({"enter": {"duration": 0.25}, "repeat": {"kind": "Swing", "duration": 1.0}});
    let state = app.step(json!({"op": "set_animations", "id": first, "animations": more}));
    let wanted = json!({"enter": {"kind": "Spin", "duration": 0.25}, "repeat": {"kind": "Swing", "duration": 1.0}});
    assert_eq!(state["main"][0]["animations"], wanted);
    let state = app.step(json!({"op": "set_animations", "id": first, "animations": {"enter": null}}));
    assert!(state["main"][0]["animations"].get("enter").is_none());

    for background in [json!({"Color": 0x336699}), json!({"Blur": 0.5}), json!("Black")] {
        let state = app.step(json!({"op": "set_background", "id": first, "background": background}));
        assert_eq!(state["main"][0]["background"], background);
    }
    app.run(json!({"op": "set_background", "id": second, "background": {"Blur": 0.25}}));
    let state = app.step(json!({"op": "background_to_all", "id": second}));
    assert_eq!(state["main"][0]["background"], json!({"Blur": 0.25}));
}

#[test]
fn keyframes_follow_the_playhead() {
    let (app, [_, second, _]) = App::with_clips();
    // The second clip starts at 1.
    let state = app.step(json!({"op": "add_keyframe", "id": second, "at": 1.25}));
    let clip = &state["main"][1];
    assert_eq!(count(&clip["keyframe_times"]), 1);
    assert_eq!(clip["keyframes"].as_object().unwrap().len(), 4);
    app.step(json!({"op": "clear_keyframes", "id": second, "at": 1.25}));

    app.step(json!({"op": "add_keyframe", "id": second, "property": "Zoom", "at": 1.25}));
    // A change elsewhere makes another; the rest stays the clip's own.
    let look = json!({"zoom": 2.0, "rotation": 10.0});
    let state = app.step(json!({"op": "set_look", "id": second, "look": look, "at": 1.75}));
    let clip = &state["main"][1];
    assert_eq!(count(&clip["keyframes"]["zoom"]), 2);
    assert_eq!((&clip["keyframes"]["zoom"][1]["value"], &clip["look"]["rotation"]), (&json!(2.0), &json!(10.0)));

    let state = app.step(json!({"op": "set_easing", "id": second, "property": "Zoom", "at": 1.25, "easing": "EaseIn"}));
    assert_eq!(state["main"][1]["keyframes"]["zoom"][0]["easing"], "EaseIn");
    let state = app.step(json!({"op": "move_keyframe", "id": second, "from": 1.75, "to": 1.5}));
    assert!(close(&state["main"][1]["keyframe_times"][1], 0.5));
    let state = app.step(json!({"op": "remove_keyframe", "id": second, "at": 1.5}));
    assert_eq!(count(&state["main"][1]["keyframe_times"]), 1);

    app.step(json!({"op": "add_keyframe", "id": second, "property": "Volume", "at": 1.0}));
    let state = app.step(json!({"op": "set_volume_at", "id": second, "volume": 0.5, "at": 1.5}));
    assert_eq!(state["main"][1]["keyframes"]["volume"][1]["value"], 0.5);
    let state = app.step(json!({"op": "volume", "id": second, "value": 0.25}));
    assert_eq!(state["main"][1]["volume"], 0.25);
    assert!(state["main"][1]["keyframes"].get("volume").is_none());
}

#[test]
fn clips_are_cut_turned_and_replaced() {
    let (app, [first, second, third]) = App::with_clips();
    let state = app.step(json!({"op": "reverse", "id": first, "on": true}));
    assert_eq!(state["main"][0]["reversed"], true);
    app.step(json!({"op": "fades", "id": first, "in": 0.25, "out": 0.25}));
    app.step(json!({"op": "fit", "id": first, "fill": true}));
    let state = app.step(json!({"op": "move_clip", "id": third, "start": 0.0}));
    assert_eq!(state["main"][0]["id"], third);
    app.run(json!({"op": "undo"}));

    let state = app.step(json!({"op": "freeze", "at": 1.5, "duration": 1.0}));
    assert!(close(&state["duration"], 4.0));
    let frozen = state["main"].as_array().unwrap().iter().find(|clip| clip["frozen"] == true).unwrap();
    // Its file has sound, it doesn't.
    assert_eq!([&frozen["has_audio"], &state["main"][0]["has_audio"]], [false, true]);
    assert_eq!(app.fails(json!({"op": "reverse", "id": frozen["id"], "on": true})), "held");
    app.run(json!({"op": "undo"}));

    let state = app.step(json!({"op": "trim_to", "edge": "start", "at": 1.5}));
    assert!(close(&state["duration"], 2.5));
    app.run(json!({"op": "undo"}));
    let state = app.run(json!({"op": "trim_to", "edge": "start", "at": 1.5}));
    assert!(close(&state["result"]["playhead"], 1.0));
    app.run(json!({"op": "undo"}));

    let state = app.step(json!({"op": "detach_audio", "id": second}));
    assert_eq!(state["lanes"][0]["kind"], "audio");
    let sound = state["lanes"][0]["clips"][0]["id"].clone();
    assert_eq!(app.fails(json!({"op": "detach_audio", "id": sound})), "no_sound");
    assert_eq!(app.fails(json!({"op": "set_overlay", "id": sound, "scale": 0.5})), "wrong_track");

    let state = app.step(json!({"op": "replace_media", "id": first, "path": fixture("portrait.mp4")}));
    assert_eq!(state["main"][0]["name"], "portrait.mp4");
    let state = app.step(json!({"op": "split_all", "at": 1.5}));
    assert_eq!((count(&state["main"]), count(&state["lanes"][0]["clips"])), (4, 2));
}

#[test]
fn the_selection_moves_and_multiplies() {
    let (app, [first, second, _]) = App::with_clips();
    let selection = |state: &Value| state["selection"].as_array().unwrap().len();
    let state = app.run(json!({"op": "select", "kind": "clip", "id": first}));
    assert_eq!(state["selected"], first);
    let state = app.run(json!({"op": "select", "kind": "clip", "id": second, "mode": "toggle"}));
    assert_eq!((selection(&state), state["can_undo"].clone()), (2, json!(true)));
    app.run(json!({"op": "copy"}));
    let state = app.step(json!({"op": "paste", "at": 3.0}));
    assert_eq!(count(&state["main"]), 5);
    let state = app.step(json!({"op": "delete"}));
    assert_eq!(count(&state["main"]), 3);
    app.run(json!({"op": "select_all"}));
    let state = app.step(json!({"op": "duplicate"}));
    assert_eq!(count(&state["main"]), 6);
    app.run(json!({"op": "undo"}));
    app.run(json!({"op": "select", "kind": "clip", "id": first}));
    let state = app.step(json!({"op": "cut"}));
    assert_eq!((count(&state["main"]), state["can_paste"].clone()), (2, json!(true)));

    // Only captions first, then everything.
    let app = App::with_clips().0;
    for at in [0.0, 2.0] {
        app.run(json!({"op": "add_caption", "at": at, "text": "Hi"}));
    }
    let state = app.run(json!({"op": "select_all"}));
    assert_eq!((selection(&state), &state["captions"][0]["selected"]), (0, &json!(true)));
    assert_eq!(selection(&app.run(json!({"op": "select_all"}))), 3);
    let state = app.run(json!({"op": "select", "kind": "none"}));
    assert_eq!((selection(&state), &state["captions"][0]["selected"]), (0, &json!(false)));
    let id = state["captions"][1]["id"].clone();
    app.run(json!({"op": "select", "kind": "caption", "id": id}));
    let state = app.step(json!({"op": "move_selection", "delta": 1.5}));
    assert!(close(&state["captions"][1]["start"], 3.5));
    let state = app.run(json!({"op": "move_selection", "delta": -100}));
    assert!(close(&state["result"]["moved"], -3.5));
}

#[test]
fn clips_move_between_tracks() {
    let (app, [first, second, third]) = App::with_clips();
    let state = app.step(json!({"op": "move_to", "id": second, "place": {"new_lane": 0}, "start": 0.5}));
    let lane = state["lanes"][0]["id"].clone();
    assert_eq!((count(&state["main"]), &state["lanes"][0]["kind"]), (2, &json!("overlay")));
    let state = app.step(json!({"op": "set_overlay", "id": second, "scale": 0.5, "position": [0.75, 0.25]}));
    assert_eq!(state["lanes"][0]["clips"][0]["position"], json!([0.75, 0.25]));
    let state = app.step(json!({"op": "set_overlay", "id": second, "scale": 0.25}));
    assert_eq!(state["lanes"][0]["clips"][0]["position"], json!([0.75, 0.25]));
    let boxes = app.run(json!({"op": "boxes", "at": 0.75}));
    assert_eq!(count(&boxes["clips"]), 2);
    assert!(close(&boxes["clips"][1]["x"], 0.75) && close(&boxes["clips"][1]["width"], 0.25));

    app.step(json!({"op": "move_lane_clip", "id": second, "start": 1.0}));
    let state = app.step(json!({"op": "move_to", "id": third, "place": {"lane": lane}, "start": 3.0}));
    assert_eq!(count(&state["lanes"][0]["clips"]), 2);
    let state = app.step(json!({"op": "close_gaps", "track": lane}));
    assert!(close(&state["lanes"][0]["clips"][1]["start"], 2.0));
    app.run(json!({"op": "select", "kind": "clip", "id": second}));
    app.run(json!({"op": "select", "kind": "clip", "id": third, "mode": "toggle"}));
    let state = app.step(json!({"op": "drop_selection", "id": second, "start": 2.0}));
    assert!(close(&state["lanes"][0]["clips"][1]["start"], 3.0));
    let state = app.step(json!({"op": "move_to", "id": second, "place": "end", "start": 0}));
    assert_eq!(state["main"][1]["id"], second);
    let state = app.step(json!({"op": "move_to", "id": first, "place": "end", "start": 0}));
    assert_eq!(state["main"][1]["id"], first);
}

#[test]
fn a_long_clip_goes_before_a_short_one() {
    let (app, [first, second, third]) = App::with_clips();
    let order = |state: &Value| [0, 1, 2].map(|index| state["main"][index]["id"].as_u64().unwrap());
    app.run(json!({"op": "trim", "id": first, "edge": "end", "delta": -0.75}));
    let state = app.step(json!({"op": "move_to", "id": third, "place": {"at": 0}, "start": 0}));
    assert_eq!(order(&state), [third, first, second]);
    let state = app.step(json!({"op": "move_to", "id": third, "place": {"at": 1}, "start": 0}));
    assert_eq!(order(&state), [first, third, second]);
    let state = app.step(json!({"op": "move_to", "id": second, "place": {"new_lane": 0}, "start": 5}));
    assert_eq!(count(&state["main"]), 2);
    let state = app.step(json!({"op": "move_to", "id": second, "place": {"at": 0}, "start": 0}));
    assert_eq!(order(&state), [second, first, third]);
    app.run(json!({"op": "select", "kind": "clip", "id": first}));
    app.run(json!({"op": "select", "kind": "clip", "id": third, "mode": "toggle"}));
    let state = app.step(json!({"op": "drop_selection", "id": third, "index": 0}));
    assert_eq!(order(&state), [first, third, second]);
}

#[test]
fn the_preview_changes_size_and_back() {
    let (app, _) = App::with_clips();
    let red = |(w, h, pixels): (u32, u32, Vec<u8>)| {
        let middle = ((h / 2 * w + w / 2) * 4) as usize;
        (w, pixels[middle] > 150 && pixels[middle + 2] < 80)
    };
    assert_eq!(red(app.0.render_frame(0.5, 160, 160, false)), (160, true));
    assert_eq!(red(app.0.render_frame(0.5, 80, 80, false)), (80, true));
    assert_eq!(red(app.0.render_frame(0.6, 160, 160, false)), (160, true));
    assert_eq!(red(app.0.render_frame(0.1, 80, 80, false)), (80, true));
}

#[test]
fn tracks_have_settings() {
    let (app, [first, ..]) = App::with_clips();
    let media = app.state()["media"][0]["id"].clone();
    app.step(json!({"op": "add_media", "media": media, "target": "overlay", "at": 0}));
    let state = app.step(json!({"op": "add_media", "media": media, "target": "overlay", "at": 1}));
    assert_eq!(count(&state["lanes"]), 2);
    let (low, high) = (state["lanes"][0]["id"].clone(), state["lanes"][1]["id"].clone());
    let state = app.step(json!({"op": "move_track", "track": low, "index": 1}));
    assert_eq!(state["lanes"][0]["id"], high);
    for (field, value) in [
        ("hidden", json!(true)),
        ("muted", json!(true)),
        ("name", json!("Top")),
        ("volume", json!(0.5)),
        ("duck", json!(true)),
    ] {
        let state = app.step(json!({"op": "set_track", "track": low, field: value}));
        assert_eq!(state["lanes"][1][field], value);
    }
    let state = app.step(json!({"op": "set_track", "track": 0, "name": "Film", "volume": 0.5, "locked": true}));
    assert_eq!((&state["main_track"]["name"], &state["main_track"]["volume"]), (&json!("Film"), &json!(0.5)));
    assert_eq!(app.fails(json!({"op": "speed", "id": first, "value": 2})), "locked");
    app.run(json!({"op": "select", "kind": "clip", "id": first}));
    assert_eq!(app.fails(json!({"op": "delete"})), "locked");
    assert_eq!(app.fails(json!({"op": "add_media", "media": media, "place": "end"})), "wrong_track");
    let state = app.step(json!({"op": "master_volume", "volume": 0.5}));
    assert_eq!(state["master_volume"], 0.5);
}

#[test]
fn the_library_keeps_files() {
    let app = App::default();
    let paths = [fixture("rgb-3s.mp4"), "/nowhere.mp4".into(), fixture("portrait.mp4")];
    let state = app.step(json!({"op": "import", "paths": paths, "target": "library"}));
    assert_eq!((count(&state["media"]), count(&state["main"])), (2, 0));
    app.run(json!({"op": "undo"}));
    let state = app.run(json!({"op": "import", "paths": paths, "target": "overlay", "at": 1}));
    assert_eq!(state["result"]["failed"], 1);
    // One after the other on one track.
    assert_eq!((count(&state["lanes"]), count(&state["lanes"][0]["clips"])), (1, 2));
    let (used, other) = (state["media"][0]["id"].clone(), state["media"][1]["id"].clone());
    // Known already.
    let state = app.run(json!({"op": "import", "path": fixture("rgb-3s.mp4"), "target": "insert", "at": 0}));
    assert_eq!((count(&state["media"]), count(&state["main"])), (2, 1));
    let state = app.step(json!({"op": "rename_media", "media": used, "name": " Beach "}));
    assert_eq!(state["media"][0]["name"], "Beach");
    let state = app.step(json!({"op": "remove_media", "media": other}));
    assert_eq!((count(&state["media"]), count(&state["lanes"][0]["clips"])), (1, 1));
    app.run(json!({"op": "import", "path": fixture("mirrored.mp4"), "target": "library"}));
    let state = app.step(json!({"op": "remove_unused_media"}));
    assert_eq!(count(&state["media"]), 1);
    let state = app.step(json!({"op": "relink", "media": used, "path": fixture("see-through.mov")}));
    assert!(state["media"][0]["path"].as_str().unwrap().ends_with("see-through.mov"));
}

#[test]
fn photos_become_clips() {
    let photo = Scratch::new("photo.png");
    media::save_png(&photo.0, 64, 32, &[200; 64 * 32 * 4]).unwrap();
    let app = App::default();
    let state = app.run(json!({"op": "import", "path": photo.text(), "target": "main"}));
    assert_eq!((&state["media"][0]["still"], &state["main"][0]["held"]), (&json!(true), &json!(true)));
    let id = state["main"][0]["id"].clone();
    let state = app.step(json!({"op": "trim", "id": id, "edge": "end", "delta": 20}));
    assert!(state["duration"].as_f64().unwrap() > 20.0);
    assert_eq!(app.fails(json!({"op": "reverse", "id": id, "on": true})), "held");
    let media = state["media"][0]["id"].as_u64().unwrap();
    assert!(app.0.thumbnail(media, 160, 160).is_some());
    assert!(crate::filmstrip::Filmstrip::start(&app.0, media, 80).unwrap().next().is_some());
}

#[test]
fn a_filmstrip_shows_the_whole_video() {
    let (app, _) = App::with_clips();
    let media = app.state()["media"][0]["id"].as_u64().unwrap();
    let strip = crate::filmstrip::Filmstrip::start(&app.0, media, 40).unwrap();
    let pictures: Vec<_> = std::iter::from_fn(|| strip.next()).collect();
    assert_eq!((strip.step, pictures.len()), (1.0, 3));
    // Red, green, blue, as RGBA.
    for (channel, (index, width, height, rgba)) in pictures.iter().enumerate() {
        assert_eq!((channel, rgba.len()), (*index, (width * height * 4) as usize));
        assert!(rgba[channel] > 100 && rgba[(channel + 1) % 3] < 100, "{channel}: {:?}", &rgba[..4]);
    }
    assert!(!app.0.waveform(media).is_empty());
}

#[test]
fn sounds_are_treated() {
    let file = sound("treated.wav");
    let app = App::default();
    let state = app.run(json!({"op": "import", "path": file.text(), "target": "audio", "at": 1}));
    let id = state["lanes"][0]["clips"][0]["id"].clone();
    let clip = |state: &Value| state["lanes"][0]["clips"][0].clone();
    let treated = json!({"pan": -0.5, "denoise": 0.5, "equalizer": "Bass", "voice": "Robot"});
    let state = app.step(json!({"op": "set_sound", "id": id, "sound": treated}));
    assert_eq!(clip(&state)["sound"], treated);
    let state = app.step(json!({"op": "set_sound", "id": id, "sound": {"voice": "None"}}));
    assert!(clip(&state)["sound"].get("voice").is_none());

    let state = app.run(json!({"op": "normalize", "id": id, "on": true}));
    assert_eq!(clip(&state)["measuring"], true);
    app.wait();
    let state = app.state();
    assert_eq!((&clip(&state)["sound"]["normalize"], &clip(&state)["measuring"]), (&json!(true), &json!(false)));
    let state = app.run(json!({"op": "undo"}));
    assert!(clip(&state)["sound"].get("normalize").is_none());
    app.run(json!({"op": "redo"}));
    app.step(json!({"op": "normalize", "id": id, "on": false}));

    // Reset while it is being measured: it doesn't come back on.
    app.run(json!({"op": "normalize", "id": id, "on": true}));
    let state = app.run(json!({"op": "set_sound", "id": id, "sound": {"normalize": false, "denoise": 0.0}}));
    assert_eq!(clip(&state)["measuring"], false);
    app.wait();
    assert!(clip(&app.state())["sound"].get("normalize").is_none());

    // Beats are shown, not edited.
    let edits = app.state()["edits"].clone();
    let state = app.run(json!({"op": "beats", "id": id, "on": true}));
    assert_eq!(clip(&state)["finding_beats"], true);
    let notes = app.wait();
    let state = app.state();
    let beats = count(&clip(&state)["beats"]);
    assert!(beats > 10, "{beats} beats, {notes:?}");
    assert_eq!((&notes[0]["code"], &state["edits"]), (&json!("beats_found"), &edits));
    // A piece between two beats has none, but they are shown for its file.
    app.run(json!({"op": "split", "at": 1.3}));
    let state = app.run(json!({"op": "trim", "id": id, "edge": "start", "delta": 0.15}));
    assert_eq!((count(&clip(&state)["beats"]), &clip(&state)["beats_shown"]), (0, &json!(true)));
    let state = app.run(json!({"op": "beats", "id": id, "on": false}));
    assert_eq!((count(&clip(&state)["beats"]), &clip(&state)["beats_shown"]), (0, &json!(false)));
    assert_eq!(count(&state["lanes"][0]["clips"][1]["beats"]), 0);
}

#[test]
fn a_voice_over_lands_where_it_began() {
    let file = sound("voice.wav");
    let (app, _) = App::with_clips();
    let state = app.step(json!({"op": "voice_over", "path": file.text(), "at": 1.5, "lead": 0.25}));
    let clip = &state["lanes"][0]["clips"][0];
    assert!(close(&clip["start"], 1.5) && close(&clip["source_start"], 0.25));
}

#[test]
fn texts_take_every_style() {
    let app = App::default();
    let state = app.step(json!({"op": "add_text", "at": 1, "text": "Hi", "look": "News"}));
    assert_eq!((&state["texts"][0]["text"], &state["texts"][0]["anchor"][0]), (&json!("Hi"), &json!(0.5)));
    app.run(json!({"op": "add_text", "at": 5, "text": "Ho"}));
    let state = app.run(json!({"op": "select_all"}));
    let ids = [0, 1].map(|index| state["texts"][index]["id"].clone());
    // Every field, with something other than its default.
    let whole = json!({
        "font_size": 50.0, "color": 0x112233, "bold": true, "italic": true, "background": false, "position": "Top",
        "font_family": "serif", "uppercase": true, "letter_spacing": 0.5, "line_spacing": 1.5, "align": "Left",
        "wrap_width": 0.5, "stroke_width": 0.125, "stroke_color": 1, "shadow": true, "shadow_color": 2,
        "shadow_distance": 0.5, "shadow_angle": 90.0, "shadow_blur": 0.5, "shadow_opacity": 0.5,
        "background_color": 3, "background_opacity": 0.5, "background_rounding": 0.5, "background_padding": 0.5,
        "opacity": 0.5, "rotation": 45.0, "scale": 2.0, "highlight": "Box", "highlight_color": 4,
        "animation": {
            "enter": "Fade", "enter_length": 0.25, "exit": "Pop", "exit_length": 0.75,
            "repeat": "Wave", "repeat_length": 2.0,
        },
    });
    let style = serde_json::to_value(editor::captions::CaptionStyle::default()).unwrap();
    assert_eq!(whole.as_object().unwrap().len(), style.as_object().unwrap().len(), "a new field of CaptionStyle?");
    let state = app.step(json!({"op": "set_style", "style": whole}));
    assert_eq!((&state["texts"][0]["style"], &state["texts"][1]["style"]), (&whole, &whole));
    // One alone, and only that field.
    let state = app.step(json!({"op": "set_style", "kind": "text", "id": ids[1], "style": {"bold": false}}));
    assert_eq!(state["texts"][0]["style"], whole);
    assert!(state["texts"][1]["style"].get("bold").is_none());
    assert_eq!(state["texts"][1]["style"]["font_size"], 50.0);
    app.step(json!({"op": "apply_text_look", "look": "Comic"}));

    let state = app.step(json!({"op": "move_text", "id": ids[0], "x": 0.25, "y": 0.75}));
    assert_eq!(state["texts"][0]["anchor"], json!([0.25, 0.75]));
    let boxes = app.run(json!({"op": "boxes", "at": 1.5}));
    assert!(close(&boxes["texts"][0]["x"], 0.25), "{boxes}");
}

#[test]
fn every_text_style_has_a_picture() {
    let looks = TextPreset::ALL.map(|look| json!({"look": command::named(&look), "text": "Look"}));
    let templates = CaptionTemplate::ALL.map(|it| json!({"template": command::named(&it), "text": "Say it"}));
    let font = json!({"style": {"font_family": "serif", "background": false}, "text": "Aa"});
    let mut seen = Vec::new();
    for request in looks.into_iter().chain(templates).chain([font]) {
        let picture = text_picture(&request.to_string(), 232, 116).unwrap();
        // Letters in the middle, nothing at the corners.
        assert!(picture.chunks_exact(4).any(|pixel| pixel[3] == 255), "{request}");
        assert_eq!(picture[3], 0, "{request}");
        assert!(!seen.contains(&picture), "{request}");
        seen.push(picture);
    }
    assert!(text_picture(r#"{"look": "Nope", "text": "Look"}"#, 232, 116).is_err());
}

#[test]
fn a_text_typed_live_is_one_step() {
    let app = App::default();
    let state = app.run(json!({"op": "add_text", "at": 0, "text": "H", "coalesce": "drag 1"}));
    let id = &state["texts"][0]["id"];
    app.run(json!({"op": "set_text", "id": id, "text": "Hi", "coalesce": "drag 1"}));
    let state = app.run(json!({"op": "undo"}));
    assert_eq!((count(&state["texts"]), &state["can_undo"]), (0, &json!(false)));
}

#[test]
fn shapes_change_field_by_field() {
    let app = App::default();
    for kind in ["Star", "Circle"] {
        let state = app.step(json!({"op": "add_shape", "at": 0, "kind": kind, "position": [0.25, 0.5]}));
        assert!(state["texts"].as_array().unwrap().iter().any(|item| item["shape"]["kind"] == kind));
    }
    app.run(json!({"op": "select_all"}));
    app.run(json!({"op": "set_shape", "id": 0, "shape": {"height": 0.5}}));
    // Each keeps the height it had.
    let state = app.step(json!({"op": "set_shape", "shape": {"width": 0.75, "fill": null, "stroke_width": 0.0625}}));
    let shape = |id: u64| state["texts"].as_array().unwrap().iter().find(|item| item["id"] == id).unwrap()["shape"].clone();
    assert_eq!((&shape(0)["width"], &shape(1)["width"]), (&json!(0.75), &json!(0.75)));
    assert_eq!(shape(0)["height"], 0.5);
    assert!(close(&shape(1)["height"], 0.35));
    assert_eq!((&shape(0)["fill"], &shape(0)["stroke_width"]), (&Value::Null, &json!(0.0625)));
}

#[test]
fn captions_are_cut_joined_and_searched() {
    let app = App::default();
    let srt = Scratch::new("in.srt");
    std::fs::write(&srt.0, "1\n00:00:00,000 --> 00:00:02,000\nGood day\n\n2\n00:00:02,000 --> 00:00:04,000\nBad day\n")
        .unwrap();
    let state = app.step(json!({"op": "import_srt", "path": srt.text()}));
    assert_eq!(count(&state["captions"]), 2);
    let first = state["captions"][0]["id"].clone();
    let state = app.step(json!({"op": "split_item", "kind": "caption", "id": first, "at": 1.0}));
    assert_eq!((count(&state["captions"]), &state["captions"][0]["text"]), (3, &json!("Good")));
    let state = app.step(json!({"op": "merge_next", "kind": "caption", "id": first}));
    assert_eq!(state["captions"][0]["text"], "Good day");
    app.run(json!({"op": "select_all"}));
    let state = app.step(json!({"op": "merge_selected"}));
    assert_eq!(count(&state["captions"]), 1);
    app.run(json!({"op": "undo"}));

    let found = app.run(json!({"op": "find", "text": "DAY"}));
    assert_eq!((count(&found["found"]), &found["found"][0]["kind"]), (2, &json!("caption")));
    assert_eq!(count(&app.run(json!({"op": "find", "text": "DAY", "match_case": true}))["found"]), 0);
    let state = app.run(json!({"op": "replace_text", "find": "day", "with": "night"}));
    assert_eq!((&state["result"]["count"], &state["captions"][1]["text"]), (&json!(2), &json!("Bad night")));

    let state = app.step(json!({"op": "set_item_span", "kind": "caption", "id": first, "start": 5, "end": 6}));
    assert!(state["captions"].as_array().unwrap().iter().any(|item| close(&item["start"], 5.0)));
    app.step(json!({"op": "trim_item", "kind": "caption", "id": first, "edge": "end", "delta": 0.5}));
    app.step(json!({"op": "set_text", "kind": "caption", "id": first, "text": "Late"}));
    let state = app.step(json!({"op": "apply_template", "template": "Karaoke"}));
    assert_eq!(state["captions"][0]["style"]["highlight"], "Karaoke");

    let out = Scratch::new("out.srt");
    app.run(json!({"op": "export_srt", "path": out.text()}));
    let written = std::fs::read_to_string(&out.0).unwrap();
    assert!(written.contains("Bad night") && written.contains("Late"));
}

#[test]
fn captions_that_arrive_are_one_step() {
    let app = App::default();
    app.run(json!({"op": "add_caption", "at": 10, "text": "Kept"}));
    let mut session = lock(&app.0.session);
    let cue = |start: f64, end: f64, text: &str| (start, end, text.to_string().into());
    session.bring_captions(vec![cue(0.0, 1.0, "One"), cue(1.0, 2.0, "Two")], (0.0, 4.0), CaptionSource::Main);
    drop(session);
    let state = app.state();
    assert_eq!((count(&state["captions"]), &state["captions"][2]["text"]), (3, &json!("Kept")));
    assert_eq!(count(&app.run(json!({"op": "undo"}))["captions"]), 1);
    // Nothing to listen to.
    assert_eq!(app.fails(json!({"op": "captions", "quality": "Fast"})), "no_sound");
}

#[test]
fn exports_what_is_asked_for() {
    let (app, _) = App::with_clips();
    for (format, name) in [("Mp4", "out.mp4"), ("Gif", "out.gif"), ("Png", "out.png"), ("Wav", "out.wav")] {
        let out = Scratch::new(name);
        let options = json!({
            "op": "export", "path": out.text(), "format": format, "resolution": "P720", "quality": "Smaller",
            "range": [0.5, 1.5], "gif_size": "Small", "gif_frame_rate": 10,
        });
        app.run(options.clone());
        app.wait();
        let jobs = app.run(json!({"op": "jobs"}));
        assert_eq!((&jobs["export"]["done"], &jobs["export"]["error"]), (&json!(true), &Value::Null), "{format}");
        assert!(std::fs::metadata(&out.0).unwrap().len() > 0);
        if format == "Mp4" {
            let info = media::probe(&out.0).unwrap();
            assert!((info.duration - 1.0).abs() < 0.1 && info.video.is_some(), "{info:?}");
        }
        app.run(json!({"op": "clear", "job": "export"}));
        assert!(app.run(json!({"op": "jobs"}))["export"].is_null());
    }
    let estimate = |options: Value| app.run(options)["bytes"].as_u64().unwrap();
    let whole = estimate(json!({"op": "estimate"}));
    assert!(whole > 0 && estimate(json!({"op": "estimate", "range": [0, 1]})) < whole);
    // What went wrong comes with a code.
    let out = Scratch::new("none.mp4");
    app.run(json!({"op": "export", "path": out.text(), "range": [2, 2]}));
    app.wait();
    let error = app.run(json!({"op": "jobs"}))["export"]["error"].clone();
    assert!(error.as_str().unwrap().starts_with("empty_range: "), "{error}");
    assert_eq!(App::default().fails(json!({"op": "export", "path": out.text()})), "empty_timeline");
}

#[test]
fn a_fine_cutout_asks_for_its_model_before_the_export() {
    // Nothing is downloaded in an empty folder.
    let folder = std::env::temp_dir().join(format!("android-{}-no-models", std::process::id()));
    editor::paths::set_app_data_dir(folder);
    let (app, [_, second, _]) = App::with_clips();
    let needs = |options: Value| {
        let mut command = json!({"op": "estimate"});
        command.as_object_mut().unwrap().extend(options.as_object().unwrap().clone());
        app.run(command)["needs_fine_model"].clone()
    };
    app.run(json!({"op": "set_look", "id": second, "look": {"cutout": {}}}));
    assert_eq!(needs(json!({})), false);
    app.run(json!({"op": "set_look", "id": second, "look": {"cutout": {"quality": "Fine"}}}));
    assert_eq!(needs(json!({})), true);
    // Only where it is seen.
    assert_eq!(needs(json!({"range": [0, 0.5]})), false);
    assert_eq!(needs(json!({"format": "Wav"})), false);
    let out = Scratch::new("fine.mp4");
    app.run(json!({"op": "export", "path": out.text()}));
    app.wait();
    let error = app.run(json!({"op": "jobs"}))["export"]["error"].clone();
    assert!(error.as_str().unwrap().starts_with("fine_model_missing: "), "{error}");
    assert!(!out.0.exists());
    let qualities = catalog::catalog()["cutout_qualities"].clone();
    assert_eq!(qualities[0], json!({"value": "Fast", "label": "Fast", "megabytes": 0, "downloaded": true}));
    assert_eq!(qualities[1], json!({"value": "Fine", "label": "Fine", "megabytes": 25, "downloaded": false}));
}

/// With the model that is part of the app, so nothing is fetched.
#[test]
fn a_cutout_model_is_a_job_of_its_own() {
    let app = App::default();
    assert!(app.run(json!({"op": "jobs"}))["cutout_model"].is_null());
    app.run(json!({"op": "download_cutout_model", "quality": "Fast"}));
    app.wait();
    let jobs = app.run(json!({"op": "jobs"}));
    assert_eq!(jobs["cutout_model"], json!({"quality": "Fast", "progress": 1.0, "done": true, "error": null}));
    assert!(jobs["model"].is_null(), "the speech model is another");
    app.run(json!({"op": "cancel", "job": "cutout_model"}));
    app.run(json!({"op": "clear", "job": "cutout_model"}));
    assert!(app.run(json!({"op": "jobs"}))["cutout_model"].is_null());
    assert_eq!(app.fails(json!({"op": "download_cutout_model", "quality": "Best"})), "bad_command");
}

#[test]
fn an_export_can_be_called_off() {
    let (app, _) = App::with_clips();
    let out = Scratch::new("cancelled.mp4");
    app.run(json!({"op": "export", "path": out.text(), "resolution": "P2160"}));
    app.run(json!({"op": "cancel", "job": "export"}));
    app.wait();
    let error = app.run(json!({"op": "jobs"}))["export"]["error"].clone();
    assert!(error.as_str().unwrap().starts_with("cancelled: "), "{error}");
    assert!(!out.0.exists());
}

#[test]
fn only_the_picture_speeds_up() {
    let (app, [first, second, third]) = App::with_clips();
    let clip = |state: &Value, index: usize| state["main"][index].clone();
    let heard = |state: &Value, index: usize| {
        let heard = &state["main"][index]["picture_speed"]["heard"];
        ["offset", "duration", "source_start"].map(|field| heard[field].as_f64().unwrap())
    };
    let near = |a: [f64; 3], b: [f64; 3]| assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05), "{a:?} {b:?}");
    let before = clip(&app.state(), 1);
    assert_eq!((&before["can_speed_picture_only"], &before["picture_speed"]), (&json!(true), &Value::Null));

    app.step(json!({"op": "picture_speed", "id": second, "on": true}));
    let fast = app.step(json!({"op": "speed", "id": second, "value": 2.0}));
    assert!(close(&clip(&fast, 1)["duration"], 0.5));
    near(heard(&fast, 1), [0.0, 0.5, 1.0]);
    let slow = app.step(json!({"op": "speed", "id": second, "value": 0.5}));
    assert!(close(&clip(&slow, 1)["duration"], 2.0));
    near(heard(&slow, 1), [0.0, 1.0, 1.0]);

    // Cut where it is silent already: there is nothing left to measure.
    let state = app.step(json!({"op": "split", "at": 2.5}));
    let rest = clip(&state, 2);
    assert_eq!(rest["picture_speed"], json!({"heard": null, "in_step": false}));
    assert_eq!(app.fails(json!({"op": "normalize", "id": rest["id"], "on": true})), "no_sound");
    app.run(json!({"op": "undo"}));
    app.run(json!({"op": "speed", "id": second, "value": 1.0}));
    let state = app.step(json!({"op": "picture_speed", "id": second, "on": false}));
    assert_eq!(clip(&state, 1)["picture_speed"], Value::Null);

    // Fades take at most half of what is heard, here one second of two.
    app.run(json!({"op": "picture_speed", "id": second, "on": true}));
    app.run(json!({"op": "speed", "id": second, "value": 0.5}));
    let state = app.step(json!({"op": "fades", "id": second, "in": 0, "out": 0.9}));
    assert!(close(&clip(&state, 1)["fade_out"], 0.5), "{}", clip(&state, 1)["fade_out"]);
    // Normal speed on the slider leaves the switch; asked for, it doesn't.
    let state = app.step(json!({"op": "speed", "id": second, "value": 1.0}));
    assert_eq!(clip(&state, 1)["picture_speed"]["in_step"], true);
    let state = app.step(json!({"op": "speed", "id": second, "value": 1.0, "rejoin": true}));
    assert_eq!(clip(&state, 1)["picture_speed"], Value::Null);

    // Several at once, those that can.
    let frozen = app.run(json!({"op": "freeze", "at": 0.5}))["result"]["clip"].clone();
    assert!(app.fails(json!({"op": "picture_speed", "id": frozen, "on": true})) == "bad_command");
    app.run(json!({"op": "select", "kind": "clip", "id": first}));
    for id in [&json!(third), &frozen] {
        app.run(json!({"op": "select", "kind": "clip", "id": id, "mode": "toggle"}));
    }
    let state = app.step(json!({"op": "picture_speed", "id": frozen, "on": true, "together": true}));
    for clip in state["main"].as_array().unwrap() {
        let chosen = clip["id"] == first || clip["id"] == third;
        assert_eq!(!clip["picture_speed"].is_null(), chosen, "{clip}");
    }
}

/// A video with the clicks of `sound`.
fn video_with_clicks(name: &str) -> Scratch {
    let (app, _) = App::with_clips();
    let (clicks, out) = (sound(&format!("{name}.wav")), Scratch::new(name));
    app.run(json!({"op": "set_track", "track": 0, "muted": true}));
    app.run(json!({"op": "import", "path": clicks.text(), "target": "audio", "at": 0}));
    app.run(json!({"op": "export", "path": out.text(), "format": "Mp4", "resolution": "P720", "quality": "Smaller"}));
    app.wait();
    assert_eq!(app.run(json!({"op": "jobs"}))["export"]["error"], Value::Null);
    out
}

#[test]
fn beats_follow_the_sound_and_not_the_picture() {
    let file = video_with_clicks("clicks.mp4");
    let app = App::default();
    let state = app.run(json!({"op": "import", "path": file.text(), "target": "main"}));
    let id = state["main"][0]["id"].clone();
    app.run(json!({"op": "beats", "id": id, "on": true}));
    app.wait();
    let beats = |state: &Value| -> Vec<f64> {
        state["main"][0]["beats"].as_array().unwrap().iter().map(|beat| beat.as_f64().unwrap()).collect()
    };
    let normal = beats(&app.state());
    assert!(normal.len() > 10, "{normal:?}");
    let fast = app.run(json!({"op": "speed", "id": id, "value": 2.0}));
    let duration = fast["main"][0]["duration"].as_f64().unwrap();
    assert!((beats(&fast)[1] - normal[1] / 2.0).abs() < 1e-6);
    let own = beats(&app.run(json!({"op": "picture_speed", "id": id, "on": true})));
    let heard: Vec<f64> = normal.into_iter().filter(|beat| *beat < duration).collect();
    assert_eq!(own.len(), heard.len());
    assert!(own.iter().zip(&heard).all(|(a, b)| (a - b).abs() < 1e-6), "{own:?} {heard:?}");

    // Past the end of the sound they can still be hidden.
    app.run(json!({"op": "speed", "id": id, "value": 0.5}));
    let state = app.run(json!({"op": "split", "at": 20.0}));
    let silent = &state["main"][1];
    assert_eq!((count(&silent["beats"]), &silent["beats_shown"]), (0, &json!(true)));
    let state = app.run(json!({"op": "beats", "id": silent["id"], "on": false}));
    assert_eq!(state["main"][1]["beats_shown"], false);
}

/// What the app's sound panels send.
#[test]
fn sound_panels_reset_at_once_and_take_only_the_sound_of_a_video() {
    let (app, [first, ..]) = App::with_clips();
    app.run(json!({"op": "set_sound", "id": first, "sound": {"pan": 0.5, "denoise": 0.5, "normalize": true, "voice": "Echo"}}));
    let untouched = json!({"pan": 0.0, "denoise": 0.0, "normalize": false, "equalizer": "Flat", "voice": "None"});
    let state = app.step(json!({"op": "set_sound", "id": first, "sound": untouched, "together": true}));
    assert_eq!(state["main"][0]["sound"], json!({}));

    let media = state["media"][0]["id"].clone();
    let state = app.step(json!({"op": "add_media", "media": media, "target": "audio", "at": 0.5}));
    let lane = &state["lanes"][0];
    assert_eq!((&lane["kind"], &lane["clips"][0]["start"]), (&json!("audio"), &json!(0.5)));
    assert_eq!(lane["clips"][0]["can_detach_audio"], false);
}

#[test]
fn a_reopened_project_keeps_every_setting() {
    let (app, [first, second, third]) = App::with_clips();
    for command in [
        json!({"op": "set_look", "id": first, "look": {"zoom": 1.5, "mask": {"shape": "Heart"}, "blend": "Add"}}),
        json!({"op": "set_look", "id": second, "look": {"cutout": {"quality": "Fine", "edge": 0.5}}}),
        json!({"op": "set_effects", "id": first, "effects": [{"kind": "Shake", "intensity": 0.5}]}),
        json!({"op": "set_animations", "id": first, "animations": {"exit": {"kind": "Wipe"}}}),
        json!({"op": "add_keyframe", "id": first, "property": "Zoom", "at": 0.5}),
        json!({"op": "set_background", "id": first, "background": {"Blur": 0.5}}),
        json!({"op": "set_sound", "id": first, "sound": {"pan": 0.5, "voice": "Echo"}}),
        json!({"op": "reverse", "id": second, "on": true}),
        json!({"op": "picture_speed", "id": second, "on": true}),
        json!({"op": "transition", "id": first, "kind": "Circle", "duration": 0.5}),
        json!({"op": "move_to", "id": third, "place": {"new_lane": 0}, "start": 0.5}),
        json!({"op": "set_track", "track": 0, "name": "Film", "volume": 0.5}),
        json!({"op": "master_volume", "volume": 0.75}),
        json!({"op": "aspect", "value": "9:16"}),
        json!({"op": "add_text", "at": 0, "look": "Retro", "style": {"animation": {"enter": "Pop"}}}),
        json!({"op": "add_shape", "at": 0, "kind": "Arrow"}),
        json!({"op": "add_caption", "at": 0, "text": "Olá"}),
        json!({"op": "apply_template", "template": "Marker"}),
        json!({"op": "select", "kind": "none"}),
    ] {
        app.run(command);
    }
    let file = Scratch::new("kept.opencut");
    let saved = app.run(json!({"op": "save", "path": file.text()}));
    assert_eq!(saved["dirty"], false);
    let other = App::default();
    let opened = other.run(json!({"op": "open", "path": file.text()}));
    for part in ["main", "lanes", "texts", "captions", "media", "main_track", "master_volume", "aspect", "duration"] {
        assert_eq!(opened[part], saved[part], "{part}");
    }
    assert_eq!((&opened["dirty"], &opened["can_undo"]), (&json!(false), &json!(false)));
    let state = other.run(json!({"op": "new"}));
    assert_eq!((count(&state["main"]), count(&state["media"]), &state["file"]), (0, 0, &Value::Null));
}

#[test]
fn a_lost_file_can_be_found_again() {
    let moving = Scratch::new("moving.mp4");
    std::fs::copy(fixture("rgb-3s.mp4"), &moving.0).unwrap();
    let app = App::default();
    app.run(json!({"op": "import", "path": moving.text(), "target": "main"}));
    let file = Scratch::new("lost.opencut");
    app.run(json!({"op": "save", "path": file.text()}));
    std::fs::remove_file(&moving.0).unwrap();
    let state = app.run(json!({"op": "open", "path": file.text()}));
    assert_eq!(state["media"][0]["missing"], true);
    let media = state["media"][0]["id"].clone();
    let state = app.run(json!({"op": "relink", "media": media, "path": fixture("rgb-3s.mp4")}));
    assert_eq!(state["media"][0]["missing"], false);
    let state = app.run(json!({"op": "undo"}));
    assert_eq!(state["media"][0]["missing"], true);
}

fn whole(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

/// Model.kt fills in these when the state leaves them out.
#[test]
fn the_app_knows_the_defaults() {
    let look = json!({
        "zoom": 1.0, "offset": [0.0, 0.0], "rotation": 0.0, "flip_h": false, "flip_v": false, "opacity": 1.0,
        "color": {
            "brightness": 0.0, "contrast": 0.0, "saturation": 0.0, "temperature": 0.0, "fade": 0.0,
            "vignette": 0.0, "hue": 0.0, "highlights": 0.0, "shadows": 0.0, "tint": 0.0,
        },
        "key": null, "filter": null, "crop": {"left": 0.0, "right": 0.0, "top": 0.0, "bottom": 0.0},
        "mask": null, "blend": "Normal",
    });
    assert_eq!(whole(editor::look::Look::default()), look);
    let cutout = json!({"quality": "Fast", "edge": 0.0, "softness": 0.3_f32});
    assert_eq!(whole(editor::cutout::Cutout::default()), cutout);
    let sound = json!({
        "pan": 0.0, "denoise": 0.0, "normalize": false, "normalize_gain": 1.0, "equalizer": "Flat", "voice": "None",
    });
    assert_eq!(whole(editor::sound::Sound::default()), sound);
    let mut style = whole(editor::captions::CaptionStyle::default());
    // 0.7 and the like aren't exact in 32 bits.
    for (_, value) in style.as_object_mut().unwrap() {
        if let Some(number) = value.as_f64().filter(|_| value.is_f64()) {
            *value = json!((number * 1e5).round() / 1e5);
        }
    }
    let wanted = json!({
        "font_size": 32.0, "color": 0xFFFFFF, "bold": false, "italic": false, "background": true,
        "position": "Bottom", "font_family": "", "uppercase": false, "letter_spacing": 0.0, "line_spacing": 1.0,
        "align": "Center", "wrap_width": 1.0, "stroke_width": 0.0, "stroke_color": 0, "shadow": false,
        "shadow_color": 0, "shadow_distance": 0.08, "shadow_angle": 45.0, "shadow_blur": 0.1, "shadow_opacity": 0.7,
        "background_color": 0, "background_opacity": 0.7, "background_rounding": 0.0, "background_padding": 0.0,
        "opacity": 1.0, "rotation": 0.0, "scale": 1.0, "highlight": "None", "highlight_color": 0xFFD60A,
        "animation": {
            "enter": "None", "enter_length": 0.5, "exit": "None", "exit_length": 0.5, "repeat": "None",
            "repeat_length": 1.0,
        },
    });
    assert_eq!(style, wanted);
}

/// Top, bottom, left and right of an item, in fractions of the frame.
fn edges(app: &App, kind: &str, at: f64, id: &Value) -> [f64; 4] {
    let boxes = app.run(json!({"op": "boxes", "at": at}));
    let found = boxes[kind].as_array().unwrap().iter().find(|area| area["id"] == *id).unwrap().clone();
    let of = |name: &str| found[name].as_f64().unwrap();
    let (x, y, width, height) = (of("x"), of("y"), of("width") / 2.0, of("height") / 2.0);
    [y - height, y + height, x - width, x + width]
}

#[test]
fn new_captions_in_a_tall_frame_stay_clear_of_the_apps() {
    let app = App::default();
    // Made before, at an edge: it stays there.
    let state = app.run(json!({"op": "add_caption", "at": 0, "text": "Before"}));
    let before = state["captions"][0]["id"].clone();
    assert_eq!((&state["covered"], &state["captions"][0]["anchor"]), (&Value::Null, &Value::Null));
    let state = app.run(json!({"op": "aspect", "value": "9:16"}));
    assert_eq!(state["captions"][0]["anchor"], Value::Null);
    let line = 1.0 - state["covered"]["bottom"].as_f64().unwrap();
    assert!(edges(&app, "captions", 0.5, &before)[1] > line);

    let state = app.step(json!({"op": "add_caption", "at": 5, "text": "Good day to you"}));
    let id = state["captions"][1]["id"].clone();
    let [_, bottom, _, _] = edges(&app, "captions", 5.5, &id);
    assert!(bottom < line && bottom > line - 0.03, "{bottom}");
    // More lines grow upwards.
    let long = "Good day to you and to everybody else who is watching this";
    app.step(json!({"op": "set_text", "kind": "caption", "id": id, "text": long}));
    let grown = edges(&app, "captions", 5.5, &id);
    assert!((grown[1] - bottom).abs() < 1e-3 && grown[1] - grown[0] > 0.1, "{grown:?}");
    app.step(json!({"op": "apply_template", "template": "Karaoke"}));
    assert!((edges(&app, "captions", 5.5, &id)[1] - bottom).abs() < 1e-3);
    // At the same time, one above the other.
    let state = app.step(json!({"op": "add_caption", "at": 5, "text": "Me too"}));
    let other = state["captions"][2]["id"].clone();
    assert!(edges(&app, "captions", 5.5, &other)[1] < edges(&app, "captions", 5.5, &id)[0]);
    // The position goes on meaning something, and a finger may move it.
    app.step(json!({"op": "set_style", "kind": "caption", "id": other, "style": {"position": "Top"}}));
    let top = edges(&app, "captions", 5.5, &other)[0];
    assert!(close(&json!(top), state["covered"]["top"].as_f64().unwrap()) && top > 0.11, "{top}");
    let state = app.step(json!({"op": "move_text", "kind": "caption", "id": other, "x": 0.5, "y": 0.25}));
    assert_eq!(state["captions"][2]["anchor"], json!([0.5, 0.25]));
}

#[test]
fn captions_with_a_place_are_cut_by_their_words() {
    let app = App::default();
    app.run(json!({"op": "aspect", "value": "9:16"}));
    let cue = (0.0, 4.0, "One two three four".to_string().into());
    lock(&app.0.session).bring_captions(vec![cue], (0.0, 4.0), CaptionSource::All);
    let state = app.run(json!({"op": "select_all"}));
    assert!(state["captions"][0]["anchor"].is_array());
    let state = app.step(json!({"op": "split", "at": 2.0}));
    let texts = |state: &Value| [0, 1].map(|index| state["captions"][index]["text"].as_str().unwrap().to_string());
    let [first, second] = texts(&state);
    assert_eq!(format!("{first} {second}"), "One two three four");
    assert_eq!((&state["captions"][0]["selected"], &state["captions"][1]["selected"]), (&json!(false), &json!(true)));
    let state = app.step(json!({"op": "merge_next", "kind": "caption", "id": state["captions"][0]["id"]}));
    assert_eq!(state["captions"][0]["text"], "One two three four");
    let state = app.step(json!({"op": "split_all", "at": 2.0}));
    assert_eq!(texts(&state), [first, second]);
}

#[test]
fn long_words_stay_inside_a_narrow_frame() {
    let app = App::default();
    app.run(json!({"op": "aspect", "value": "9:16"}));
    let inside = |kind: &str, at: f64, id: &Value| {
        let [_, _, left, right] = edges(&app, kind, at, id);
        left > 0.0 && right < 1.0
    };
    for (at, word) in ["Responsabilidade", "Inconstitucionalissimamente", "https://example.com/a/very/long/address/indeed"]
        .into_iter()
        .enumerate()
    {
        let at = at as f64 * 10.0;
        let state = app.step(json!({"op": "add_text", "at": at, "text": word}));
        let id = state["texts"].as_array().unwrap().last().unwrap()["id"].clone();
        assert!(inside("texts", at + 0.5, &id), "{word}");
        let state = app.step(json!({"op": "add_caption", "at": at, "text": word}));
        let id = state["captions"].as_array().unwrap().last().unwrap()["id"].clone();
        assert!(inside("captions", at + 0.5, &id), "{word}");
    }
    // A caption typed letter by letter stays on its line, and so when the word goes.
    let state = app.run(json!({"op": "add_caption", "at": 40, "text": "R", "coalesce": "drag 2"}));
    let id = state["captions"].as_array().unwrap().last().unwrap()["id"].clone();
    app.run(json!({"op": "set_style", "kind": "caption", "id": id, "style": {"font_size": 40}, "coalesce": "drag 2"}));
    let line = edges(&app, "captions", 40.5, &id)[1];
    let word = "Inconstitucionalissimamente";
    for end in (2..=word.len()).chain((1..word.len()).rev()) {
        app.run(json!({"op": "set_text", "kind": "caption", "id": id, "text": word[..end], "coalesce": "drag 2"}));
        let bottom = edges(&app, "captions", 40.5, &id)[1];
        assert!((bottom - line).abs() < 2e-3 && inside("captions", 40.5, &id), "{end}: {bottom} {line}");
    }
    // Typed letter by letter, it grows back once the word is gone.
    let size = |state: &Value| state["texts"].as_array().unwrap().last().unwrap()["size"].clone();
    let state = app.run(json!({"op": "add_text", "at": 50, "text": "Ola", "coalesce": "drag 1"}));
    let (id, usual) = (state["texts"][3]["id"].clone(), size(&state));
    for text in ["Responsa", "Responsabilidade", "Responsabilidades"] {
        app.run(json!({"op": "set_text", "id": id, "text": text, "coalesce": "drag 1"}));
        assert!(inside("texts", 50.5, &id), "{text}");
    }
    assert_ne!(size(&app.state()), usual);
    assert_eq!(size(&app.run(json!({"op": "set_text", "id": id, "text": "Res", "coalesce": "drag 1"}))), usual);
    // Short words keep the size they were given, and a title at the bottom ends above what is covered.
    let state = app.step(json!({"op": "add_text", "at": 70, "text": "News of the day", "look": "News"}));
    let id = state["texts"].as_array().unwrap().last().unwrap()["id"].clone();
    assert!(edges(&app, "texts", 70.5, &id)[1] < 0.78);
}

#[test]
fn new_words_in_a_tall_frame_keep_off_the_buttons() {
    let app = App::default();
    let wide = "Good day to you and to everybody else who is watching";
    // Made before the frame was tall: it stays as it is.
    let state = app.run(json!({"op": "add_text", "at": 0, "text": wide}));
    let before = state["texts"][0]["id"].clone();
    let state = app.run(json!({"op": "aspect", "value": "9:16"}));
    assert_eq!(state["texts"][0]["style"]["wrap_width"], Value::Null);
    let side = state["covered"]["side"][0].as_f64().unwrap();
    app.run(json!({"op": "set_text", "id": before, "text": format!("{wide} this")}));
    assert_eq!(app.state()["texts"][0]["style"]["wrap_width"], Value::Null);
    for (at, text) in [(10, wide), (20, "Responsabilidade"), (30, "Oi")] {
        for (op, kind) in [("add_text", "texts"), ("add_caption", "captions")] {
            let state = app.step(json!({"op": op, "at": at, "text": "O"}));
            let id = state[kind].as_array().unwrap().last().unwrap()["id"].clone();
            app.step(json!({"op": "set_text", "kind": &kind[..kind.len() - 1], "id": id, "text": text}));
            let [_, _, _, right] = edges(&app, kind, at as f64 + 0.5, &id);
            // Captions have a box, whose edge may go under them: the words don't.
            let slack = if kind == "captions" { 0.03 } else { 0.0 };
            assert!(right < side + slack, "{kind} {text}: {right}");
        }
    }
    // Above the buttons there is all the width.
    let state = app.step(json!({"op": "add_text", "at": 40, "text": "Good day to you", "position": [0.5, 0.2]}));
    assert_eq!(state["texts"].as_array().unwrap().last().unwrap()["style"]["wrap_width"], Value::Null);
}

#[test]
fn clips_of_another_shape_are_fitted_together() {
    let (app, [first, _, last]) = App::with_clips();
    app.run(json!({"op": "aspect", "value": "9:16"}));
    let state = app.step(json!({"op": "fit", "ids": [first, last], "fill": false, "background": {"Blur": 0.5}}));
    let of = |state: &Value, name: &str| [0, 1, 2].map(|index| state["main"][index][name].clone());
    assert_eq!(of(&state, "background"), [json!({"Blur": 0.5}), json!("Black"), json!({"Blur": 0.5})]);
    let state = app.step(json!({"op": "fit", "ids": [last], "fill": true}));
    assert_eq!(of(&state, "fill"), [json!(false), json!(false), json!(true)]);
}

const STRINGS: [&str; 2] = [
    include_str!("../../../app/src/main/res/values/strings_engine.xml"),
    include_str!("../../../app/src/main/res/values-pt/strings_engine.xml"),
];

#[test]
fn every_choice_has_a_name_in_both_languages() {
    let catalog = catalog::catalog();
    for strings in STRINGS {
        for (list, choices) in catalog.as_object().unwrap() {
            for choice in choices.as_array().into_iter().flatten() {
                let Some(value) = choice["value"].as_str() else { continue };
                // Languages name themselves, and so do the system's fonts.
                let own_name = match list.as_str() {
                    "languages" => value != "auto",
                    "fonts" => !editor::fonts::FontFamily::GENERIC.iter().any(|font| font.name() == value),
                    "aspects" => value != "Original",
                    _ => false,
                };
                assert!(own_name || strings.contains(&format!("<item>{list}.{value}=")), "{list}.{value}");
                if list == "aspects" {
                    assert!(strings.contains(&format!("<item>aspect_hints.{value}=")), "aspect_hints.{value}");
                }
            }
        }
    }
}

#[test]
fn every_problem_is_translated() {
    let sources = [
        include_str!("../session.rs"),
        include_str!("clips.rs"),
        include_str!("framing.rs"),
        include_str!("jobs.rs"),
        include_str!("library.rs"),
        include_str!("selection.rs"),
        include_str!("texts.rs"),
    ];
    let editor = include_str!("../../../app/src/main/java/app/opencut/android/Editor.kt");
    let codes: Vec<&str> = sources
        .iter()
        .flat_map(|source| source.split("problem(\"").skip(1))
        .filter_map(|rest| rest.split('"').next())
        // Said as they come, with a word before.
        .filter(|code| !["bad_command", "failed"].contains(code))
        .collect();
    assert!(codes.len() > 30);
    for code in codes {
        assert!(editor.contains(&format!("\"{code}\" ->")), "Editor.kt doesn't know {code}");
        for strings in STRINGS {
            assert!(strings.contains(&format!("name=\"engine_error_{code}\"")), "{code}");
        }
    }
    // Only a job says this one.
    assert!(STRINGS.iter().all(|strings| strings.contains("name=\"engine_error_fine_model_missing\"")));
}
