//! The walking pace through commands (`docs/design/stance.md`, *The pace*): what `sim.input`
//! stores and refuses, what `sim.step` and `sim.state` show, the journal replaying it to the
//! same hash, and a play that never sets it hashing as before.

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

/// The slowest step of the ladder: a quarter of the walking speed.
const SLOWEST: f64 = 0.25;
/// The walking and the running speed of a default character, metres per second.
const WALK_MPS: f64 = 1.6;
const RUN_MPS: f64 = 5.0;
/// The state hash of `a_play_without_a_pace_hashes_as_before` after its two seconds, pinned on
/// 2026-11-30 on the tree of `integration/s42-p5` and again on 2026-12-06: Scout runs, and
/// the share of a run's extra sway is state since the sway of the sight line
/// (`docs/design/ballistics.md`). It moves only when the walk, the run or the stance changes
/// on purpose.
const PINNED_HASH: &str = "bcdc5b7fa1b5dcbe";

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A flat field: a scout at the origin (facing north), an enemy 20 m north and a guard 5 m
/// east.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 3));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    for (name, at, tags) in [
        ("Scout", json!([0, 0]), json!(["player"])),
        ("Enemy", json!([0, -20]), json!(["team:blue"])),
        ("Guard", json!([5, 0]), json!(["team:red"])),
    ] {
        run(
            &mut s,
            "entity.add",
            json!({"name": name, "at": at, "components": [
                {"type": "character"}, {"type": "tags", "tags": tags}]}),
        );
    }
    s
}

fn playing_field() -> Session {
    let mut s = field();
    run(&mut s, "sim.start", json!({}));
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

/// The stored input of `name`, as `sim.state` lists it.
fn stored<'a>(state: &'a Value, name: &str) -> &'a Value {
    let id = character(state, name)["id"].clone();
    state["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["entity"] == id)
        .unwrap_or_else(|| panic!("no stored input for {name} in {state}"))
}

fn north_z(character: &Value) -> f64 {
    character["position"][2].as_f64().unwrap()
}

#[test]
fn pace_is_stored_shown_and_stepped() {
    let mut s = playing_field();
    let answer = run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1, "pace": 0.5}),
    );
    assert_eq!(answer["pace"], 0.5);
    assert_eq!(answer["pace_adjust"], 0);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Enemy", "forward": 1}),
    );
    // In the same ticks the scout covers half the enemy's way: 0.8 m against 1.6 m.
    let shown = run(&mut s, "sim.step", json!({"seconds": 1}));
    assert!((north_z(character(&shown, "Scout")) + 0.5 * WALK_MPS).abs() < 1e-9);
    assert!((north_z(character(&shown, "Enemy")) + 20.0 + WALK_MPS).abs() < 1e-9);
    let scout = character(&shown, "Scout");
    assert_eq!(scout["pace"], 0.5);
    assert_eq!(scout["stance"], "stand", "the pace is not a stance");
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(stored(&state, "Scout")["pace"], 0.5);
    assert_eq!(
        stored(&state, "Enemy")["pace"],
        1.0,
        "never set: the whole walk"
    );
    // The guard never got an input: it has none stored, and walks the whole walk.
    assert!(
        state["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["entity"] != character(&state, "Guard")["id"])
    );
    assert_eq!(character(&state, "Guard")["pace"], 1.0, "no input at all");
    // One step down a tick while it is set, as far as the bottom of the ladder.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "pace_adjust": -1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(character(&state, "Scout")["pace"], 0.25);
    assert_eq!(stored(&state, "Scout")["pace_adjust"], -1);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "pace_adjust": 0}),
    );
    let state = run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(
        character(&state, "Scout")["pace"],
        SLOWEST,
        "stops where it is"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "pace_adjust": 1}),
    );
    let state = run(&mut s, "sim.step", json!({"ticks": 5}));
    assert_eq!(
        character(&state, "Scout")["pace"],
        1.0,
        "three steps up in five ticks: no further than the whole walk"
    );
    // The slowest pace walks a quarter of the way, and run overrides it while held.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "pace": SLOWEST, "pace_adjust": 0}),
    );
    let state = run(&mut s, "sim.step", json!({"ticks": 1}));
    let before = north_z(character(&state, "Scout"));
    let state = run(&mut s, "sim.step", json!({"seconds": 1}));
    let way = before - north_z(character(&state, "Scout"));
    assert!((way - SLOWEST * WALK_MPS).abs() < 1e-9, "{way}");
    run(&mut s, "sim.input", json!({"entity": "Scout", "run": true}));
    let state = run(&mut s, "sim.step", json!({"ticks": 1}));
    let before = north_z(character(&state, "Scout"));
    let state = run(&mut s, "sim.step", json!({"seconds": 1}));
    let way = before - north_z(character(&state, "Scout"));
    assert!(
        (way - RUN_MPS).abs() < 1e-9,
        "running, whatever the pace: {way}"
    );
    assert_eq!(
        character(&state, "Scout")["pace"],
        SLOWEST,
        "kept while running"
    );
}

