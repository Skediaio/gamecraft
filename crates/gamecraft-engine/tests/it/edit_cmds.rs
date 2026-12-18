//! `edit.undo` and `edit.redo`: the history of the document as commands (AGENTS.md rule 1),
//! so the window, the command line, the control channel and MCP dispatch them by id, and the
//! answer says what went and what is left.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::{example, refuse, undo_depth};
use gamecraft_engine::{MAX_EDIT_STEPS, Right, Scope, Session, UNDO_LIMIT};
use serde_json::{Value, json};

/// Three changes of the example world: an entity added, the rain set, the crate removed.
fn with_history() -> Session {
    let mut s = example();
    change(&mut s);
    s
}

fn change(s: &mut Session) {
    s.run(
        "entity.add",
        &json!({"name": "Tower", "position": [3.0, 0.0, -2.0]}),
    )
    .unwrap();
    s.run("environment.set", &json!({"rain": 0.5})).unwrap();
    s.run("entity.remove", &json!({"id": "Crate"})).unwrap();
}

/// The state hash a fresh run of the document ends on after a second: what a replay of the
/// same world must give again.
fn hash_of_a_run(s: &mut Session) -> Value {
    s.run("sim.start", &Value::Null).unwrap();
    let stepped = s.run("sim.step", &json!({"ticks": 60})).unwrap();
    s.run("sim.stop", &Value::Null).unwrap();
    stepped["hash"].clone()
}

#[test]
fn undo_then_redo_returns_the_same_state_hash() {
    let mut s = example();
    s.run(
        "entity.add",
        &json!({"name": "Tower", "position": [3.0, 0.0, -2.0]}),
    )
    .unwrap();
    s.run("environment.set", &json!({"rain": 0.5})).unwrap();
    let two = s.document().clone();
    s.run("entity.remove", &json!({"id": "Crate"})).unwrap();
    let after = s.document().clone();
    let hash = hash_of_a_run(&mut s);
    let r = s.run("edit.undo", &Value::Null).unwrap();
    assert_eq!(r["steps"], 1, "{r}");
    assert_eq!(*s.document(), two, "the document before the last change");
    let r = s.run("edit.redo", &Value::Null).unwrap();
    assert_eq!(r["steps"], 1, "{r}");
    assert_eq!(*s.document(), after, "the document after them, exactly");
    assert_eq!(hash_of_a_run(&mut s), hash, "the same state hash");
    // Two steps at once, both ways.
    s.run(
        "entity.add",
        &json!({"name": "Wall", "position": [0.0, 0.0, 9.0]}),
    )
    .unwrap();
    let end = s.document().clone();
    let hash = hash_of_a_run(&mut s);
    let r = s.run("edit.undo", &json!({"steps": 2})).unwrap();
    assert_eq!(r["steps"], 2, "{r}");
    assert_eq!(*s.document(), two);
    let r = s.run("edit.redo", &json!({"steps": 2})).unwrap();
    assert_eq!(r["steps"], 2, "{r}");
    assert_eq!(*s.document(), end);
    assert_eq!(hash_of_a_run(&mut s), hash, "the same state hash again");
    // The whole history back and again: the document the session started from, then the end.
    let start = example().document().clone();
    let hash = hash_of_a_run(&mut s);
    s.run("edit.undo", &json!({"steps": 4})).unwrap();
    assert_eq!(*s.document(), start);
    let r = s.run("edit.redo", &json!({"steps": 4})).unwrap();
    assert_eq!(r["steps"], 4, "{r}");
    assert_eq!(hash_of_a_run(&mut s), hash, "and once more");
    // The session's own methods give the same steps one at a time.
    assert_eq!(undo_depth(&s), 4);
}

#[test]
fn the_answer_says_what_went_and_what_is_left() {
    let mut s = with_history();
    let r = s.run("edit.undo", &Value::Null).unwrap();
    assert_eq!(
        r,
        json!({
            "steps": 1,
            "changes": ["entity.remove"],
            "can_undo": true,
            "can_redo": true,
            "undo_left": 2,
            "redo_left": 1,
        })
    );
    let r = s.run("edit.undo", &json!({"steps": 2})).unwrap();
    assert_eq!(
        r,
        json!({
            "steps": 2,
            "changes": ["environment.set", "entity.add"],
            "can_undo": false,
            "can_redo": true,
            "undo_left": 0,
            "redo_left": 3,
        })
    );
    let error = s.run("edit.undo", &Value::Null).unwrap_err().to_string();
    assert!(
        error.starts_with("edit.undo: ") && error.contains("nothing to undo"),
        "{error}"
    );
    let r = s.run("edit.redo", &json!({"steps": 3})).unwrap();
    assert_eq!(
        r,
        json!({
            "steps": 3,
            "changes": ["entity.add", "environment.set", "entity.remove"],
            "can_undo": true,
            "can_redo": false,
            "undo_left": 3,
            "redo_left": 0,
        })
    );
    let error = s.run("edit.redo", &Value::Null).unwrap_err().to_string();
    assert!(
        error.starts_with("edit.redo: ") && error.contains("nothing to redo"),
        "{error}"
    );
    // A null is the default: one step.
    let r = s.run("edit.undo", &json!({"steps": null})).unwrap();
    assert_eq!(r["steps"], 1, "{r}");
}

