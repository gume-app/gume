//! An assistant on this computer working in the open project: whether it may,
//! what it is doing, and stopping it. `project/assistant.rs` has what it can
//! do. Off until the person turns it on, and then nothing of this runs.

pub(crate) mod connect;
mod socket;
#[cfg(feature = "assistant-visit")]
pub(crate) mod visit;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{AppContext, AsyncApp, Context, Entity, SharedString, Task, WeakEntity};
use serde_json::Value;

use crate::autocaption::Cue;
use crate::history::EditState;
use crate::project::Project;
use crate::project::assistant::{Answered, Assistant, Refusal, Report, Wanted, name, refuse};
use socket::{Ask, Listener};

/// How long an edit waits for the person to let go of what they drag.
const DRAGGING: Duration = Duration::from_secs(5);
/// How often to look again at what a call waits for.
const LOOK: Duration = Duration::from_millis(100);
/// Assistants the person may be asked about before it is always no.
const MOST_NAMES: usize = 6;

/// The latest request, for the card over the timeline.
#[derive(Clone)]
pub(crate) struct Card {
    pub client: SharedString,
    pub request: SharedString,
    /// What was done last.
    pub said: SharedString,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Era {
    offs: u32,
    stops: u32,
}

pub(crate) struct Link {
    project: Entity<Project>,
    assistant: Assistant,
    listening: Option<(Listener, Task<()>)>,
    /// Why it couldn't be turned on.
    pub trouble: Option<SharedString>,
    /// What the person answered, by the name an assistant gave itself.
    answers: HashMap<String, bool>,
    /// The one they are being asked about.
    pub asking: Option<String>,
    /// The last one that got an answer.
    pub connected: Option<SharedString>,
    /// A call that isn't about a job is being done.
    working: bool,
    pub stopped: bool,
    /// How often the person turned this off and pressed Stop: a call from
    /// before isn't let through after, even if it is all on again.
    ended: Era,
    pub card: Option<Card>,
    /// A mouse button is down.
    pub pressed: bool,
}

fn switch_file() -> PathBuf {
    crate::paths::app_data_dir().join("assistant.txt")
}

fn closing<E>(_: E) -> Refusal {
    Refusal { code: "failed", message: "Gume is closing. Nothing was changed.".into() }
}

fn text(value: &Value, field: &str) -> SharedString {
    value[field].as_str().unwrap_or_default().to_string().into()
}

impl Link {
    pub(crate) fn new(project: Entity<Project>, cx: &mut Context<Self>) -> Self {
        let mut link = Self {
            project,
            assistant: Assistant::new(),
            listening: None,
            trouble: None,
            answers: HashMap::new(),
            asking: None,
            connected: None,
            working: false,
            stopped: false,
            ended: Era::default(),
            card: None,
            pressed: false,
        };
        if !cfg!(feature = "mac-store") && std::fs::read_to_string(switch_file()).is_ok_and(|text| text.trim() == "on") {
            link.listen(cx);
        }
        // The socket file goes with the window.
        cx.on_app_quit(|link: &mut Self, _| {
            link.listening = None;
            async {}
        })
        .detach();
        link
    }

    pub(crate) fn is_on(&self) -> bool {
        self.listening.is_some()
    }

    /// The switch, remembered for the next time.
    pub(crate) fn turn(&mut self, on: bool, cx: &mut Context<Self>) {
        let _ = std::fs::create_dir_all(crate::paths::app_data_dir());
        let _ = std::fs::write(switch_file(), if on { "on" } else { "off" });
        if on {
            self.listen(cx);
        } else {
            self.assistant.cancel_all();
            self.listening = None;
            self.answers.clear();
            (self.asking, self.connected, self.card, self.trouble) = (None, None, None, None);
            self.stopped = false;
            self.ended.offs += 1;
        }
        cx.notify();
    }

    fn listen(&mut self, cx: &mut Context<Self>) {
        if self.listening.is_some() {
            return;
        }
        self.trouble = None;
        let opened = socket::folder().ok_or_else(|| "This computer has no home folder".to_string());
        match opened.and_then(|folder| Listener::open(&folder)) {
            Ok(listener) => {
                let asks = listener.asks.clone();
                let task = cx.spawn(async move |this, cx| {
                    while let Ok(ask) = asks.recv_async().await {
                        let started = this.update(cx, |_, cx| {
                            cx.spawn(async move |this, cx| {
                                let answer = Self::answer(&this, &ask, cx).await;
                                let _ = ask.reply.send(answer);
                            })
                            .detach();
                        });
                        if started.is_err() {
                            break;
                        }
                    }
                });
                self.listening = Some((listener, task));
            }
            Err(why) => self.trouble = Some(why.into()),
        }
    }

