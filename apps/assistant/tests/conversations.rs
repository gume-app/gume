//! The real program, between a pretend assistant and a pretend editor.
//! Unix only: on Windows the editor's side of the socket needs a crate.
#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const LONG: Duration = Duration::from_secs(10);

/// A home folder of its own, removed afterwards.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("gume-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let home = std::env::temp_dir().join(name);
        fs::create_dir_all(home.join(".gume")).unwrap();
        Self(home)
    }

    fn open_editor(&self) -> UnixListener {
        UnixListener::bind(self.0.join(".gume/assistant.sock")).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Helper {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<String>,
}

impl Helper {
    fn start(home: &Home) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_gume-assistant"))
            .env_clear()
            .env("HOME", &home.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (sender, output) = channel();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        thread::spawn(move || lines.map_while(Result::ok).try_for_each(|line| sender.send(line)));
        Self { input: child.stdin.take(), child, output }
    }

    /// One that has already been through `initialize`.
    fn ready(home: &Home) -> Self {
        let mut helper = Self::start(home);
        helper.say(json!({"jsonrpc": "2.0", "id": "i", "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "Test", "version": "1"}}}));
        assert_eq!(helper.hear()["id"], "i");
        helper
    }

    fn write(&mut self, bytes: &[u8]) {
        self.input.as_mut().unwrap().write_all(bytes).unwrap();
    }

    fn say(&mut self, message: Value) {
        self.write(format!("{message}\n").as_bytes());
    }

    fn call(&mut self, id: i32, tool: &str, args: Value) {
        self.say(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": args}}));
    }

    fn hear(&mut self) -> Value {
        serde_json::from_str(&self.output.recv_timeout(LONG).expect("an answer")).expect("JSON")
    }

    fn hears_nothing(&mut self) {
        assert_eq!(self.output.recv_timeout(Duration::from_millis(300)).ok(), None);
    }

    /// The text of a call's answer, and whether it failed.
    fn outcome(&mut self, id: i32) -> (String, bool) {
        let answer = self.hear();
        assert_eq!(answer["id"], id, "{answer}");
        let result = &answer["result"];
        (result["content"][0]["text"].as_str().unwrap().into(), result["isError"].as_bool().unwrap())
    }

    fn fails(&mut self, id: i32, code: &str) -> String {
        let (text, failed) = self.outcome(id);
        assert!(failed && text.starts_with(&format!("{code}: ")), "{text}");
        text
    }

    /// Closes its input, and says how it ended.
    fn close(&mut self) -> Option<i32> {
        self.input = None;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.code();
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("still running after its input closed");
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn hear_call(editor: &UnixListener) -> (UnixStream, Value) {
    let (stream, _) = editor.accept().unwrap();
    stream.set_read_timeout(Some(LONG)).unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    assert!(line.ends_with('\n'));
    (stream, serde_json::from_str(&line).unwrap())
}

fn answer(mut stream: UnixStream, answer: Value) {
    stream.write_all(format!("{answer}\n").as_bytes()).unwrap();
}

/// Plays a conversation: `>` to the helper, `<` from it, `?` what the editor
/// gets, `!` what it answers.
fn play(conversation: &str) {
    let home = Home::new();
    let editor = home.open_editor();
    let mut helper = Helper::start(&home);
    let mut connection = None;
    for line in conversation.lines().filter(|line| !line.is_empty()) {
        let (side, message) = line.split_at(1);
        let message = message.trim().replace("VERSION", env!("CARGO_PKG_VERSION"));
        let expected = || serde_json::from_str::<Value>(&message).expect(line);
        match side {
            ">" => helper.write(format!("{message}\n").as_bytes()),
            "<" => {
                let mut heard = helper.hear();
                // Long, and looked at in other tests.
                for long in ["instructions", "tools"] {
                    if let Some(value) = heard.get_mut("result").and_then(|result| result.get_mut(long)) {
                        let whole = value.to_string().len() > 500;
                        assert!(whole, "{long}: {value}");
                        *value = json!("...");
                    }
                }
                assert_eq!(heard, expected());
            }
            "?" => {
                let (stream, mut heard) = hear_call(&editor);
                let wait = heard["wait_ms"].take().as_u64().unwrap();
                assert!((40_000..=50_000).contains(&wait));
                assert_eq!(heard, expected());
                connection = Some(stream);
            }
            "!" => answer(connection.take().unwrap(), expected()),
            _ => panic!("{line}"),
        }
    }
    helper.hears_nothing();
    assert_eq!(helper.close(), Some(0));
}

#[test]
fn a_conversation_since_2026_07_28() {
    play(include_str!("2026-07-28.txt"));
}

#[test]
fn a_conversation_before_it() {
    play(include_str!("2025-11-25.txt"));
}

#[test]
fn older_versions_get_the_nearest_known() {
    let home = Home::new();
    for (asked, given) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2024-11-05"),
        ("2024-11-05", "2024-11-05"),
        ("2024-10-07", "2025-11-25"),
        ("2099-01-01", "2025-11-25"),
        ("", "2025-11-25"),
    ] {
        let mut helper = Helper::start(&home);
        helper.say(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": asked}}));
        assert_eq!(helper.hear()["result"]["protocolVersion"], given, "{asked}");
    }
}

#[test]
fn hostile_input_gets_errors_and_does_no_harm() {
    let home = Home::new();
    let mut helper = Helper::ready(&home);
    let deep = format!("{{\"id\":1,\"a\":{}", "[".repeat(100_000));
    let cases: [(&[u8], Value, i32); 18] = [
        (b"hello", Value::Null, -32700),
        (b"\xff\xfe{}", Value::Null, -32700),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,", Value::Null, -32700),
        (deep.as_bytes(), Value::Null, -32700),
        (b"[]", Value::Null, -32600),
        (b"[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]", Value::Null, -32600),
        (b"7", Value::Null, -32600),
        (b"{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"ping\"}", Value::Null, -32600),
        (b"{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"ping\"}", Value::Null, -32600),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1.5,\"method\":\"ping\"}", Value::Null, -32600),
        (b"{\"id\":1,\"method\":\"ping\"}", json!(1), -32600),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":7}", json!(1), -32600),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"resources/list\"}", json!(1), -32601),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":[]}", json!(1), -32602),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":{\"cursor\":\"x\"}}", json!(1), -32602),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\"}", json!(1), -32602),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"rm\"}}", json!(1), -32602),
        (
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"get_project\",\"arguments\":[]}}",
            json!(1),
            -32602,
        ),
    ];
    for (input, id, code) in cases {
        helper.write(input);
        helper.write(b"\n");
        let heard = helper.hear();
        let input = String::from_utf8_lossy(&input[..input.len().min(90)]);
        assert_eq!((&heard["id"], &heard["error"]["code"]), (&id, &json!(code)), "{input}");
    }
    // Not answered at all.
    helper.write(b"\n  \r\n{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n{\"jsonrpc\":\"2.0\",\"method\":\"tools/call\"}\n");
    helper.write(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\"}\n");
    helper.write(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":[1]}}\n");
    // A line of 8 MB is thrown away as it comes.
    helper.write(b"{\"id\":\"");
    (0..8).for_each(|_| helper.write(&vec![b'a'; 1 << 20]));
    helper.write(b"\"}\n");
    assert_eq!(helper.hear()["error"]["message"], "Message too long: the limit is 1 MB");
    // Bad arguments never reach the editor, which isn't even there.
    helper.call(2, "cut_pauses", json!({"request": "a", "file": "/etc/passwd"}));
    assert!(helper.fails(2, "bad_input").contains("There is no `file`"));
    helper.say(json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}));
    assert_eq!(helper.hear(), json!({"jsonrpc": "2.0", "id": 3, "result": {}}));
    assert_eq!(helper.close(), Some(0));
}

