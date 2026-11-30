//! The two examples of the design of expressions (`docs/design/scenarios.md`, *Expressions*)
//! through the built binary: a trigger whose `if` is an expression over the hit's target, a
//! variable set from an expression, `expr.check` from the command line, and `trigger.add`
//! refusing an expression that does not parse. The examples without expressions keep their
//! hashes (the other tests of this directory pin them).

// Test code: clippy.toml allows these inside #[test] functions only.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};

/// A flat range: a shooter (a rifle without spread) at the origin facing north, and a target
/// 40 m north (tag `enemy`, 15 of 150 health), with a variable.
const BUILD: &str = r#"[
    {"command": "terrain.set", "params": {"kind": "flat", "size_m": 256, "cell_m": 4}},
    {"command": "environment.set", "params": {"wind_speed_mps": 0}},
    {"command": "entity.add", "params": {"name": "Shooter", "at": [0, 0], "components": [
        {"type": "character"},
        {"type": "launcher", "dispersion_mrad": 0, "rate_s": 0.5, "damage_per_joule": 0.002},
        {"type": "tags", "tags": ["team:blue"]}]}},
    {"command": "entity.add", "params": {"name": "Target", "at": [0, -40], "components": [
        {"type": "character"}, {"type": "health", "max": 150, "current": 15},
        {"type": "tags", "tags": ["enemy"]}]}},
    {"command": "var.set", "params": {"name": "limit", "value": 20}}
]"#;

/// The two examples of the design, verbatim, then the shot.
const DIRECT: &str = r#"[
    {"command": "trigger.add", "params": {
        "id": "warn-when-badly-hit", "when": {"event": "hit"},
        "if": {"expr": "health($target) > 0 && health($target) <= 20"},
        "do": [
            {"command": "message.show", "params": {"to": "$target", "text": "You are badly hit"}},
            {"command": "var.set", "params": {"name": "last_loss", "value": {"expr": "max(0, 100 - health($target))"}}}
        ]}},
    {"command": "expr.check", "params": {"source": "health($target) > 0 && health($target) <= 20"}},
    {"command": "sim.step", "params": {"ticks": 30}},
    {"command": "sim.fire", "params": {"entity": "Shooter", "yaw_deg": 0}},
    {"command": "sim.step", "params": {"ticks": 30}}
]"#;

/// The same play without the triggers: the state hash differs by the variable the rule set.
const PLAIN: &str = r#"[
    {"command": "sim.step", "params": {"ticks": 30}},
    {"command": "sim.fire", "params": {"entity": "Shooter", "yaw_deg": 0}},
    {"command": "sim.step", "params": {"ticks": 30}}
]"#;

fn text(path: &std::path::Path) -> String {
    path.display().to_string()
}

/// Runs the binary and parses its one JSON answer; it must exit with code 0.
fn json_of(args: &[&str]) -> Value {
    let ran = run(args);
    assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
    serde_json::from_str(&ran.out)
        .unwrap_or_else(|e| panic!("{args:?}: not JSON: {e}: {}", ran.out))
}

fn character<'a>(state: &'a Value, name: &str) -> &'a Value {
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no character {name} in {state}"))
}

/// Builds the range, plays `script` on it: the final state.
fn played(script: &str, tag: &str) -> Value {
    let temp = Temp::new(tag);
    let build = temp.write("build.json", BUILD);
    let world = temp.path("world.gamecraft");
    let ran = run(&[
        "run",
        "--new",
        r#"{"name": "Range", "seed": 3}"#,
        "--script",
        &text(&build),
        "--out",
        &text(&world),
    ]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let script = temp.write("direct.json", script);
    json_of(&[
        "play",
        &text(&world),
        "--script",
        &text(&script),
        "--seconds",
        "0",
    ])
}

#[test]
fn the_two_examples_of_the_design_run_from_the_command_line() {
    let state = played(DIRECT, "expressions");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    let target = character(&state, "Target");
    let health = target["health"]["current"].as_f64().unwrap();
    assert!(health > 0.0 && health <= 20.0, "{health}");
    let messages = state["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1, "{state}");
    assert_eq!(messages[0]["text"], json!("You are badly hit"));
    assert_eq!(messages[0]["to"], json!(target["id"]));
    // The rule's variable is in the state hash: the same shot without the rule gives another.
    let plain = played(PLAIN, "expressions-plain");
    assert_ne!(state["hash"], plain["hash"]);
    assert_eq!(
        character(&plain, "Target")["health"],
        target["health"],
        "the rule changes nothing but the messages and the variable"
    );
    assert_eq!(plain["messages"], json!([]));
    // A second run of the same arguments prints the same hash.
    let again = played(DIRECT, "expressions-again");
    assert_eq!(again["hash"], state["hash"]);
}

#[test]
fn expr_check_runs_from_the_command_line() {
    let good = json_of(&[
        "run",
        "--new",
        "{}",
        "--cmd",
        "expr.check",
        "--params",
        r#"{"source": "health($target) > 0 && max(0, 100 - health($target)) < variable(\"limit\")"}"#,
    ]);
    assert_eq!(
        good,
        json!({
            "ok": true,
            "functions": ["health", "max", "variable"],
            "names": ["$target", "limit"],
        })
    );
    let bad = json_of(&[
        "run",
        "--new",
        "{}",
        "--cmd",
        "expr.check",
        "--params",
        r#"{"source": "health($target) >\n  && 20"}"#,
    ]);
    assert_eq!(bad["ok"], json!(false));
    assert!(
        bad["error"]
            .as_str()
            .unwrap()
            .contains("(line 2, column 3)"),
        "{bad}"
    );
}

#[test]
fn trigger_add_refuses_an_expression_that_does_not_parse() {
    let temp = Temp::new("expressions-refused");
    let world = temp.path("world.gamecraft");
    let built = run(&[
        "run",
        "--new",
        r#"{"name": "Range", "seed": 3}"#,
        "--cmd",
        "terrain.set",
        "--params",
        r#"{"kind": "flat", "size_m": 256, "cell_m": 4}"#,
        "--out",
        &text(&world),
    ]);
    assert_eq!(built.code, 0, "{}{}", built.out, built.err);
    let ran = run(&[
        "run",
        &text(&world),
        "--cmd",
        "trigger.add",
        "--params",
        r#"{"id": "t", "when": {"event": "start"}, "if": {"expr": "1 +"}, "do": []}"#,
    ]);
    assert_eq!(ran.code, 1);
    let said = format!("{}{}", ran.out, ran.err);
    assert!(
        said.contains("`if.expr`: syntax error") && said.contains("(line 1, column 4)"),
        "{said}"
    );
    // The file is as it was: nothing was saved.
    let info = run(&["info", &text(&world)]);
    assert_eq!(info.code, 0, "{}", info.err);
    assert!(!info.out.contains("warn-when"), "{}", info.out);
}