    /// Whether this assistant may go on; `None` while the person thinks.
    fn permission(&mut self, client: &str, cx: &mut Context<Self>) -> Option<bool> {
        if self.listening.is_none() {
            return Some(false);
        }
        let client = name(client);
        if let Some(answer) = self.answers.get(&client) {
            return Some(*answer);
        }
        if self.answers.len() >= MOST_NAMES {
            return Some(false);
        }
        if self.asking.is_none() {
            self.asking = Some(client);
            cx.notify();
        }
        None
    }

    /// The person's answer to the question.
    pub(crate) fn allow(&mut self, yes: bool, cx: &mut Context<Self>) {
        if let Some(client) = self.asking.take() {
            self.answers.insert(client, yes);
        }
        cx.notify();
    }

    /// Stops what the assistant is doing, until the person lets it go on.
    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        self.stopped = true;
        self.ended.stops += 1;
        self.assistant.cancel_all();
        cx.notify();
    }

    pub(crate) fn go_on(&mut self, cx: &mut Context<Self>) {
        self.stopped = false;
        cx.notify();
    }

    /// Those the person said no to.
    pub(crate) fn refused(&self) -> Vec<&str> {
        self.answers.iter().filter(|(_, yes)| !**yes).map(|(client, _)| client.as_str()).collect()
    }

    /// Asks again about those, when they next call.
    pub(crate) fn forget_refused(&mut self, cx: &mut Context<Self>) {
        self.answers.retain(|_, yes| *yes);
        cx.notify();
    }

    /// Whether a call let through at `since` may still go on.
    fn still(&self, since: Era, tool: &str) -> Answered<()> {
        if self.listening.is_none() || self.ended.offs != since.offs {
            return refuse("not_allowed", "The person turned this off in Gume. Don't try again unless they ask.");
        }
        let reads = matches!(tool, "get_project" | "get_captions" | "check_job" | "cancel_job");
        if !reads && (self.stopped || self.ended.stops != since.stops) {
            return refuse(
                "stopped",
                "The person pressed Stop. Do nothing more, and ask them what they want. \
                 They can let you go on in Gume.",
            );
        }
        Ok(())
    }

    pub(crate) fn can_undo(&self, project: &Project) -> bool {
        self.card.as_ref().is_some_and(|card| self.assistant.can_take_back(project, &card.request))
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.card.clone() else { return };
        let (assistant, project) = (&mut self.assistant, self.project.clone());
        if project.update(cx, |project, cx| assistant.undo(project, &card.request, cx)).is_ok() {
            self.card = Some(Card { said: "Undone".into(), ..card });
        }
        cx.notify();
    }

    async fn answer(this: &WeakEntity<Self>, ask: &Ask, cx: &mut AsyncApp) -> Answered<Value> {
        let pause = |cx: &AsyncApp| cx.background_executor().timer(LOOK);
        let since = loop {
            let (allowed, now) =
                this.update(cx, |link, cx| (link.permission(&ask.client, cx), link.ended)).map_err(closing)?;
            match allowed {
                Some(true) => break now,
                Some(false) => {
                    return refuse("not_allowed", "The person doesn't allow this in Gume. Don't try again unless they ask.");
                }
                None if ask.is_over() => {
                    return refuse(
                        "needs_person",
                        "Gume is asking the person whether you may edit. Ask them to answer there, then try again.",
                    );
                }
                None => pause(cx).await,
            }
        };
        if ask.is_over() {
            return refuse("busy", "There was no time left for this call. Nothing was done.");
        }
        if Assistant::is_about_jobs(&ask.tool) && ask.tool != "make_captions" {
            return this.update(cx, |link, cx| link.still(since, &ask.tool).and_then(|()| link.job(ask, cx))).map_err(closing)?;
        }
        // One at a time.
        while !this.update(cx, |link, _| !std::mem::replace(&mut link.working, true)).map_err(closing)? {
            if ask.is_over() {
                return refuse("busy", "Gume was busy with another call. Nothing was done: try again.");
            }
            pause(cx).await;
        }
        let answer = Self::in_turn(this, ask, since, cx).await;
        this.update(cx, |link, cx| {
            link.working = false;
            if link.ended.offs != since.offs {
                return;
            }
            link.connected = Some(link.known_as(&ask.client));
            if let (Ok(answer), Some(request)) = (&answer, ask.arguments["request"].as_str()) {
                if answer.get("changed").is_some() {
                    link.show(ask, request, text(answer, "changed"));
                } else if answer.get("job").is_some() {
                    link.show(ask, request, "Listening to make captions".into());
                }
            }
            cx.notify();
        })
        .map_err(closing)?;
        answer
    }

