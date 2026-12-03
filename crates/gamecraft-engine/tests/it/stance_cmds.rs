//! The stance, the adjustable stance height, the lean and the free look through commands
//! (`docs/design/stance.md`): what `sim.input` stores and refuses, what `sim.step` and
//! `sim.state` show, the stance `gm.order` orders and `gm.sight` looks from, and the journal
//! replaying it all to the same hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A flat field: a scout at the origin (facing north), an enemy 20 m north, and a guard with
/// a behaviour (team red) 5 m east.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 3));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["player"]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Enemy", "at": [0, -20], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100},
            {"type": "tags", "tags": ["team:blue"]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Guard", "at": [5, 0], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["team:red"]},
            {"type": "behaviour", "team": "red"}]}),
    );
    s
}

fn character<'a>(answer: &'a Value, name: &str) -> &'a Value {
    answer["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no character {name} in {answer}"))
}

fn playing_field() -> Session {
    let mut s = field();
    run(&mut s, "sim.start", json!({}));
    s
}

#[test]
fn stance_fields_are_stored_shown_and_stepped() {
    let mut s = playing_field();
    let stored = run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "stance": "crouch"}),
    );
    assert_eq!(stored["stance"], "crouch");
    assert_eq!(stored["stance_height"], 0.5, "the middle crouch");
    assert_eq!(stored["stance_adjust"], 0);
    assert_eq!(stored["lean"], 0.0);
    assert_eq!(stored["lean_adjust"], 0);
    assert_eq!(stored["head_yaw_deg"], 0.0);
    assert_eq!(stored["head_pitch_deg"], 0.0);
    let shown = run(&mut s, "sim.step", json!({"seconds": 0.5}));
    let scout = character(&shown, "Scout");
    assert_eq!(scout["stance"], "crouch");
    assert_eq!(scout["stance_height"], 0.5);
    assert_eq!(scout["lean"], 0.0);
    assert!((scout["eye"][1].as_f64().unwrap() - 0.55 * 1.65).abs() < 1e-9);
    // A lean and free look: the eye goes right, the head turns right (east).
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "lean": 1, "head_yaw_deg": -90}),
    );
    let shown = run(&mut s, "sim.step", json!({"seconds": 0.3}));
    let scout = character(&shown, "Scout");
    assert_eq!(scout["lean"], 1.0);
    assert_eq!(scout["head_yaw_deg"], -90.0);
    assert!((scout["eye"][0].as_f64().unwrap() - 0.35).abs() < 1e-9);
    assert_eq!(scout["position"][0], 0.0, "the feet stay");
    let state = run(&mut s, "sim.state", json!({}));
    let inputs: Vec<&Value> = state["inputs"].as_array().unwrap().iter().collect();
    let mine = inputs
        .iter()
        .find(|i| i["entity"] == character(&state, "Scout")["id"])
        .unwrap();
    assert_eq!(
        (
            mine["stance"].as_str().unwrap(),
            mine["lean"].as_f64().unwrap(),
            mine["head_yaw_deg"].as_f64().unwrap()
        ),
        ("crouch", 1.0, -90.0)
    );
    // One notch down, then let it settle: the lowest crouch.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "stance_adjust": -1}),
    );
    let shown = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(character(&shown, "Scout")["stance"], "crouch");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "stance_adjust": 0}),
    );
    let shown = run(&mut s, "sim.step", json!({"seconds": 0.5}));
    let scout = character(&shown, "Scout");
    assert_eq!(scout["stance"], "crouch");
    assert_eq!(scout["stance_height"], 0.0);
    assert!((scout["eye"][1].as_f64().unwrap() - 0.45 * 1.65).abs() < 1e-9);
    // A held lean goes back to the set lean when let go.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "lean_adjust": -1}),
    );
    let shown = run(&mut s, "sim.step", json!({"seconds": 0.5}));
    assert_eq!(
        character(&shown, "Scout")["lean"],
        0.0,
        "a set lean of 1, leaning on to the left: 0"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "lean_adjust": 0}),
    );
    let shown = run(&mut s, "sim.step", json!({"seconds": 0.5}));
    assert_eq!(
        character(&shown, "Scout")["lean"],
        1.0,
        "the set lean, not 0"
    );
    // A crouched character does not jump.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "jump": true, "lean": 0}),
    );
    let shown = run(&mut s, "sim.step", json!({"ticks": 10}));
    assert_eq!(character(&shown, "Scout")["grounded"], true);
}

