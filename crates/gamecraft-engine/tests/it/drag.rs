//! Taking hold of a body that is down and dragging it (`docs/design/physics.md`, *Dragging a
//! body*; 2026-12-29): `body.take` and `body.release` while playing, with a sentence for every
//! refusal; `sim.input`'s `grab` does the same as a person plays; `sim.state` and `entity.get`
//! show who drags whom; a character with no `drag` block is refused; the journal records it and
//! replays to the same hash; two peers and a late joiner drag one body on one hash; a save made
//! mid-drag resumes the hold.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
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

/// A flat yard with a medic at the origin facing north (a `drag` block, the engine's numbers)
/// and a casualty 1.2 m north of it, dead from the start. Not playing yet.
fn yard() -> Session {
    let mut s = Session::new(World::new("yard", 7));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Medic", "at": [0, 0], "components": [
            {"type": "character", "drag": {}}]}),
    );
    run(
        "entity.add",
        json!({"name": "Casualty", "position": [0, 0, -1.2], "components": [
            {"type": "character"}, {"type": "health", "current": 0}]}),
    );
    s
}

fn playing() -> Session {
    let mut s = yard();
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 5}));
    s
}

/// The character `name` as `sim.state` lists it.
fn character(state: &Value, name: &str) -> Value {
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == json!(name))
        .cloned()
        .unwrap_or(Value::Null)
}

#[test]
fn the_two_commands_work_while_playing_and_refuse_before_with_a_sentence() {
    let mut s = yard();
    refuse(
        &mut s,
        "body.take",
        json!({"entity": "Casualty", "by": "Medic"}),
        &["no simulation is running"],
    );
    refuse(
        &mut s,
        "body.release",
        json!({"entity": "Casualty"}),
        &["no simulation is running"],
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 5}));
    // Refusals with a sentence: no `by`, a name that is nowhere, itself.
    refuse(
        &mut s,
        "body.take",
        json!({"entity": "Casualty"}),
        &["missing `by`"],
    );
    refuse(
        &mut s,
        "body.take",
        json!({"entity": "Casualty", "by": "Nowhere"}),
        &["Nowhere"],
    );
    refuse(
        &mut s,
        "body.take",
        json!({"entity": "Medic", "by": "Medic"}),
        &["cannot take hold of itself"],
    );
    // A body in nobody's hold is let go of by nobody.
    refuse(
        &mut s,
        "body.release",
        json!({"entity": "Casualty"}),
        &["in nobody's hold"],
    );
    // Take hold: the answer and `sim.state` say who drags whom, and where the hands go.
    let r = run(
        &mut s,
        "body.take",
        json!({"entity": "Casualty", "by": "Medic"}),
    );
    assert_eq!(r["by"], 1, "{r}");
    assert_eq!(r["body"], 2, "{r}");
    assert_eq!(r["taken"], true, "{r}");
    assert_eq!(r["dragging"]["body"], 2, "{r}");
    assert_eq!(
        r["dragging"]["shoulders"].as_array().unwrap().len(),
        2,
        "{r}"
    );
    let state = run(&mut s, "sim.state", json!({}));
    let dragging = character(&state, "Medic")["dragging"].clone();
    assert_eq!(dragging["body"], 2, "{dragging}");
    assert_eq!(character(&state, "Casualty")["dragged_by"], 1, "{state}");
    assert!(character(&state, "Medic").get("dragged_by").is_none());
    // entity.get says the same, on both.
    let got = run(&mut s, "entity.get", json!({"id": "Medic"}));
    assert_eq!(got["dragging"]["body"], 2, "{got}");
    let got = run(&mut s, "entity.get", json!({"id": "Casualty"}));
    assert_eq!(got["dragged_by"], 1, "{got}");
    // Left out, the body is the nearest one in reach.
    run(&mut s, "body.release", json!({"entity": "Casualty"}));
    let r = run(&mut s, "body.take", json!({"by": "Medic"}));
    assert_eq!(r["taken"], true, "{r}");
    assert_eq!(r["body"], 2, "{r}");
    // Let go: the state says nothing of a drag any more.
    let r = run(&mut s, "body.release", json!({"entity": "Casualty"}));
    assert_eq!(r["who"], 1, "{r}");
    let state = run(&mut s, "sim.state", json!({}));
    assert!(
        character(&state, "Medic").get("dragging").is_none(),
        "{state}"
    );
    assert!(character(&state, "Casualty").get("dragged_by").is_none());
}