#[test]
fn bad_pace_fields_name_the_field() {
    let mut s = playing_field();
    for (params, needle) in [
        (
            json!({"entity": "Scout", "pace": 1.5}),
            "`pace` is 1.5; it must be from 0.25 to 1, a share of the walking speed",
        ),
        (
            json!({"entity": "Scout", "pace": 0}),
            "`pace` is 0; it must be from 0.25 to 1",
        ),
        (
            json!({"entity": "Scout", "pace": -1}),
            "`pace` is -1; it must be from 0.25 to 1",
        ),
        (
            json!({"entity": "Scout", "pace_adjust": 2}),
            "`pace_adjust` is 2; it must be -1, 0 or 1",
        ),
        (
            json!({"entity": "Scout", "pace_adjust": -3}),
            "`pace_adjust` is -3; it must be -1, 0 or 1",
        ),
        (
            json!({"entity": "Scout", "pace_adjust": 0.5}),
            "`pace_adjust` must be integer",
        ),
    ] {
        refuse(&mut s, "sim.input", params, &[needle]);
    }
    let answer = run(&mut s, "sim.input", json!({"entity": "Scout"}));
    assert_eq!(answer["pace"], 1.0, "nothing was stored: the whole walk");
    assert_eq!(answer["pace_adjust"], 0);
}

#[test]
fn the_journal_replays_a_pace_to_the_same_hash() {
    let mut s = playing_field();
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1, "pace": 0.5, "stance": "crouch"}),
    );
    run(&mut s, "sim.step", json!({"seconds": 2}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "pace_adjust": -1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 2}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "pace_adjust": 0}),
    );
    run(&mut s, "sim.step", json!({"seconds": 1}));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(character(&state, "Scout")["pace"], SLOWEST);
    assert_eq!(character(&state, "Scout")["stance"], "crouch");
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
    assert_eq!(journal.end.clone().unwrap().hash, state["hash"]);
    let text = journal.to_json().unwrap();
    assert!(text.contains(r#""pace":0.5"#), "the pace is in the journal");
    assert!(text.contains(r#""pace_adjust":-1"#), "the step too");
    let back = gamecraft_engine::journal::Journal::from_json(&text).unwrap();
    assert_eq!(&back, journal);
    assert_eq!(back.replay(None).unwrap().divergence, None);
}

#[test]
fn a_play_without_a_pace_hashes_as_before() {
    let play = |pace: Option<f64>| {
        let mut s = playing_field();
        let (pace, adjust) = match pace {
            Some(p) => (json!(p), json!(0)),
            None => (Value::Null, Value::Null),
        };
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Scout", "forward": 1, "run": true, "pace": pace,
                   "pace_adjust": adjust}),
        );
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Enemy", "forward": 1, "stance": "crouch", "lean": 0.4,
                   "pace": pace}),
        );
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Guard", "forward": 1, "yaw_deg": 90, "stance": "prone",
                   "head_yaw_deg": 30, "pace": pace}),
        );
        run(&mut s, "sim.step", json!({"seconds": 2}))["hash"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(play(None), PINNED_HASH, "golden hash changed");
    // Told in as many words: the same.
    assert_eq!(play(Some(1.0)), PINNED_HASH);
    // A play that sets it is another state.
    assert_ne!(play(Some(0.5)), PINNED_HASH);
}
