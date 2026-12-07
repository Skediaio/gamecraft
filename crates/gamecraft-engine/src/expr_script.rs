//! Statement evaluation behind the expression facade. An evaluation can queue commands
//! against its read-only snapshot. Only the session may commit those commands.

use super::{
    Host, MAX_EXPR_ITEMS, MAX_EXPR_OPERATIONS, at_position, event_scope, pure_engine, runtime,
    scan_inner, syntax, with_host,
};
use crate::session::Session;
use gamecraft_world::limits::{MAX_EXPR_CHARS, MAX_TRIGGER_STEPS};
use gamecraft_world::{EntityId, Step};
use rhai::{Array, Dynamic, Engine, EvalAltResult, INT, ImmutableString, Map};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The greatest nesting allowed in the parameters emitted by a script.
const MAX_PARAM_DEPTH: usize = 16;
/// Parameter nodes across one emitted command, including arrays and objects.
const MAX_PARAM_NODES: usize = 1024;
/// Bytes of string data across one emitted command, including object keys.
const MAX_PARAM_BYTES: usize = 8192;

#[derive(Debug)]
pub(crate) enum ScriptError {
    Budget(String),
    Runtime(String),
}

fn engine() -> Engine {
    let mut engine = pure_engine(true);
    engine.set_max_variables(MAX_EXPR_ITEMS);
    engine.set_strict_variables(true);
    engine.register_iterator::<std::ops::Range<INT>>();
    engine.register_iterator::<std::ops::RangeInclusive<INT>>();
    engine.register_iterator::<Array>();
    engine
}

fn script_text(source: &str) -> Result<String, String> {
    if source.trim().is_empty() {
        return Err("write a script (line 1)".to_string());
    }
    if source.chars().count() > MAX_EXPR_CHARS {
        return Err(format!(
            "a script holds at most {MAX_EXPR_CHARS} characters (line 1)"
        ));
    }
    scan_inner(source, true)
        .map(|scanned| scanned.text)
        .map_err(|fault| fault.sentence())
}

pub(crate) fn check_script(source: &str) -> Result<(), String> {
    let mut scope = event_scope(None, None);
    scope.push_constant_dynamic("event", Dynamic::UNIT);
    engine()
        .compile_with_scope(&scope, script_text(source)?)
        .map(|_| ())
        .map_err(|error| {
            let sentence = syntax(&error);
            if error.1.line().is_none() {
                format!("{sentence} (line {})", source.lines().count().max(1))
            } else {
                sentence
            }
        })
}

/// Converts trusted event data into the script's observable event object.
fn event_value(value: Value) -> Dynamic {
    match value {
        Value::Null => Dynamic::UNIT,
        Value::Bool(v) => v.into(),
        Value::Number(v) => match v.as_i64() {
            Some(v) => Dynamic::from_int(v),
            None => Dynamic::from_float(v.as_f64().unwrap_or_default()),
        },
        Value::String(v) => v.into(),
        Value::Array(values) => Dynamic::from_array(values.into_iter().map(event_value).collect()),
        Value::Object(values) => Dynamic::from_map(
            values
                .into_iter()
                .map(|(key, value)| (key.into(), event_value(value)))
                .collect(),
        ),
    }
}

/// Sizes paid by a single command's JSON parameters during conversion.
struct ParameterSize {
    nodes: usize,
    bytes: usize,
}

impl ParameterSize {
    fn read_key(&mut self, key: &str) -> Result<(), Box<EvalAltResult>> {
        self.bytes = self.bytes.saturating_add(key.len());
        if self.bytes > MAX_PARAM_BYTES {
            return Err(runtime(format!(
                "one emitted command holds at most {MAX_PARAM_BYTES} bytes of parameter text"
            )));
        }
        Ok(())
    }

    fn object(&mut self, map: &Map, depth: usize) -> Result<Value, Box<EvalAltResult>> {
        let mut out = serde_json::Map::new();
        for (key, value) in map {
            self.read_key(key.as_str())?;
            out.insert(key.to_string(), self.value(value, depth + 1)?);
        }
        Ok(Value::Object(out))
    }

    fn value(&mut self, value: &Dynamic, depth: usize) -> Result<Value, Box<EvalAltResult>> {
        self.nodes = self.nodes.saturating_add(1);
        if depth > MAX_PARAM_DEPTH || self.nodes > MAX_PARAM_NODES {
            return Err(runtime(format!(
                "command parameters nest at most {MAX_PARAM_DEPTH} levels and hold at most                  {MAX_PARAM_NODES} values"
            )));
        }
        if value.is_unit() {
            return Ok(Value::Null);
        }
        if let Ok(value) = value.as_bool() {
            return Ok(Value::Bool(value));
        }
        if let Ok(value) = value.as_int() {
            return Ok(Value::from(value));
        }
        if let Ok(value) = value.as_float() {
            return serde_json::Number::from_f64(value)
                .map(Value::Number)
                .ok_or_else(|| runtime("command parameters must be finite numbers".to_string()));
        }
        if let Some(value) = value.read_lock::<ImmutableString>() {
            self.read_key(value.as_str())?;
            return Ok(Value::String(value.to_string()));
        }
        if let Some(value) = value.read_lock::<Array>() {
            return value
                .iter()
                .map(|child| self.value(child, depth + 1))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array);
        }
        if let Some(value) = value.read_lock::<Map>() {
            return self.object(&value, depth);
        }
        Err(runtime(
            "command parameters must be JSON values".to_string(),
        ))
    }
}

