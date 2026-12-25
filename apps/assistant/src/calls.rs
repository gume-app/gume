//! Calls on their way: which are running, in what order, and which the
//! assistant gave up on.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::editor;

/// The answer as text, or why there is none.
pub type Outcome = Result<String, String>;

/// Calls that may wait for their turn.
const WAITING: usize = 16;
/// `check_job` calls that may wait at the same time.
const CHECKING: usize = 3;
/// How long `check_job` waits when the assistant doesn't say.
const JOB_WAIT: f64 = 20.0;

pub struct Call {
    pub tool: &'static str,
    pub args: Value,
    pub client: String,
    /// Whether it can change the project.
    pub edits: bool,
    pub came: Instant,
    pub cancelled: Arc<AtomicBool>,
}

impl Call {
    pub fn new(tool: &'static Value, args: Value, client: String) -> Self {
        Self {
            tool: tool["name"].as_str().unwrap_or_default(),
            args,
            client,
            edits: tool["annotations"]["readOnlyHint"] != true,
            came: Instant::now(),
            cancelled: Arc::default(),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn run(mut self) -> Outcome {
        let answer = if self.tool == "check_job" { self.wait_for_job() } else { editor::call(&self) };
        answer.map(|answer| match answer {
            Value::String(text) => text,
            answer => answer.to_string(),
        })
    }

    /// Asks until the job is over or the time is up, so that the assistant
    /// doesn't have to.
    fn wait_for_job(&mut self) -> Result<Value, String> {
        let wait = self.args.as_object_mut().and_then(|args| args.remove("wait"));
        let seconds = wait.and_then(|wait| wait.as_f64()).unwrap_or(JOB_WAIT);
        let until = self.came + Duration::from_secs_f64(seconds);
        let mut pause = Duration::from_millis(250);
        loop {
            let answer = editor::call(self)?;
            let left = until.saturating_duration_since(Instant::now());
            if answer["state"] != "running" || left.is_zero() || self.is_cancelled() {
                return Ok(answer);
            }
            thread::sleep(pause.min(left));
            pause = Duration::from_secs(1);
        }
    }
}

type Finish = Box<dyn FnOnce(Outcome) + Send>;

#[derive(Default)]
pub struct Calls {
    running: Arc<Mutex<HashMap<Value, Arc<AtomicBool>>>>,
    /// Does the calls one after the other. Starts with the first of them.
    line: Option<SyncSender<(Call, Finish)>>,
    /// Shared with each `check_job` thread while it lasts.
    checking: Arc<()>,
}

impl Calls {
    /// Runs the call and gives its outcome to `answer`, unless it is
    /// cancelled. False if its id is in use.
    pub fn start(&mut self, id: &Value, call: Call, answer: impl FnOnce(Outcome) + Send + 'static) -> bool {
        {
            let mut running = self.running.lock().unwrap();
            if running.contains_key(id) {
                return false;
            }
            running.insert(id.clone(), call.cancelled.clone());
        }
        let finish: Finish = {
            let (running, id, cancelled) = (self.running.clone(), id.clone(), call.cancelled.clone());
            Box::new(move |outcome| {
                let mut running = running.lock().unwrap();
                if !cancelled.load(Ordering::Relaxed) {
                    running.remove(&id);
                    drop(running);
                    answer(outcome);
                }
            })
        };
        // Everything keeps the order it came in, except what must not wait
        // behind a long edit.
        match call.tool {
            "check_job" if Arc::strong_count(&self.checking) > CHECKING => finish(Err(editor::BUSY.into())),
            "check_job" => {
                let checking = self.checking.clone();
                thread::spawn(move || {
                    let outcome = call.run();
                    drop(checking);
                    finish(outcome);
                });
            }
            "cancel_job" => {
                thread::spawn(move || finish(call.run()));
            }
            _ => {
                let line = self.line.get_or_insert_with(in_order);
                if let Err(TrySendError::Full((_, finish)) | TrySendError::Disconnected((_, finish))) =
                    line.try_send((call, finish))
                {
                    finish(Err(editor::BUSY.into()));
                }
            }
        }
        true
    }

    pub fn cancel(&mut self, id: &Value) {
        if let Some(cancelled) = self.running.lock().unwrap().remove(id) {
            cancelled.store(true, Ordering::Relaxed);
        }
    }
}

/// Does one call after the other.
fn in_order() -> SyncSender<(Call, Finish)> {
    let (line, calls) = sync_channel::<(Call, Finish)>(WAITING);
    thread::spawn(move || {
        for (call, finish) in calls {
            if !call.is_cancelled() {
                finish(call.run());
            }
        }
    });
    line
}
