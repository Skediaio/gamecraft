//! What a window pays per tick and per frame: work in proportion to the characters and the
//! bodies, not to the entities of the world. Counted with `entity_walks` (the calls of
//! `World::entities`), never by the clock. Answers that do not opt out are unchanged.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::{Character, Component, EntityDraft, Shape, World, entity_walks};
use serde_json::{Value, json};

/// A world of `statics` boxes in a row and two characters, one of them with a health.
fn world_with(statics: usize) -> World {
    let mut world = World::new("big", 3);
    for i in 0..statics {
        world
            .add_entity(EntityDraft {
                position: [
                    (i % 200) as f64 * 3.0 + 10.0,
                    0.0,
                    (i / 200) as f64 * 3.0 + 10.0,
                ],
                components: vec![Component::Shape(Shape::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    for (name, at) in [("first", [0.0, 0.0, 0.0]), ("second", [4.0, 0.0, 0.0])] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A session of the world, playing, the way the window sets it up.
fn window(statics: usize) -> Session {
    let mut s = Session::new(world_with(statics));
    s.set_journal_hashes(false);
    run(&mut s, "sim.start", json!({}));
    s
}

/// The walks one window tick costs: a step and the state read after it, without the hash.
fn walks_of_a_tick(s: &mut Session) -> u64 {
    run(
        s,
        "sim.input",
        json!({"entity": "first", "forward": 1.0, "run": false}),
    );
    let before = entity_walks();
    let step = run(s, "sim.step", json!({"ticks": 1, "hash": false}));
    let state = run(s, "sim.state", json!({"hash": false}));
    let walks = entity_walks() - before;
    assert!(step.get("hash").is_none() && state.get("hash").is_none());
    assert_eq!(step["characters"].as_array().unwrap().len(), 2);
    assert_eq!(state["characters"].as_array().unwrap().len(), 2);
    walks
}

#[test]
fn a_window_tick_walks_no_entity_however_big_the_world() {
    for statics in [50, 5_000] {
        let mut s = window(statics);
        for _ in 0..3 {
            assert_eq!(walks_of_a_tick(&mut s), 0, "{statics} static entities");
        }
    }
}

#[test]
fn the_hash_is_the_default_and_leaving_it_out_changes_nothing_else() {
    let mut with = Session::new(world_with(40));
    let mut without = Session::new(world_with(40));
    without.set_journal_hashes(false);
    for s in [&mut with, &mut without] {
        run(s, "sim.start", json!({}));
        run(s, "sim.input", json!({"entity": "first", "forward": 1.0}));
    }
    let a = run(&mut with, "sim.step", json!({"ticks": 20}));
    let b = run(
        &mut without,
        "sim.step",
        json!({"ticks": 20, "hash": false}),
    );
    assert!(a["hash"].is_string(), "the default answers with the hash");
    assert!(b.get("hash").is_none());
    assert_eq!(a["characters"], b["characters"]);
    assert_eq!(a["tick"], b["tick"]);
    // The state is the same, so a later hash agrees: nothing was skipped in the simulation.
    let state_a = run(&mut with, "sim.state", json!({}));
    let state_b = run(&mut without, "sim.state", json!({}));
    assert_eq!(state_a["hash"], state_b["hash"]);
    assert_eq!(state_a["hash"], a["hash"]);
    assert_eq!(state_a["characters"], state_b["characters"]);
    // `hash: true` says what the default says.
    let c = run(&mut with, "sim.state", json!({"hash": true}));
    assert_eq!(c["hash"], state_a["hash"]);
}

#[test]
fn characters_are_listed_in_id_order_with_what_the_world_says() {
    let mut s = Session::new(world_with(10));
    run(&mut s, "sim.start", json!({}));
    let state = run(&mut s, "sim.state", json!({}));
    let names: Vec<&str> = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["first", "second"]);
    // A character added while playing shows up, one removed goes.
    run(
        &mut s,
        "entity.add",
        json!({"name": "third", "position": [8, 0, 0], "components": [{"type": "character"}]}),
    );
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["characters"].as_array().unwrap().len(), 3);
    run(&mut s, "entity.remove", json!({"id": "second"}));
    let state = run(&mut s, "sim.state", json!({}));
    let names: Vec<&str> = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["first", "third"]);
}

#[test]
fn a_journal_without_hashes_records_ticks_and_still_replays() {
    let mut s = window(30);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "first", "forward": 1.0}),
    );
    run(&mut s, "sim.step", json!({"ticks": 10, "hash": false}));
    let journal = s.journal().unwrap();
    assert!(journal.entries.iter().all(|e| e.hash.is_none()));
    assert!(journal.end.is_none());
    let replay = journal.replay(None).unwrap();
    assert!(replay.divergence.is_none(), "{:?}", replay.divergence);
    assert_eq!(replay.tick, 10);
    // A session that does not opt out records as before.
    let mut s = Session::new(world_with(30));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 2}));
    let journal = s.journal().unwrap();
    assert!(journal.entries.iter().all(|e| e.hash.is_some()));
    assert!(journal.end.is_some());
}

/// A window-style session (no per-entry hashes) that walks for `ticks` ticks in one step.
fn window_run(ticks: u64) -> Session {
    let mut s = window(30);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "first", "forward": 1.0}),
    );
    run(&mut s, "sim.step", json!({"ticks": ticks, "hash": false}));
    s
}

#[test]
fn a_window_journal_still_checks_state_at_checkpoints_and_at_its_end() {
    use gamecraft_engine::journal::CHECKPOINT_TICKS;
    let mut s = Session::new(world_with(30));
    s.set_journal_hashes(false);
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "first", "forward": 1.0}),
    );
    // One tick per command, as the window steps: one hash per CHECKPOINT_TICKS ticks.
    let ticks = CHECKPOINT_TICKS * 2 + 5;
    for _ in 0..ticks {
        run(&mut s, "sim.step", json!({"ticks": 1, "hash": false}));
    }
    let hashed = s
        .journal()
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.hash.is_some())
        .count();
    assert_eq!(hashed, 2);
    // Read, the journal ends with one hash, while playing and after the stop.
    let live = s.journal_end().unwrap();
    assert_eq!(live.tick, ticks);
    let got = run(&mut s, "journal.get", json!({"limit": 1}));
    assert_eq!(got["final"]["hash"], json!(live.hash));
    run(&mut s, "sim.stop", json!({}));
    assert_eq!(s.journal_end().unwrap(), live);
}

#[test]
fn a_window_journal_that_diverges_in_state_but_not_in_ticks_is_reported() {
    let s = window_run(700);
    let mut journal = s.journal().unwrap().clone();
    journal.end = s.journal_end();
    let honest = journal.replay(None).unwrap();
    assert!(honest.divergence.is_none(), "{:?}", honest.divergence);
    assert!(honest.hashes_checked >= 2, "{}", honest.hashes_checked);
    // Same ticks, other walking: the state differs.
    let entry = journal
        .entries
        .iter_mut()
        .find(|e| e.command == "sim.input")
        .unwrap();
    entry.params["forward"] = json!(0.25);
    let replay = journal.replay(None).unwrap();
    assert!(
        replay.divergence.is_some(),
        "the state differs, the ticks do not"
    );
    assert_eq!(replay.tick, 700);
}