#[test]
fn bad_stance_fields_name_the_field() {
    let mut s = playing_field();
    for (params, needle) in [
        (
            json!({"entity": "Scout", "stance": "sitting"}),
            "`stance` must be one of",
        ),
        (
            json!({"entity": "Scout", "stance_adjust": 2}),
            "`stance_adjust` is 2; it must be -1, 0 or 1",
        ),
        (
            json!({"entity": "Scout", "stance_adjust": 1.5}),
            "`stance_adjust` must be integer",
        ),
        (
            json!({"entity": "Scout", "lean_adjust": -3}),
            "`lean_adjust` is -3; it must be -1, 0 or 1",
        ),
        (
            json!({"entity": "Scout", "lean": 1.5}),
            "`lean` is 1.5; it must be from -1 (leaning left) to 1 (leaning right)",
        ),
        (
            json!({"entity": "Scout", "head_yaw_deg": 150}),
            "`head_yaw_deg` is 150; it must be from -100 to 100 degrees (60 prone)",
        ),
        (
            json!({"entity": "Scout", "head_pitch_deg": 95}),
            "`head_pitch_deg` is 95; it must be from -89 to 89 degrees",
        ),
    ] {
        refuse(&mut s, "sim.input", params, &[needle]);
    }
    assert!(
        s.run("sim.input", &json!({"entity": "Scout"})).unwrap()["stance"] == "stand",
        "nothing was stored: standing"
    );
}

#[test]
fn the_journal_replays_a_stance_to_the_same_hash() {
    let mut s = playing_field();
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "stance": "prone", "forward": 1, "lean": 0.5, "head_yaw_deg": 40}),
    );
    run(&mut s, "sim.step", json!({"seconds": 2}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "stance_adjust": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 3}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "stance_adjust": 0, "lean_adjust": -1}),
    );
    run(&mut s, "sim.step", json!({"seconds": 1}));
    let state = run(&mut s, "sim.state", json!({}));
    let scout = character(&state, "Scout");
    assert_eq!(scout["stance"], "crouch", "three notches up from prone");
    assert_eq!(scout["lean"], -0.5);
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
    assert_eq!(journal.end.clone().unwrap().hash, state["hash"]);
    let text = journal.to_json().unwrap();
    let back = gamecraft_engine::journal::Journal::from_json(&text).unwrap();
    assert_eq!(&back, journal);
    assert_eq!(back.replay(None).unwrap().divergence, None);
}

#[test]
fn gm_order_sets_the_stance_a_behaviour_keeps() {
    // On the document.
    let mut s = field();
    let ordered = run(
        &mut s,
        "gm.order",
        json!({"entity": "Guard", "order": "hold", "stance": "prone"}),
    );
    assert_eq!(ordered["ordered"][0]["stance"], "prone");
    let guard = run(&mut s, "entity.get", json!({"id": "Guard"}));
    assert!(
        guard.to_string().contains("stance:prone"),
        "the order is a tag: {guard}"
    );
    let ordered = run(
        &mut s,
        "gm.order",
        json!({"entity": "Guard", "order": "hold", "stance": "stand"}),
    );
    assert_eq!(ordered["ordered"][0]["stance"], "stand");
    let guard = run(&mut s, "entity.get", json!({"id": "Guard"}));
    assert!(!guard.to_string().contains("stance:"), "{guard}");
    refuse(
        &mut s,
        "gm.order",
        json!({"entity": "Guard", "order": "hold", "stance": "sitting"}),
        &["`stance` must be one of"],
    );
    // While playing: the guard goes prone and stays there; its sight starts lower.
    let mut s = playing_field();
    let before = run(&mut s, "gm.sight", json!({"from": "Guard"}));
    assert_eq!(before["eye"][1], 1.65);
    assert_eq!(before["looking_deg"], before["facing_deg"]);
    run(
        &mut s,
        "gm.order",
        json!({"entity": "Guard", "order": "hold", "stance": "prone"}),
    );
    let shown = run(&mut s, "sim.step", json!({"seconds": 2}));
    assert_eq!(character(&shown, "Guard")["stance"], "prone");
    let after = run(&mut s, "gm.sight", json!({"from": "Guard"}));
    assert!((after["eye"][1].as_f64().unwrap() - 0.2 * 1.65).abs() < 1e-9);
    // Free look turns where it looks, not where it faces.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Guard", "stance": "stand", "head_yaw_deg": 90}),
    );
    run(&mut s, "sim.step", json!({"seconds": 1.5}));
    let looked = run(&mut s, "gm.sight", json!({"from": "Guard"}));
    assert_eq!(looked["facing_deg"], after["facing_deg"]);
    assert_eq!(
        looked["looking_deg"].as_f64().unwrap(),
        wrap(looked["facing_deg"].as_f64().unwrap() + 90.0)
    );
    assert_eq!(
        looked["eye"][1], 1.65,
        "standing again: the agent's input decides"
    );
}

fn wrap(yaw: f64) -> f64 {
    yaw.rem_euclid(360.0)
}
