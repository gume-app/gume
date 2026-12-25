//! Where the helper program knocks: a socket file only this person can use.
//! `apps/assistant/PROTOCOL.md` says what goes over it. Nothing here knows
//! the project: each call is handed on, and its answer sent back.

use std::io::{ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

use crate::project::assistant::Answered;

const VERSION: u64 = 1;
const MAX_LINE: usize = 1 << 20;
/// Connections at once: two helpers, busy with all they may.
const MOST: usize = 10;
/// For the whole request to arrive, and for the answer to be taken.
const PATIENCE: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(50);
/// How often to see whether the helper is still there.
const TICK: Duration = Duration::from_millis(200);

/// One call, waiting for its answer.
pub(super) struct Ask {
    pub tool: String,
    pub arguments: Value,
    /// What the assistant calls itself. Anyone can say anything.
    pub client: String,
    pub until: Instant,
    gone: Arc<AtomicBool>,
    pub reply: flume::Sender<Answered<Value>>,
}

impl Ask {
    /// Too late to begin with it: nobody waits for the answer.
    pub fn is_over(&self) -> bool {
        self.gone.load(Ordering::Relaxed) || Instant::now() >= self.until
    }
}

#[derive(Deserialize)]
struct Request {
    v: u64,
    #[serde(default)]
    client: String,
    tool: String,
    #[serde(default)]
    args: Value,
    wait_ms: u64,
}

/// Listens until it is dropped.
pub(super) struct Listener {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    pub asks: flume::Receiver<Ask>,
}

/// The folder of the socket, always the same: assistants may start the
/// helper without the person's settings.
pub(super) fn folder() -> Option<PathBuf> {
    std::env::home_dir().filter(|home| home.is_absolute()).map(|home| home.join(".gume"))
}

#[cfg(unix)]
fn only_ours(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// The person's own folder is closed to others on Windows already.
#[cfg(not(unix))]
fn only_ours(_: &Path, _: u32) -> std::io::Result<()> {
    Ok(())
}

impl Listener {
    /// Starts listening, or says why it can't.
    pub fn open(folder: &Path) -> Result<Self, String> {
        let failed = |error: std::io::Error| format!("Assistants can't connect on this computer: {error}");
        std::fs::create_dir_all(folder).map_err(failed)?;
        // Fails if it is someone else's.
        only_ours(folder, 0o700).map_err(failed)?;
        let path = folder.join("assistant.sock");
        if std::fs::symlink_metadata(&path).is_ok() {
            if UnixStream::connect(&path).is_ok() {
                return Err("Another Gume window has the assistant already. Turn it off there, or close it".into());
            }
            // Left behind by one that didn't close well.
            std::fs::remove_file(&path).map_err(failed)?;
        }
        let listener = UnixListener::bind(&path).map_err(failed)?;
        only_ours(&path, 0o600).map_err(failed)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, asks) = flume::unbounded();
        let stopped = stop.clone();
        std::thread::Builder::new()
            .name("assistant".into())
            .spawn(move || listen(&listener, &sender, &stopped))
            .map_err(failed)?;
        Ok(Self { path, stop, asks })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // It waits for the next to knock.
        let _ = UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

fn listen(listener: &UnixListener, asks: &flume::Sender<Ask>, stop: &AtomicBool) {
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        let stream = listener.accept();
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok((mut stream, _)) = stream else {
            // Out of files, most likely: that passes.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        if open.fetch_add(1, Ordering::SeqCst) >= MOST {
            open.fetch_sub(1, Ordering::SeqCst);
            // Closing on what wasn't read could take the answer along.
            let _ = read_line(&mut stream, Instant::now() + TICK);
            let _ = stream.set_write_timeout(Some(TICK));
            send(stream, &refusal("busy", "Too many calls at once. Wait for the others, then try again."));
            continue;
        }
        let (asks, count) = (asks.clone(), open.clone());
        let started = std::thread::Builder::new().name("assistant-call".into()).spawn(move || {
            serve(stream, &asks);
            count.fetch_sub(1, Ordering::SeqCst);
        });
        if started.is_err() {
            open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn refusal(code: &str, message: &str) -> Value {
    json!({"v": VERSION, "error": {"code": code, "message": message}})
}

fn send(mut stream: UnixStream, answer: &Value) {
    let _ = stream.write_all(format!("{answer}\n").as_bytes());
}

/// One connection: a line in, a line out.
fn serve(mut stream: UnixStream, asks: &flume::Sender<Ask>) {
    let came = Instant::now();
    if stream.set_write_timeout(Some(PATIENCE)).is_err() {
        return;
    }
    let Some(line) = read_line(&mut stream, came + PATIENCE) else { return };
    let request: Request = match serde_json::from_slice(&line) {
        Ok(request) => request,
        Err(_) => {
            // Another version may have other fields.
            let v = serde_json::from_slice::<Value>(&line).ok().and_then(|line| line["v"].as_u64());
            let code = if v.is_some_and(|v| v != VERSION) { "other_version" } else { "bad_input" };
            return send(stream, &refusal(code, "Gume doesn't understand this call."));
        }
    };
    if request.v != VERSION {
        return send(stream, &refusal("other_version", "Gume speaks another version."));
    }
    let (reply, answers) = flume::bounded(1);
    let gone = Arc::new(AtomicBool::new(false));
    let until = came + Duration::from_millis(request.wait_ms).min(LONGEST);
    let ask = Ask {
        tool: request.tool,
        arguments: if request.args.is_null() { json!({}) } else { request.args },
        client: request.client.chars().take(64).collect(),
        until,
        gone: gone.clone(),
        reply,
    };
    let off = || refusal("not_allowed", "The person turned the assistant off in Gume. Nothing was done.");
    if asks.send(ask).is_err() {
        return send(stream, &off());
    }
    let answer = loop {
        match answers.recv_timeout(TICK) {
            Ok(Ok(answer)) => break json!({"v": VERSION, "ok": answer}),
            Ok(Err(error)) => break refusal(error.code, &error.message),
            Err(flume::RecvTimeoutError::Disconnected) => break off(),
            // One that began still ends: only its answer is lost.
            Err(flume::RecvTimeoutError::Timeout) => {
                if has_left(&mut stream) {
                    return gone.store(true, Ordering::Relaxed);
                }
            }
        }
        if Instant::now() >= until + PATIENCE {
            gone.store(true, Ordering::Relaxed);
            break refusal("busy", "Gume is still busy with this. Call get_project to see whether it was done.");
        }
    };
    send(stream, &answer);
}

fn read_line(stream: &mut UnixStream, until: Instant) -> Option<Vec<u8>> {
    let (mut line, mut part) = (Vec::new(), [0; 8192]);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return None;
        }
        let count = match stream.read(&mut part) {
            Ok(0) => return None,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        let end = part[..count].iter().position(|byte| *byte == b'\n');
        line.extend_from_slice(&part[..end.unwrap_or(count)]);
        if line.len() >= MAX_LINE {
            return None;
        }
        if end.is_some() {
            return Some(line);
        }
    }
}

/// Whether the helper closed its side. It has nothing more to say.
fn has_left(stream: &mut UnixStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let left = match stream.read(&mut [0; 64]) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error) => !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::TimedOut),
    };
    left || stream.set_nonblocking(false).is_err()
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::project::assistant::refuse;

    fn place(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("gume-{}-{name}", std::process::id()))
    }

    fn say(folder: &Path, line: &str) -> UnixStream {
        let mut stream = UnixStream::connect(folder.join("assistant.sock")).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        stream.write_all(line.as_bytes()).unwrap();
        stream
    }

    fn hear(mut stream: UnixStream) -> Value {
        let mut text = String::new();
        let _ = stream.read_to_string(&mut text);
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    const CALL: &str = "{\"v\":1,\"helper\":\"0\",\"client\":\"Claude\",\"tool\":\"get_project\",\"args\":{},\"wait_ms\":9000}\n";

    #[test]
    fn a_call_goes_in_and_its_answer_out() {
        let folder = place("call");
        let listener = Listener::open(&folder).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&folder), mode(&folder.join("assistant.sock"))), (0o700, 0o600));
        let stream = say(&folder, CALL);
        let ask = listener.asks.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((ask.tool.as_str(), ask.client.as_str(), ask.is_over()), ("get_project", "Claude", false));
        ask.reply.send(Ok(json!({"name": "trip"}))).unwrap();
        assert_eq!(hear(stream), json!({"v": 1, "ok": {"name": "trip"}}));

        let stream = say(&folder, CALL);
        listener.asks.recv_timeout(Duration::from_secs(10)).unwrap().reply.send(refuse("busy", "Wait.")).unwrap();
        assert_eq!(hear(stream)["error"]["code"], "busy");
        // The switch goes off while one waits.
        let stream = say(&folder, CALL);
        let ask = listener.asks.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(ask);
        assert_eq!(hear(stream)["error"]["code"], "not_allowed");
        drop(listener);
        assert!(!folder.join("assistant.sock").exists());
        assert!(UnixStream::connect(folder.join("assistant.sock")).is_err());
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn junk_is_answered_or_closed() {
        let folder = place("junk");
        let listener = Listener::open(&folder).unwrap();
        assert_eq!(hear(say(&folder, "hello\n"))["error"]["code"], "bad_input");
        assert_eq!(hear(say(&folder, "{\"v\":2,\"new\":true}\n"))["error"]["code"], "other_version");
        // Silent, and without an end.
        let begun = Instant::now();
        assert_eq!(hear(say(&folder, "{\"v\":1")), Value::Null);
        assert!(begun.elapsed() < PATIENCE + Duration::from_secs(1));
        assert!(listener.asks.is_empty());
        let mut stream = UnixStream::connect(folder.join("assistant.sock")).unwrap();
        // Refused before all of it is sent.
        let _ = stream.write_all(&vec![b'x'; MAX_LINE + 10]);
        assert_eq!(hear(stream), Value::Null);
        drop(listener);
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn a_helper_that_left_is_noticed_and_too_many_are_refused() {
        let folder = place("left");
        let listener = Listener::open(&folder).unwrap();
        let stream = say(&folder, CALL);
        let ask = listener.asks.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(!ask.is_over());
        drop(stream);
        std::thread::sleep(TICK * 3);
        assert!(ask.is_over());
        drop(ask);
        std::thread::sleep(TICK);
        let open: Vec<_> = (0..MOST).map(|_| say(&folder, CALL)).collect();
        let asks: Vec<_> = (0..MOST).map(|_| listener.asks.recv_timeout(Duration::from_secs(10)).unwrap()).collect();
        assert_eq!(hear(say(&folder, CALL))["error"]["code"], "busy");
        drop((open, asks));
        drop(listener);
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn one_window_at_a_time_and_leftovers_are_replaced() {
        let folder = place("two");
        let listener = Listener::open(&folder).unwrap();
        assert!(Listener::open(&folder).is_err_and(|why| why.contains("Another")));
        drop(listener);
        // As after a crash: the file, and nobody behind it.
        drop(UnixListener::bind(folder.join("assistant.sock")).unwrap());
        drop(Listener::open(&folder).unwrap());
        std::fs::remove_dir(folder).unwrap();
    }
}