    fn known_as(&self, client: &str) -> SharedString {
        match name(client) {
            unnamed if unnamed.is_empty() => "Assistant".into(),
            client => client.into(),
        }
    }

    fn show(&mut self, ask: &Ask, request: &str, said: SharedString) {
        let request = name(request).into();
        self.card = Some(Card { client: self.known_as(&ask.client), request, said });
    }

    /// A call that has the project to itself.
    async fn in_turn(this: &WeakEntity<Self>, ask: &Ask, since: Era, cx: &mut AsyncApp) -> Answered<Value> {
        if !matches!(ask.tool.as_str(), "get_project" | "get_captions") {
            let mut waited = Duration::ZERO;
            loop {
                let look = this.update(cx, |link, cx| {
                    link.still(since, &ask.tool).map(|()| link.pressed || cx.has_active_drag())
                });
                let dragging = look.map_err(closing)??;
                if !dragging {
                    break;
                }
                if waited >= DRAGGING || ask.is_over() {
                    return refuse("busy", "The person is moving something in Gume. Try again in a moment.");
                }
                cx.background_executor().timer(LOOK).await;
                waited += LOOK;
            }
        }
        if ask.is_over() {
            return refuse("busy", "There was no time left for this call. Nothing was done.");
        }
        if ask.tool == "make_captions" {
            return this.update(cx, |link, cx| link.job(ask, cx)).map_err(closing)?;
        }
        let errand = this.update(cx, |link, cx| {
            link.still(since, &ask.tool)?;
            link.assistant.prepare(link.project.read(cx), &ask.tool, ask.arguments.clone())
        });
        let errand = errand.map_err(closing)??;
        let outcome = cx.background_spawn(async move { errand.run() }).await;
        let done = this.update(cx, |link, cx| {
            link.still(since, &ask.tool)?;
            let assistant = &mut link.assistant;
            link.project.update(cx, |project, cx| assistant.settle(project, outcome, cx))
        });
        done.map_err(closing)?
    }

    /// Starts, follows or stops captions and exports.
    fn job(&mut self, ask: &Ask, cx: &mut Context<Self>) -> Answered<Value> {
        let (this, arguments) = (cx.weak_entity(), ask.arguments.clone());
        let assistant = &mut self.assistant;
        match ask.tool.as_str() {
            "check_job" => assistant.check_job(self.project.read(cx), arguments),
            "cancel_job" => assistant.cancel_job(arguments),
            "export_video" => self.project.update(cx, |project, cx| {
                let report = |path: PathBuf| -> Report<Result<(), String>> {
                    Box::new(move |_, done, cx| {
                        let _ = this.update(cx, |link, cx| {
                            link.assistant.exported(&path, done);
                            cx.notify();
                        });
                    })
                };
                assistant.export_video(project, arguments, report, cx)
            }),
            _ => self.project.update(cx, |project, cx| {
                assistant.make_captions(
                    project,
                    arguments,
                    |wanted| {
                        Box::new(move |project, heard, cx| {
                            let placed = this.update(cx, |link, cx| link.heard(project, wanted, heard, cx));
                            if let Ok(Some(state)) = placed {
                                project.restore(state, cx);
                            }
                        })
                    },
                    cx,
                )
            }),
        }
    }

    /// Captions came, or didn't: puts them in the project.
    fn heard(
        &mut self,
        project: &mut Project,
        wanted: Wanted,
        heard: Option<Result<Vec<Cue>, String>>,
        cx: &mut Context<Self>,
    ) -> Option<EditState> {
        let (end, state) = self.assistant.heard(project, wanted, heard);
        let said = match &end {
            Ok(answer) => text(answer, "changed"),
            Err(_) => "No captions were made".into(),
        };
        if let Some(card) = &mut self.card {
            card.said = said;
        }
        cx.notify();
        state
    }
}
