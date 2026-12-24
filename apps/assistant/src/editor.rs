//! The other side: one connection to the open editor for each call.
//! `PROTOCOL.md` says what goes over it.

use std::io::{ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
#[cfg(windows)]
use uds_windows::UnixStream;

use crate::MAX_LINE;
use crate::calls::Call;

/// Of the contract with the editor, not of the program.
const VERSION: u64 = 1;
/// From when the call came. Assistants give up after 60 s or more.
const LIMIT: Duration = Duration::from_secs(50);
/// Then the editor may still say that it ran out of time.
const GRACE: Duration = Duration::from_secs(3);
/// Less than this isn't worth sending.
const LEAST: Duration = Duration::from_secs(1);
const CONNECT: Duration = Duration::from_secs(2);
/// How often to see whether the assistant cancelled.
const TICK: Duration = Duration::from_millis(100);

pub const BUSY: &str = "busy: Too many calls at once. Nothing was done for this one. Wait for the others, then try again.";
const NOT_OPEN: &str = "not_open: Gume isn't open, or doesn't allow assistants. Ask the person to open their project \
                        in Gume and turn on \"Let an assistant edit in this window\" in Menu > Connect an assistant. \
                        Then try again.";
const BLOCKED: &str = "blocked: The system doesn't let this helper reach Gume. The assistant may run in a sandbox, or \
                       as another user. Ask the person to allow it, or to start the assistant outside the sandbox.";
const TOO_LONG: &str = "bad_input: That is too much for one call. Nothing was done. Send less at a time.";
const BAD_ANSWER: &str = "bad_answer: Gume answered something this helper doesn't understand. Call get_project to see \
                          how the project is. If it happens again, ask the person to update Gume.";

fn socket() -> Option<PathBuf> {
    let home = std::env::home_dir().filter(|home| home.is_absolute())?;
    Some(home.join(".gume").join("assistant.sock"))
}

/// Connecting has no time limit of its own, so a thread does it.
fn connect() -> Result<UnixStream, String> {
    static STUCK: AtomicUsize = AtomicUsize::new(0);
    let silent = || "no_answer: Gume is open but not answering. Ask the person to look at it, then try again.".to_owned();
    let path = socket().ok_or(NOT_OPEN)?;
    if STUCK.load(Ordering::Relaxed) >= 8 {
        return Err(silent());
    }
    let (sender, connection) = mpsc::channel();
    STUCK.fetch_add(1, Ordering::Relaxed);
    thread::spawn(move || {
        let _ = sender.send(UnixStream::connect(path));
        STUCK.fetch_sub(1, Ordering::Relaxed);
    });
    match connection.recv_timeout(CONNECT) {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(error)) if error.kind() == ErrorKind::PermissionDenied => Err(BLOCKED.into()),
        Ok(Err(_)) => Err(NOT_OPEN.into()),
        Err(_) => Err(silent()),
    }
}

/// What to say when it isn't known whether the call was done.
fn lost(call: &Call, what: &str) -> String {
    let then = if call.edits {
        "This call may have been done or not: when Gume answers again, call get_project before repeating it."
    } else {
        "Nothing was changed. Try again in a moment."
    };
    format!("{what} {then}")
}

pub fn call(call: &Call) -> Result<Value, String> {
    let until = call.came + LIMIT;
    if until.saturating_duration_since(Instant::now()) < LEAST {
        return Err(BUSY.into());
    }
    let mut stream = connect()?;
    let left = until.saturating_duration_since(Instant::now());
    let line = json!({
        "v": VERSION,
        "helper": env!("CARGO_PKG_VERSION"),
        "client": call.client,
        "tool": call.tool,
        "args": call.args,
        "wait_ms": left.as_millis() as u64,
    });
    let line = format!("{line}\n");
    if line.len() > MAX_LINE {
        return Err(TOO_LONG.into());
    }
    let closed = || lost(call, "closed: Gume closed before answering.");
    let ready = stream.set_write_timeout(Some(CONNECT)).and_then(|()| stream.set_read_timeout(Some(TICK)));
    // An editor that refuses may answer without reading everything, so a
    // failed write isn't the end.
    ready.map_err(|_| closed())?;
    let _ = stream.write_all(line.as_bytes());
    let answer = read_line(&mut stream, call, until + GRACE)?.ok_or_else(closed)?;
    read_answer(&answer)
}

/// The answer's line. `None` if the connection ends first.
fn read_line(stream: &mut UnixStream, call: &Call, until: Instant) -> Result<Option<Vec<u8>>, String> {
    let (mut line, mut part) = (Vec::new(), [0; 8192]);
    loop {
        if call.is_cancelled() {
            return Err(String::new()); // Nobody reads it.
        }
        if Instant::now() >= until {
            return Err(lost(call, "no_answer: Gume didn't answer in time. It may be waiting for the person."));
        }
        let count = match stream.read(&mut part) {
            Ok(0) => return Ok(None),
            Ok(count) => count,
            Err(error) => match error.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted => continue,
                _ => return Ok(None),
            },
        };
        let end = part[..count].iter().position(|byte| *byte == b'\n');
        line.extend_from_slice(&part[..end.unwrap_or(count)]);
        if line.len() >= MAX_LINE {
            return Err(BAD_ANSWER.into());
        }
        if end.is_some() {
            return Ok(Some(line));
        }
    }
}

fn read_answer(line: &[u8]) -> Result<Value, String> {
    let mut answer: Value = serde_json::from_slice(line).map_err(|_| BAD_ANSWER)?;
    match answer["v"].as_u64() {
        Some(VERSION) => {}
        Some(newer) if newer > VERSION => {
            return Err("other_version: Gume was updated and this connection is from before. Ask the person to connect \
                        the assistant again, in Menu > Connect an assistant."
                .into());
        }
        Some(_) => {
            return Err("other_version: This Gume is older than its connection to the assistant. Ask the person to \
                        update Gume."
                .into());
        }
        None => return Err(BAD_ANSWER.into()),
    }
    if let Some(error) = answer.get("error") {
        let code = error["code"].as_str().unwrap_or("failed");
        let message = error["message"].as_str().unwrap_or("Gume couldn't do it.");
        return Err(match code {
            "unknown_tool" => "unknown_tool: This Gume is older and can't do that yet. Ask the person to update it.".into(),
            _ => format!("{code}: {message}"),
        });
    }
    answer.get_mut("ok").map(Value::take).ok_or_else(|| BAD_ANSWER.into())
}
