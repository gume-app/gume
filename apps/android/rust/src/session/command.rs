//! Reading commands, and saying what is wrong with them.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// Why a command did nothing: a code the app translates, and English.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub code: &'static str,
    pub text: String,
}

impl Problem {
    pub fn to_json(&self) -> Value {
        json!({ "error": self.text, "code": self.code })
    }
}

pub(super) fn problem(code: &'static str, text: impl Into<String>) -> Problem {
    Problem { code, text: text.into() }
}

fn bad(text: impl Into<String>) -> Problem {
    problem("bad_command", text)
}

pub(super) fn unknown(what: &str, value: &str) -> Problem {
    bad(format!("there is no {what} called {value:?}"))
}

/// A command's `result`, null for none.
pub(super) type Answer = Result<Value, Problem>;
/// The same from a group of commands: `None` when it isn't one of them.
pub(super) type Handled = Result<Option<Value>, Problem>;

/// Past this no number means anything; as an f32 it could turn infinite,
/// and leave a project that can't be opened again.
const LARGEST: f64 = 1e9;
/// Latest moment of a timeline: eleven days.
const LAST_MOMENT: f64 = 1e6;

pub(super) struct Command(Value);

impl Command {
    pub fn parse(json: &str) -> Result<Self, Problem> {
        let value: Value = serde_json::from_str(json).map_err(|error| bad(error.to_string()))?;
        if !value.is_object() {
            return Err(bad("a command is an object"));
        }
        if !sensible(&value) {
            return Err(bad("a number is too large"));
        }
        Ok(Self(value))
    }

    pub fn op(&self) -> &str {
        self.0["op"].as_str().unwrap_or_default()
    }

    /// A field that is there and not null.
    fn field(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|value| !value.is_null())
    }

    pub fn has(&self, name: &str) -> bool {
        self.field(name).is_some()
    }

    pub fn value(&self, name: &str) -> Result<&Value, Problem> {
        self.field(name).ok_or_else(|| bad(format!("{} needs {name:?}", self.op())))
    }

    pub fn number(&self, name: &str) -> Result<f64, Problem> {
        self.value(name)?.as_f64().ok_or_else(|| bad(format!("{name:?} must be a number")))
    }

    pub fn number_or(&self, name: &str, default: f64) -> Result<f64, Problem> {
        if self.has(name) { self.number(name) } else { Ok(default) }
    }

    /// A moment of the timeline, in seconds.
    pub fn time(&self, name: &str) -> Result<f64, Problem> {
        Ok(self.number(name)?.clamp(0.0, LAST_MOMENT))
    }

    pub fn id(&self, name: &str) -> Result<u64, Problem> {
        self.value(name)?.as_u64().ok_or_else(|| bad(format!("{name:?} must be an id")))
    }

    pub fn text(&self, name: &str) -> Result<&str, Problem> {
        self.value(name)?.as_str().ok_or_else(|| bad(format!("{name:?} must be text")))
    }

    pub fn optional_text(&self, name: &str) -> Result<Option<&str>, Problem> {
        self.has(name).then(|| self.text(name)).transpose()
    }

    /// False when it isn't there.
    pub fn flag(&self, name: &str) -> bool {
        self.0[name].as_bool().unwrap_or(false)
    }

    pub fn switch(&self, name: &str) -> Result<bool, Problem> {
        self.value(name)?.as_bool().ok_or_else(|| bad(format!("{name:?} must be true or false")))
    }

    /// Anything the engine can read, whole.
    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Result<T, Problem> {
        read(self.value(name)?.clone())
    }

    /// `current` with the fields given in `name` changed.
    pub fn merged<T: Serialize + DeserializeOwned>(&self, name: &str, current: &T) -> Result<T, Problem> {
        let mut value = serde_json::to_value(current).map_err(|error| bad(error.to_string()))?;
        // Looks leave this one out when there is none: it can be given all the same.
        if name == "look" && let Some(fields) = value.as_object_mut() {
            fields.entry("cutout").or_insert(Value::Null);
        }
        merge(&mut value, self.value(name)?)?;
        read(value)
    }

    /// One of `all`, by the name the engine has for it in code.
    pub fn choice<T: std::fmt::Debug + Copy>(&self, name: &str, all: &[T]) -> Result<T, Problem> {
        pick(name, self.text(name)?, all)
    }

    pub fn choice_or<T: std::fmt::Debug + Copy>(&self, name: &str, all: &[T], default: T) -> Result<T, Problem> {
        if self.has(name) { self.choice(name, all) } else { Ok(default) }
    }
}

pub(super) fn pick<T: std::fmt::Debug + Copy>(what: &str, wanted: &str, all: &[T]) -> Result<T, Problem> {
    all.iter().copied().find(|value| named(value) == wanted).ok_or_else(|| unknown(what, wanted))
}

/// What the app calls an enum's value.
pub(super) fn named(value: &impl std::fmt::Debug) -> String {
    format!("{value:?}")
}

pub(super) fn read<T: DeserializeOwned>(value: Value) -> Result<T, Problem> {
    serde_json::from_value(value).map_err(|error| bad(error.to_string()))
}

fn sensible(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.as_f64().is_some_and(|number| number.abs() <= LARGEST),
        Value::Array(values) => values.iter().all(sensible),
        Value::Object(fields) => fields.values().all(sensible),
        _ => true,
    }
}

/// Writes a partial object over a whole one. A name that isn't there is a
/// mistake: serde would let it pass without a word.
fn merge(current: &mut Value, patch: &Value) -> Result<(), Problem> {
    let (Value::Object(current), Value::Object(patch)) = (&mut *current, patch) else {
        *current = patch.clone();
        return Ok(());
    };
    for (name, value) in patch {
        let Some(there) = current.get_mut(name) else {
            return Err(bad(format!("there is no field {name:?}")));
        };
        if there.is_null() && value.is_object() {
            *there = first(name);
        }
        merge(there, value)?;
    }
    Ok(())
}

/// What an optional part is before anything was said about it.
fn first(name: &str) -> Value {
    use editor::animation::{Animation, AnimationKind, DEFAULT_ANIMATION, DEFAULT_LOOP, LoopKind};
    use editor::look::{ChromaKey, Filter, FilterKind, KeyColor};
    let value = match name {
        "key" => serde_json::to_value(ChromaKey { color: KeyColor::Green, strength: 0.5 }),
        "filter" => serde_json::to_value(Filter { kind: FilterKind::Vivid, strength: 1.0 }),
        "mask" => serde_json::to_value(editor::mask::Mask::default()),
        "cutout" => serde_json::to_value(editor::cutout::Cutout::default()),
        "enter" | "exit" => {
            serde_json::to_value(Animation { kind: AnimationKind::Fade, duration: DEFAULT_ANIMATION })
        }
        "repeat" => serde_json::to_value(Animation { kind: LoopKind::Pulse, duration: DEFAULT_LOOP }),
        _ => Ok(Value::Object(Map::new())),
    };
    value.unwrap_or_default()
}
