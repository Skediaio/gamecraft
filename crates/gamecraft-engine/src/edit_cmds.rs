//! `edit.undo` and `edit.redo`: the history of the document as commands (AGENTS.md rule 1),
//! so the window, the command line, the control channel and MCP dispatch them by id as every
//! other action. The session keeps the history itself ([`Session::take_back`],
//! [`Session::do_again`]): whole documents, at most [`UNDO_LIMIT`] steps, each named by the
//! command that made it, which is what the answer tells.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, History, Registration, Session, UNDO_LIMIT};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use serde_json::{Value, json};

/// Most changes one `edit.undo` or `edit.redo` takes back or does again: the most steps the
/// history keeps, so the whole history goes in one command.
pub const MAX_EDIT_STEPS: u64 = UNDO_LIMIT as u64;

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: undo_spec,
        handler: Handler::Play(undo),
    },
    Registration {
        spec: redo_spec,
        handler: Handler::Play(redo),
    },
];

fn steps_param() -> crate::spec::ParamSpec {
    param(
        "steps",
        T::Integer,
        "Changes to take back, 1 to 100 (default 1), the last one first; more than the \
         history holds is an error that names the nearest valid value.",
    )
    .default(json!(1))
}

fn undo_spec() -> CommandSpec {
    spec(
        "edit.undo",
        "Undo",
        "Takes back the last `steps` changes of the document (default 1): the last one \
         first, each one command or a whole atomic batch. The answer names the commands that \
         made them (`changes`) and says how many changes are left to take back and to do \
         again. It is the history of the document only: while a simulation runs it is \
         refused, since a running world has no history (stop it with sim.stop first; the \
         window's game master takes back its own placing with commands while the world \
         plays), and it is refused inside a transaction; `edit.redo` does what it took back \
         again. An error when there is nothing to undo, or when `steps` is more than the \
         history holds.",
        vec![steps_param()],
        "{steps, changes: [command], can_undo, can_redo, undo_left, redo_left}",
        json!({}),
    )
    .play()
}

fn redo_spec() -> CommandSpec {
    spec(
        "edit.redo",
        "Redo",
        "Does again the last `steps` changes `edit.undo` took back (default 1), the first \
         one undone first. The answer names the commands that made them (`changes`) and says \
         how many changes are left to take back and to do again. It is the history of the \
         document only: while a simulation runs it is refused, since a running world has no \
         history (stop it with sim.stop first), and it is refused inside a transaction. An \
         error when there is nothing to redo, or when `steps` is more than can be done \
         again.",
        vec![
            param(
                "steps",
                T::Integer,
                "Changes to do again, 1 to 100 (default 1); more than were taken back is an \
             error that names the nearest valid value.",
            )
            .default(json!(1)),
        ],
        "{steps, changes: [command], can_undo, can_redo, undo_left, redo_left}",
        json!({}),
    )
    .play()
}

/// `steps`, 1 to [`MAX_EDIT_STEPS`]: 1 when left out or null.
fn steps(p: Params<'_>) -> Result<usize, CommandError> {
    let Some(given) = p.value("steps") else {
        return Ok(1);
    };
    let wrong = || {
        bad(format!(
            "`steps` must be a whole number from 1 to {MAX_EDIT_STEPS}, got {}",
            kind_of(given)
        ))
    };
    let Some(given) = given.as_u64().filter(|n| *n >= 1) else {
        return Err(wrong());
    };
    if given > MAX_EDIT_STEPS {
        return Err(bad(format!(
            "`steps` is {given}; at most {MAX_EDIT_STEPS} changes go in one command"
        )));
    }
    Ok(usize::try_from(given).unwrap_or(usize::MAX))
}

fn undo(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    // The state of the session first, then the parameter: as everywhere.
    session.check_history()?;
    let steps = steps(p)?;
    let history = session.take_back(steps)?;
    Ok(answer(&history, session))
}

fn redo(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    session.check_history()?;
    let steps = steps(p)?;
    let history = session.do_again(steps)?;
    Ok(answer(&history, session))
}

fn answer(history: &History, session: &Session) -> Value {
    json!({
        "steps": history.steps,
        "changes": history.changes,
        "can_undo": session.can_undo(),
        "can_redo": session.can_redo(),
        "undo_left": session.undo_left(),
        "redo_left": session.redo_left(),
    })
}