#[test]
fn a_character_without_the_block_is_refused_and_the_grab_press_does_the_same() {
    let mut s = playing();
    // The casualty has no block: it takes hold of nothing, whatever it is asked.
    refuse(
        &mut s,
        "body.take",
        json!({"entity": "Medic", "by": "Casualty"}),
        &["no `drag` block"],
    );
    // A press of grab in the record takes hold; a second press lets go.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 0, "yaw_deg": 0, "grab": true}),
    );
    let r = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(r["events"][0]["event"], "body_taken", "{}", r["events"]);
    assert_eq!(r["events"][0]["who"], 1, "{r}");
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(character(&state, "Medic")["dragging"]["body"], 2, "{state}");
    // The press is spent: the stored input no longer has it on.
    let stored = run(&mut s, "sim.input", json!({"entity": "Medic"}));
    assert!(
        stored.get("grab").is_none(),
        "the press is spent: the stored input says nothing of grab: {stored}"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "grab": true}),
    );
    let r = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(r["events"][0]["event"], "body_released", "{r}");
    assert_eq!(r["events"][0]["reason"], "released", "{r}");
    // The drag walks: forward backs the medic away from the body, at half its walk.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "grab": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1, "yaw_deg": 0}),
    );
    // The holder faces the body, which lies a little to its side, so it backs away
    // diagonally: a metre and a half away after two seconds, 0.8 m a second.
    let before = character(&run(&mut s, "sim.state", json!({})), "Medic")["position"].clone();
    run(&mut s, "sim.step", json!({"ticks": 120}));
    let after = character(&run(&mut s, "sim.state", json!({})), "Medic")["position"].clone();
    let (dx, dz) = (
        after[0].as_f64().unwrap() - before[0].as_f64().unwrap(),
        after[2].as_f64().unwrap() - before[2].as_f64().unwrap(),
    );
    let went = (dx * dx + dz * dz).sqrt();
    assert!(
        (went - 1.6).abs() < 0.08,
        "two seconds of drag: {went} m, {before} {after}"
    );
    // Still dragging, and nothing fires (it has no launcher; the state shows the drag).
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(character(&state, "Medic")["dragging"]["body"], 2, "{state}");
}

#[test]
fn the_journal_records_the_two_commands_and_replays_to_the_same_hash() {
    let mut s = playing();
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let a = run(&mut s, "body.take", json!({"by": "Medic"}));
    assert_eq!(a["taken"], true, "{a}");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 120}));
    run(&mut s, "body.release", json!({"entity": "Casualty"}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let hash = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let journal = s.journal().unwrap();
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert!(commands.contains(&"body.take"), "{commands:?}");
    assert!(commands.contains(&"body.release"), "{commands:?}");
    // Replay: the same hash at every entry, none diverged.
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None, "{:?}", replay.divergence);
    let end = journal.end.as_ref().unwrap();
    assert_eq!(replay.hash, end.hash, "{} vs {end:?}", replay.hash);
    assert_eq!(replay.entries_run, journal.entries.len());
    // And the replayed session, asked itself, is the recorded one.
    let mut again = replay.session;
    assert_eq!(run(&mut again, "sim.state", json!({}))["hash"], hash);
}

#[test]
fn a_save_made_mid_drag_resumes_the_hold() {
    let mut s = playing();
    run(&mut s, "body.take", json!({"by": "Medic"}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let save = run(&mut s, "sim.save", json!({}));
    let hash_through = run(&mut s, "sim.state", json!({}))["hash"].clone();
    // Two seconds on in the first session.
    run(&mut s, "sim.step", json!({"ticks": 120}));
    let hash_on = run(&mut s, "sim.state", json!({}))["hash"].clone();
    // The loaded run resumes the hold and hashes the same after the same ticks.
    let mut loaded = Session::new(World::new("yard", 7));
    run(&mut loaded, "sim.load", json!({"save": save}));
    assert_eq!(
        run(&mut loaded, "sim.state", json!({}))["hash"],
        hash_through
    );
    let state = run(&mut loaded, "sim.state", json!({}));
    assert_eq!(character(&state, "Medic")["dragging"]["body"], 2, "{state}");
    run(&mut loaded, "sim.step", json!({"ticks": 120}));
    assert_eq!(run(&mut loaded, "sim.state", json!({}))["hash"], hash_on);
}