#[test]
fn a_transaction_is_one_step_named_by_all_of_its_commands() {
    let mut s = example();
    let start = s.document().clone();
    s.transaction(|inside| {
        inside.run(
            "entity.add",
            &json!({"name": "A", "position": [1.0, 0.0, 1.0]}),
        )?;
        inside.run(
            "entity.add",
            &json!({"name": "B", "position": [2.0, 0.0, 2.0]}),
        )?;
        inside.run("world.inspect", &Value::Null)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(undo_depth(&s), 1, "one step for the whole transaction");
    let r = s.run("edit.undo", &Value::Null).unwrap();
    assert_eq!(r["steps"], 1, "{r}");
    assert_eq!(r["changes"], json!(["entity.add", "entity.add"]), "{r}");
    assert_eq!(*s.document(), start);
    let r = s.run("edit.redo", &Value::Null).unwrap();
    assert_eq!(r["changes"], json!(["entity.add", "entity.add"]), "{r}");
    // A kept run is one step too, named by the command that kept it: the Scout walked, so
    // the running world is not the document.
    s.run("sim.start", &Value::Null).unwrap();
    s.run("sim.input", &json!({"entity": "Scout", "forward": 1.0}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert!(!s.can_redo() && s.undo_left() == 1);
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert_eq!(s.undo_left(), 2, "the kept run is one step");
    let r = s.run("edit.undo", &Value::Null).unwrap();
    assert_eq!(r["changes"], json!(["sim.stop"]), "{r}");
}

#[test]
fn steps_beyond_the_history_is_an_error_naming_steps_and_the_nearest_value() {
    let mut s = with_history();
    refuse(
        &mut s,
        "edit.undo",
        json!({"steps": 4}),
        &[
            "`steps` is 4",
            "the history holds 3 changes to undo",
            "nearest valid value is 3",
        ],
    );
    // At most the cap, whatever the history holds.
    refuse(
        &mut s,
        "edit.undo",
        json!({"steps": MAX_EDIT_STEPS + 1}),
        &["`steps`", "at most 100 changes go in one command"],
    );
    let r = s.run("edit.undo", &json!({"steps": 3})).unwrap();
    assert_eq!(
        (r["steps"].clone(), r["redo_left"].clone()),
        (json!(3), json!(3))
    );
    refuse(
        &mut s,
        "edit.redo",
        json!({"steps": 4}),
        &[
            "`steps` is 4",
            "the history holds 3 changes to do again",
            "nearest valid value is 3",
        ],
    );
    let r = s.run("edit.redo", &json!({"steps": 2})).unwrap();
    assert_eq!(
        (
            r["steps"].clone(),
            r["undo_left"].clone(),
            r["redo_left"].clone()
        ),
        (json!(2), json!(2), json!(1))
    );
    // Nothing to go back to: the history's own error, whatever `steps` says.
    s.run("edit.undo", &json!({"steps": 2})).unwrap();
    let error = s
        .run("edit.undo", &json!({"steps": 2}))
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with("edit.undo: ") && error.contains("nothing to undo"),
        "{error}"
    );
}

#[test]
fn bad_steps_name_the_parameter() {
    let mut s = with_history();
    // Another type than an integer is the spec's refusal; an integer out of range the
    // command's own. Both are bad parameters and name `steps`.
    for (params, needle) in [
        (
            json!({"steps": "1"}),
            "`steps` must be integer, got the string \"1\"",
        ),
        (
            json!({"steps": 1.5}),
            "`steps` must be integer, got the number 1.5",
        ),
        (
            json!({"steps": [1]}),
            "`steps` must be integer, got an array of 1 elements",
        ),
        (
            json!({"steps": true}),
            "`steps` must be integer, got a boolean",
        ),
        (
            json!({"steps": 1e300}),
            "`steps` must be integer, got the number 1e+300",
        ),
        (
            json!({"steps": 0}),
            "`steps` must be a whole number from 1 to 100, got the number 0",
        ),
        (
            json!({"steps": -1}),
            "`steps` must be a whole number from 1 to 100, got the number -1",
        ),
    ] {
        refuse(
            &mut s,
            "edit.undo",
            params,
            &["edit.undo: bad parameters: ", needle],
        );
    }
    // More than one command takes, and an unknown parameter.
    refuse(
        &mut s,
        "edit.redo",
        json!({"steps": u64::MAX}),
        &["edit.redo: bad parameters: `steps` is 18446744073709551615; at most 100"],
    );
    refuse(
        &mut s,
        "edit.undo",
        json!({"step": 1}),
        &["unknown parameter `step`", "did you mean `steps`"],
    );
    assert_eq!(undo_depth(&s), 3, "nothing changed");
}

#[test]
fn refused_while_playing_and_inside_a_transaction() {
    let mut s = with_history();
    s.run("sim.start", &Value::Null).unwrap();
    let e = refuse(
        &mut s,
        "edit.undo",
        json!({}),
        &["simulation runs", "no history", "sim.stop"],
    );
    assert!(e.to_string().starts_with("edit.undo: the document"), "{e}");
    refuse(
        &mut s,
        "edit.redo",
        json!({"steps": 2}),
        &["simulation runs", "sim.stop"],
    );
    s.run("sim.stop", &Value::Null).unwrap();
    s.run("edit.undo", &Value::Null).unwrap();
    let inside = s
        .transaction(|inside| {
            inside.run("edit.undo", &Value::Null)?;
            Ok(())
        })
        .unwrap_err()
        .to_string();
    assert!(
        inside.starts_with("edit.undo: ") && inside.contains("transaction"),
        "{inside}"
    );
    assert!(s.can_redo(), "the refusal changed nothing");
}

#[test]
fn the_whole_history_goes_in_one_command_up_to_the_cap() {
    let mut s = example();
    for i in 0..(UNDO_LIMIT + 30) {
        s.run("world.set", &json!({"seed": i + 100})).unwrap();
    }
    assert_eq!(undo_depth(&s), UNDO_LIMIT);
    assert_eq!(MAX_EDIT_STEPS, UNDO_LIMIT as u64);
    let r = s
        .run("edit.undo", &json!({"steps": MAX_EDIT_STEPS}))
        .unwrap();
    assert_eq!(r["steps"], UNDO_LIMIT, "{r}");
    assert_eq!(r["undo_left"], 0, "{r}");
    assert_eq!(r["changes"].as_array().unwrap().len(), UNDO_LIMIT);
    assert!(!s.can_undo() && s.can_redo());
    let r = s
        .run("edit.redo", &json!({"steps": MAX_EDIT_STEPS}))
        .unwrap();
    assert_eq!(r["redo_left"], 0, "{r}");
    assert_eq!(undo_depth(&s), UNDO_LIMIT);
}

#[test]
fn the_specs_say_what_the_commands_do() {
    let mut s = example();
    for (name, label, other) in [
        ("edit.undo", "Undo", "edit.redo"),
        ("edit.redo", "Redo", "edit.undo"),
    ] {
        let spec = s
            .spec(name)
            .unwrap_or_else(|| panic!("{name} is not a command"));
        // The hunt walks `specs()` with hostile parameters for each of them.
        assert!(
            s.specs().iter().any(|spec| spec.name == name),
            "{name} is not in the registry the panic hunt walks"
        );
        assert_eq!(spec.label, label);
        assert_eq!(spec.scope, Scope::Play);
        assert!(!spec.undoable, "{name} is no undo step of its own");
        assert_eq!(spec.right(), Right::Host, "{name}: the host's alone");
        assert_eq!(
            spec.result,
            "{steps, changes: [command], can_undo, can_redo, undo_left, redo_left}"
        );
        let steps = spec
            .param("steps")
            .unwrap_or_else(|| panic!("{name} has no steps"));
        assert_eq!(steps.default, Some(json!(1)));
        assert!(spec.summary.contains(other), "{name}: {}", spec.summary);
        assert!(
            spec.summary.contains("sim.stop") && spec.summary.contains("running world"),
            "{name}: {}",
            spec.summary
        );
        // The nearest id is found from a misspelling.
        let error = s.run("edit.undoo", &Value::Null).unwrap_err().to_string();
        assert!(error.contains("did you mean `edit.undo`?"), "{error}");
    }
    // Never recorded in the journal of a run: it cannot run while one does.
    assert!(!gamecraft_engine::journal::records(
        "edit.undo",
        Scope::Play
    ));
    assert!(!gamecraft_engine::journal::records(
        "edit.redo",
        Scope::Play
    ));
}