#[test]
fn a_closed_editor_is_explained_and_may_open_later() {
    let home = Home::new();
    let mut helper = Helper::ready(&home);
    helper.call(1, "get_project", json!({}));
    assert!(helper.fails(1, "not_open").contains("Menu > Connect an assistant"));
    // One that crashed leaves its socket.
    drop(home.open_editor());
    helper.call(2, "get_project", json!({}));
    helper.fails(2, "not_open");
    fs::remove_file(home.0.join(".gume/assistant.sock")).unwrap();
    let editor = home.open_editor();
    helper.call(3, "get_project", json!({}));
    answer(hear_call(&editor).0, json!({"v": 1, "ok": {"name": "Férias \u{2028}\n"}}));
    assert_eq!(helper.outcome(3), (json!({"name": "Férias \u{2028}\n"}).to_string(), false));
}

#[test]
fn an_editor_gone_midway_says_whether_to_worry() {
    let home = Home::new();
    let editor = home.open_editor();
    let mut helper = Helper::ready(&home);
    helper.call(1, "cut_pauses", json!({"request": "a"}));
    drop(hear_call(&editor));
    assert!(helper.fails(1, "closed").contains("may have been done or not"));
    helper.call(2, "get_project", json!({}));
    let (mut stream, _) = hear_call(&editor);
    stream.write_all(b"{\"v\":1,\"ok\":").unwrap();
    drop(stream);
    assert!(helper.fails(2, "closed").contains("Nothing was changed"));
}

