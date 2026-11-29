//! `expr.check`: whether the text of an expression of a trigger is one the engine can run,
//! and what it uses (`expr.rs`; `docs/design/scenarios.md`, *Expressions*). `trigger.add`
//! and `trigger.set` make the same check, so this is for correcting a rule before it is
//! added, or for one that came from a file.

use crate::error::CommandError;
use crate::expr::{self, FUNCTIONS};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::limits::MAX_EXPR_CHARS;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: check_spec,
    handler: Handler::Query(check),
}];

fn check_spec() -> CommandSpec {
    let functions: Vec<String> = FUNCTIONS
        .iter()
        .map(|(name, _)| format!("`{name}`"))
        .collect();
    spec(
        "expr.check",
        "Check Expression",
        &format!(
            "Checks the text of an expression of a trigger (its `if`, or a command parameter) \
             without running it: whether it parses and uses only what an expression has, and \
             which functions and names it uses. trigger.add and trigger.set make the same \
             check before a trigger is added. An expression is arithmetic on whole and real \
             numbers, comparisons, `&&`, `||` and `!`, `abs`, `sign`, `is_zero`, `is_odd` and \
             `is_even`, and: {}.",
            functions.join(", ")
        ),
        vec![param(
            "source",
            T::String,
            &format!(
                "The expression, at most {MAX_EXPR_CHARS} characters: `$who` and `$target` are \
                 the event's entities, `variable(\"name\")` a variable."
            ),
        )
        .required()],
        "{ok: true, functions: [names it calls], names: [$who, $target and the variables it \
         reads]} or {ok: false, error: a sentence with the line and the column}",
        json!({"source": "health($target) > 0 && max(0, 100 - health($target)) < variable(\"limit\")"}),
    )
    .query()
}

fn check(_session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let source = p.str("source")?.unwrap_or("");
    match expr::check(source) {
        Ok(checked) => Ok(checked.to_json()),
        Err(error) => Ok(json!({"ok": false, "error": error})),
    }
}