/// What one run of a script came to: the operations it paid, whether it asked for a turn
/// (`request_turn()`, counted only when it ran whole) and its queued commands or its error.
pub(crate) struct ScriptRun {
    pub(crate) spent: u64,
    /// `request_turn()` was called; the caller makes it a move only when the commands ran.
    pub(crate) asked_turn: bool,
    pub(crate) result: Result<Vec<Step>, ScriptError>,
}

impl ScriptRun {
    fn failed(spent: u64, error: ScriptError) -> ScriptRun {
        ScriptRun {
            spent,
            asked_turn: false,
            result: Err(error),
        }
    }
}

/// Runs one script against the world as it is now, returning paid operations even on failure.
/// The caller keeps the budget across all events in a tick and applies emitted commands.
pub(crate) fn evaluate_script(
    session: &Session,
    source: &str,
    event: Value,
    who: Option<EntityId>,
    target: Option<EntityId>,
    remaining: u64,
) -> ScriptRun {
    if remaining == 0 {
        return ScriptRun::failed(
            0,
            ScriptError::Budget("the operation budget for this tick is spent".to_string()),
        );
    }

    let text = match script_text(source) {
        Ok(text) => text,
        Err(error) => return ScriptRun::failed(0, ScriptError::Runtime(error)),
    };
    let limit = remaining.min(MAX_EXPR_OPERATIONS);
    let used = Arc::new(AtomicU64::new(0));
    let operations = Arc::clone(&used);
    let queued = Arc::new(Mutex::new(Vec::new()));
    let output = Arc::clone(&queued);
    let host = Arc::new(Mutex::new(Host::of(session)));
    let mut engine = with_host(engine(), &host);
    engine.set_max_operations(limit);
    engine.on_progress(move |count| {
        operations.store(count, Ordering::Relaxed);
        None
    });
    engine.register_fn(
        "emit",
        move |command: ImmutableString, params: Map| -> Result<(), Box<EvalAltResult>> {
            let mut queue = output
                .lock()
                .map_err(|_| runtime("the command queue is unavailable".to_string()))?;
            if queue.len() >= MAX_TRIGGER_STEPS {
                return Err(runtime(format!(
                    "a script may emit at most {MAX_TRIGGER_STEPS} commands"
                )));
            }
            let mut size = ParameterSize { nodes: 0, bytes: 0 };
            size.read_key(command.as_str())?;
            queue.push(Step {
                command: command.to_string(),
                params: size.object(&params, 0)?,
            });
            Ok(())
        },
    );
    // `request_turn()`: in a world that steps on its input the script asks for the next turn,
    // which the next step gives once its commands ran whole (`docs/design/turns.md`). A script
    // that fails asks nothing: its commands are not applied either.
    let asked = Arc::new(AtomicBool::new(false));
    let ask = Arc::clone(&asked);
    engine.register_fn("request_turn", move || {
        ask.store(true, Ordering::Relaxed);
    });
    let mut scope = event_scope(who, target);
    scope.push_constant_dynamic("event", event_value(event));
    let result = engine.run_with_scope(&mut scope, &text);
    let spent = used.load(Ordering::Relaxed);
    let asked_turn = asked.load(Ordering::Relaxed);
    let result = match result {
        Ok(()) => queued
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .map_err(|_| ScriptError::Runtime("the command queue is unavailable".to_string())),
        Err(error) => match *error {
            EvalAltResult::ErrorTooManyOperations(place) => {
                let message = if remaining < MAX_EXPR_OPERATIONS {
                    format!("the script needs more than the {limit} operations left this tick")
                } else {
                    format!(
                        "the script needs more than {limit} operations, the limit of one script"
                    )
                };
                Err(ScriptError::Budget(at_position(message, place)))
            }
            EvalAltResult::ErrorParsing(ref parsed, place) => Err(ScriptError::Runtime(
                at_position(format!("syntax error: {parsed}"), place),
            )),
            _ => Err(ScriptError::Runtime(at_position(
                error.to_string().replace('\n', " "),
                error.position(),
            ))),
        },
    };
    ScriptRun {
        spent,
        asked_turn: asked_turn && result.is_ok(),
        result,
    }
}