#[test]
fn bad_answers_and_other_versions() {
    let home = Home::new();
    let editor = home.open_editor();
    let mut helper = Helper::ready(&home);
    for (line, code, part) in [
        ("junk", "bad_answer", ""),
        ("[]", "bad_answer", ""),
        ("{\"v\":1}", "bad_answer", ""),
        ("{\"v\":2,\"error\":{\"code\":\"other_version\"}}", "other_version", "connect the assistant again"),
        ("{\"v\":0,\"ok\":{}}", "other_version", "update Gume"),
        ("{\"v\":1,\"error\":{\"code\":\"unknown_tool\",\"message\":\"?\"}}", "unknown_tool", "update it"),
        ("{\"v\":1,\"error\":{}}", "failed", ""),
        ("{\"v\":1,\"error\":{\"code\":\"busy\",\"message\":\"Dragging\"}}", "busy", "busy: Dragging"),
    ] {
        helper.call(1, "get_project", json!({}));
        hear_call(&editor).0.write_all(format!("{line}\n").as_bytes()).unwrap();
        assert!(helper.fails(1, code).contains(part), "{line}");
    }
    // One that never stops talking is cut off.
    helper.call(2, "get_project", json!({}));
    let (mut stream, _) = hear_call(&editor);
    while stream.write_all(&[b' '; 4096]).is_ok() {}
    helper.fails(2, "bad_answer");
}

#[test]
fn calls_keep_their_order_and_wait_for_a_slow_editor() {
    let home = Home::new();
    let editor = home.open_editor();
    let mut helper = Helper::ready(&home);
    helper.call(1, "cut_pauses", json!({"request": "a"}));
    helper.call(2, "get_project", json!({}));
    let (first, call) = hear_call(&editor);
    assert_eq!(call["tool"], "cut_pauses");
    // Stopping a job and answering the assistant don't wait behind it.
    helper.call(3, "cancel_job", json!({"job": "x"}));
    let (stop, call) = hear_call(&editor);
    assert_eq!(call["tool"], "cancel_job");
    answer(stop, json!({"v": 1, "ok": {"state": "cancelled"}}));
    assert!(!helper.outcome(3).1);
    helper.say(json!({"jsonrpc": "2.0", "id": 4, "method": "ping"}));
    assert_eq!(helper.hear()["id"], 4);
    // The id of a call that still runs can't be used again.
    helper.call(1, "get_project", json!({}));
    assert_eq!(helper.hear()["error"]["code"], -32600);
    helper.hears_nothing();
    answer(first, json!({"v": 1, "ok": "cut"}));
    assert_eq!(helper.outcome(1), ("cut".into(), false));
    let (second, call) = hear_call(&editor);
    assert_eq!(call["tool"], "get_project");
    answer(second, json!({"v": 1, "ok": "read"}));
    assert_eq!(helper.outcome(2), ("read".into(), false));
}

