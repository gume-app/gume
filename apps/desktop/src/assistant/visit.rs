//! A check of everything but the window: the helper program, the socket, a
//! real video with speech, captions and an export. Only with the feature
//! `assistant-visit`, as GPUI must have the main thread and tests don't.
//!
//! `HOME` must be an empty folder with a speech model where the app keeps it,
//! `GUME_HELPER` the helper program and `GUME_VIDEO` someone talking
//! Portuguese for 20 s, "pausas" among the words, with pauses.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

use gpui::Application;
use serde_json::json;

use super::*;

/// The helper program, as an assistant uses it.
struct Helper {
    child: Child,
    input: ChildStdin,
    lines: flume::Receiver<String>,
}

impl Helper {
    fn start(program: &str, name: &str) -> Self {
        let mut command = Command::new(program);
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (sender, lines) = flume::unbounded();
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        std::thread::spawn(move || output.map_while(Result::ok).try_for_each(|line| sender.send(line)));
        let input = child.stdin.take().unwrap();
        let mut helper = Self { child, input, lines };
        helper.say(json!({"jsonrpc": "2.0", "id": "i", "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": name, "version": "1"}}}));
        helper
    }

    fn say(&mut self, message: Value) {
        writeln!(self.input, "{message}").unwrap();
    }

    /// A call's answer, or its error as text.
    async fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        self.say(json!({"jsonrpc": "2.0", "id": tool, "method": "tools/call",
            "params": {"name": tool, "arguments": args}}));
        loop {
            let line = self.lines.recv_async().await.expect("the helper answers");
            let answer: Value = serde_json::from_str(&line).unwrap();
            if answer["id"] != tool {
                continue;
            }
            let result = &answer["result"];
            let text = result["content"][0]["text"].as_str().unwrap().to_string();
            eprintln!("{tool}: {}", text.chars().take(300).collect::<String>());
            return if result["isError"] == true { Err(text) } else { Ok(serde_json::from_str(&text).unwrap()) };
        }
    }

    async fn job(&mut self, started: Value) -> Value {
        loop {
            let state = self.call("check_job", json!({"job": started["job"]})).await.unwrap();
            if state["state"] != "running" {
                return state;
            }
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn whole_visit(link: &Entity<Link>, project: &Entity<Project>, video: PathBuf, cx: &mut AsyncApp) {
    let program = std::env::var("GUME_HELPER").expect("GUME_HELPER is the helper program");
    let wait = |cx: &AsyncApp, ms| cx.background_executor().timer(Duration::from_millis(ms));
    // Nobody listens until the switch is on.
    let mut helper = Helper::start(&program, "Test");
    assert!(helper.call("get_project", json!({})).await.is_err());
    link.update(cx, |link, cx| link.turn(true, cx)).unwrap();
    assert!(link.read_with(cx, |link, _| link.is_on() && link.trouble.is_none()).unwrap());

    // The question comes with the first call, which waits for the answer.
    let person = cx.spawn({
        let link = link.clone();
        async move |cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let asked = link.update(cx, |link, cx| {
                    let asked = link.asking.clone();
                    link.allow(asked.as_deref() == Some("Test"), cx);
                    asked
                });
                if let Some(name) = asked.unwrap() {
                    return name;
                }
            }
        }
    });
    let empty = helper.call("get_project", json!({})).await;
    assert_eq!(person.await, "Test");
    eprintln!("empty project: {}", empty.is_ok());

    project.update(cx, |project, cx| project.import(vec![video], cx)).unwrap();
    while project.read_with(cx, |project, _| project.duration() <= 0.0).unwrap() {
        wait(cx, 100).await;
    }
    let request = "cut, yellow captions, upright";
    let cut = loop {
        match helper.call("cut_pauses", json!({"request": request})).await {
            Err(why) if why.starts_with("sound_not_ready") => wait(cx, 300).await,
            other => break other.unwrap(),
        }
    };
    assert!(cut["duration"].as_f64().unwrap() < 18.0, "{cut}");
    let look = json!({"request": request, "color": "#FFD60A", "language": "pt"});
    let started = helper.call("make_captions", look).await.unwrap();
    let captions = helper.job(started).await;
    assert_eq!(captions["state"], "done", "{captions}");
    helper.call("set_format", json!({"request": request, "format": "9:16", "fill": true})).await.unwrap();
    let heard = helper.call("get_captions", json!({})).await.unwrap().to_string();
    assert!(heard.contains("pausas"), "{heard}");
    let options = json!({"name": "visit", "resolution": "720p", "quality": "smaller"});
    let started = helper.call("export_video", options).await.unwrap();
    let done = helper.job(started).await;
    assert_eq!(done["state"], "done", "{done}");

    // Stop holds it until it may go on, and Undo takes all of it back.
    link.update(cx, |link, cx| link.stop(cx)).unwrap();
    let square = json!({"request": "square", "format": "1:1", "fill": false});
    assert!(helper.call("set_format", square.clone()).await.unwrap_err().starts_with("stopped"));
    link.update(cx, |link, cx| link.go_on(cx)).unwrap();
    // It waits while the person drags something.
    link.update(cx, |link, _| link.pressed = true).unwrap();
    assert!(helper.call("set_format", square).await.unwrap_err().starts_with("busy"));
    link.update(cx, |link, _| link.pressed = false).unwrap();
    assert!(link.read_with(cx, |link, cx| link.can_undo(link.project.read(cx))).unwrap());
    link.update(cx, |link, cx| link.undo(cx)).unwrap();
    let whole = project.read_with(cx, |project, _| (project.duration(), project.captions.captions().len()));
    assert!(whole.as_ref().is_ok_and(|(length, captions)| *length > 20.0 && *captions == 0), "{whole:?}");
    let more = json!({"request": request, "format": "1:1", "fill": false});
    assert!(helper.call("set_format", more).await.unwrap_err().starts_with("person_undid"));

    link.update(cx, |link, cx| link.turn(false, cx)).unwrap();
    assert!(helper.call("get_project", json!({})).await.is_err());
    assert!(!socket::folder().unwrap().join("assistant.sock").exists());
}

pub(crate) fn run() {
    let video = PathBuf::from(std::env::var("GUME_VIDEO").expect("GUME_VIDEO is a video with speech"));
    assert!(!switch_file().exists(), "HOME must be an empty folder");
    Application::headless().run(move |cx| {
        let project = cx.new(|cx| {
            let mut project = Project::new();
            project.start_background_tasks(cx);
            project
        });
        let link = cx.new(|cx| Link::new(project.clone(), cx));
        cx.spawn(async move |cx| {
            whole_visit(&link, &project, video, cx).await;
            println!("the whole visit went well");
            // Leaving the loop would end the process on some systems.
            std::process::exit(0);
        })
        .detach();
    });
}