#[test]
fn a_cancelled_call_leaves_the_editor_and_is_not_answered() {
    let home = Home::new();
    let editor = home.open_editor();
    let mut helper = Helper::ready(&home);
    helper.call(1, "cut_pauses", json!({"request": "a"}));
    helper.call(2, "cut_pauses", json!({"request": "b"}));
    helper.call(3, "get_project", json!({}));
    let (mut stream, _) = hear_call(&editor);
    for id in [2, 1] {
        helper.say(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id}}));
    }
    assert_eq!(stream.read(&mut [0]).unwrap(), 0, "the helper hangs up");
    // The second was never sent.
    let (stream, call) = hear_call(&editor);
    assert_eq!(call["tool"], "get_project");
    answer(stream, json!({"v": 1, "ok": {}}));
    assert_eq!(helper.outcome(3), ("{}".into(), false));
    helper.hears_nothing();
}

#[test]
fn too_many_calls_are_refused() {
    let home = Home::new();
    let editor = home.open_editor();
    let mut helper = Helper::ready(&home);
    helper.call(0, "get_project", json!({}));
    let (_held, _) = hear_call(&editor);
    for id in 1..=17 {
        helper.call(id, "get_project", json!({}));
    }
    helper.fails(17, "busy");
    let mut held = Vec::new();
    for id in 18..=20 {
        helper.call(id, "check_job", json!({"job": "x"}));
        held.push(hear_call(&editor));
    }
    helper.call(21, "check_job", json!({"job": "x"}));
    helper.fails(21, "busy");
    // Waiting calls don't keep it alive.
    assert_eq!(helper.close(), Some(0));
}

#[test]
fn the_helper_waits_for_jobs() {
    let home = Home::new();
    let editor = home.open_editor();
    let mut helper = Helper::ready(&home);
    let going = |state: &str| json!({"v": 1, "ok": {"job": "c1", "state": state}});
    helper.call(1, "check_job", json!({"job": "c1"}));
    for state in ["running", "running", "done"] {
        let (stream, call) = hear_call(&editor);
        assert_eq!(call["args"], json!({"job": "c1"}));
        helper.hears_nothing();
        answer(stream, going(state));
    }
    assert_eq!(helper.outcome(1), (going("done")["ok"].to_string(), false));
    // Without waiting, and with the time up.
    for wait in [0.0, 0.4] {
        let start = Instant::now();
        helper.call(2, "check_job", json!({"job": "c1", "wait": wait}));
        for _ in 0..if wait == 0.0 { 1 } else { 3 } {
            answer(hear_call(&editor).0, going("running"));
        }
        assert!(helper.outcome(2).0.contains("running"));
        assert!(start.elapsed().as_secs_f64() >= wait && start.elapsed() < Duration::from_secs(2));
    }
    // The editor closes while the job runs.
    helper.call(3, "check_job", json!({"job": "c1"}));
    answer(hear_call(&editor).0, going("running"));
    drop(editor);
    helper.fails(3, "not_open");
}

/// Takes almost a minute: `cargo test -- --ignored`.
#[test]
#[ignore]
fn an_editor_that_never_answers() {
    let home = Home::new();
    let editor = home.open_editor();
    let mut helper = Helper::ready(&home);
    let start = Instant::now();
    helper.call(1, "cut_pauses", json!({"request": "a"}));
    helper.call(2, "get_project", json!({}));
    let _held = hear_call(&editor);
    let line = helper.output.recv_timeout(Duration::from_secs(58)).unwrap();
    assert!(line.contains("no_answer: ") && start.elapsed() > Duration::from_secs(50), "{line}");
    // The time of the one behind it is up as well, and it is never sent.
    helper.fails(2, "busy");
    editor.set_nonblocking(true).unwrap();
    assert!(editor.accept().is_err());
}
