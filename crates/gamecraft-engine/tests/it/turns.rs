//! Turn-based worlds (`docs/design/turns.md`): a world whose view rule says `turn_based`
//! steps a tick only for an input record that changed, never by the clock, and remembers its
//! turns, so `sim.undo` gives back the state hash of an earlier turn exactly.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse, snapshot};
use gamecraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A fresh session of the example world that steps on its input, not started.
fn turn_world() -> Session {
    let mut s = example();
    let answer = run(&mut s, "view.set", json!({"turn_based": true}));
    assert_eq!(answer["view"]["turn_based"], json!(true), "{answer}");
    s
}

/// A turn-based session, playing.
fn turn_playing() -> Session {
    let mut s = turn_world();
    run(&mut s, "sim.start", json!({}));
    s
}

/// The tick and state hash now.
fn at(s: &mut Session) -> (u64, String) {
    let state = run(s, "sim.state", json!({}));
    (
        state["tick"].as_u64().unwrap(),
        state["hash"].as_str().unwrap().to_string(),
    )
}

/// One turn: the scout's input record changes to `forward`, and one step.
fn turn(s: &mut Session, forward: f64) -> Value {
    run(
        s,
        "sim.input",
        json!({"entity": "Scout", "forward": forward}),
    );
    run(s, "sim.step", json!({"ticks": 1}))
}

#[test]
fn a_world_that_says_nothing_keeps_its_answers_and_its_view() {
    let mut s = example();
    let answer = run(&mut s, "view.set", json!({}));
    let view = answer["view"].as_object().unwrap();
    assert!(!view.contains_key("turn_based"), "{answer}");
    let inspect = run(&mut s, "world.inspect", json!({"limit": 1}));
    assert!(
        !inspect["view"]
            .as_object()
            .unwrap()
            .contains_key("turn_based"),
        "{inspect}"
    );
    // The default is written nowhere: the document's text is what it was.
    assert!(!s.document().to_json().unwrap().contains("turn_based"));
    let back = run(&mut s, "view.set", json!({"turn_based": false}));
    assert!(
        !back["view"].as_object().unwrap().contains_key("turn_based"),
        "{back}"
    );
    // ... and a clock-stepped world steps as it always did.
    run(&mut s, "sim.start", json!({}));
    let step = run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(step["tick"], json!(30));
}

#[test]
fn a_turn_based_world_steps_only_for_a_changed_input_record() {
    let mut s = turn_playing();
    assert_eq!(at(&mut s).0, 0);
    // No move: no tick, however often a host asks.
    for _ in 0..3 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        assert_eq!(step["tick"], json!(0), "{step}");
    }
    // The same record sent again is no move.
    let changed = turn(&mut s, 1.0);
    assert_eq!(changed["tick"], json!(1), "{changed}");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1}),
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(1));
    // Letting go is a changed record: one tick, in which nothing is held.
    assert_eq!(turn(&mut s, 0.0)["tick"], json!(2));
    assert_eq!(
        run(&mut s, "sim.step", json!({"ticks": 1}))["tick"],
        json!(2)
    );
    // An input that is refused changes nothing.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Nobody", "forward": 1}),
        &["Nobody"],
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(2));
    // A world command changes the running world without a turn.
    run(&mut s, "var.set", json!({"name": "score", "value": 1}));
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(step["tick"], json!(2), "{step}");
    assert_eq!(
        run(&mut s, "world.inspect", json!({"limit": 1}))["vars"]["score"],
        json!(1.0)
    );
}

#[test]
fn a_turn_based_world_refuses_a_step_of_more_than_one_tick() {
    let mut s = turn_playing();
    refuse(
        &mut s,
        "sim.step",
        json!({"ticks": 5}),
        &["`ticks` is 5", "turn_based", "sim.input", "one tick"],
    );
    refuse(
        &mut s,
        "sim.step",
        json!({"seconds": 0.5}),
        &["`seconds` is 0.5", "turn_based"],
    );
    // Zero ticks are a step too: the rules of changed variables run, no turn does.
    run(&mut s, "var.set", json!({"name": "score", "value": 1}));
    let step = run(&mut s, "sim.step", json!({"ticks": 0}));
    assert_eq!(step["tick"], json!(0));
    let fired = step["fired"].as_array().unwrap();
    assert!(
        fired.iter().any(|f| f["event"] == json!("var")),
        "the rules of the changed variable ran: {step}"
    );
}

#[test]
fn the_turns_of_a_turn_based_world_are_the_same_whatever_the_clock_does() {
    // The same moves in the same order give the same state, however many idle steps a host
    // sends between them: the tick counts the moves.
    let mut a = turn_playing();
    let mut b = turn_playing();
    turn(&mut a, 1.0);
    turn(&mut a, 0.0);
    turn(&mut a, 1.0);
    turn(&mut b, 1.0);
    for _ in 0..50 {
        run(&mut b, "sim.step", json!({}));
    }
    turn(&mut b, 0.0);
    for _ in 0..7 {
        run(&mut b, "sim.step", json!({"ticks": 0}));
    }
    turn(&mut b, 1.0);
    assert_eq!(at(&mut a), at(&mut b));
}

#[test]
fn sim_undo_gives_back_the_state_hash_of_the_earlier_turn_exactly() {
    let mut s = turn_playing();
    let start = at(&mut s);
    turn(&mut s, 1.0);
    let first = at(&mut s);
    turn(&mut s, 0.0);
    let second = at(&mut s);
    assert_ne!(first, second);
    let answer = run(&mut s, "sim.undo", json!({}));
    assert_eq!(
        answer,
        json!({"tick": first.0, "hash": first.1, "turns": 1}),
        "{answer}"
    );
    assert_eq!(at(&mut s), first);
    run(&mut s, "sim.undo", json!({"turns": 1}));
    assert_eq!(at(&mut s), start);
    refuse(
        &mut s,
        "sim.undo",
        json!({}),
        &["no turn to undo", "sim.start", "sim.load"],
    );
    // Back at the start, the same move gives the same first turn again.
    turn(&mut s, 1.0);
    assert_eq!(at(&mut s), first);
    turn(&mut s, 0.0);
    assert_eq!(at(&mut s), second);
    // Two turns at once, and a request for more than are kept.
    let answer = run(&mut s, "sim.undo", json!({"turns": 2}));
    assert_eq!(answer["turns"], json!(2), "{answer}");
    assert_eq!(at(&mut s), start);
    turn(&mut s, 1.0);
    refuse(
        &mut s,
        "sim.undo",
        json!({"turns": 2}),
        &["`turns` is 2", "1 turn", "sim.undo"],
    );
    run(&mut s, "sim.undo", json!({"turns": 1}));
    // A zero is no mistake: nothing changes.
    let before = snapshot(&s);
    assert_eq!(
        run(&mut s, "sim.undo", json!({"turns": 0}))["turns"],
        json!(0)
    );
    assert_eq!(snapshot(&s), before);
    refuse(&mut s, "sim.undo", json!({"turns": -1}), &["`turns` is -1"]);
    refuse(
        &mut s,
        "sim.undo",
        json!({"turns": 1.5}),
        &["`turns` is 1.5"],
    );
}

#[test]
fn sim_undo_undoes_what_the_turns_changed_in_the_world() {
    let mut s = turn_playing();
    // A script on each turn: the rules run in the tick of a move, and their work is undone.
    run(
        &mut s,
        "script.add",
        json!({"id": "tick-score", "when": {"event": "tick", "period_ticks": 1},
               "source": "emit(\"var.set\", #{name: \"moves\", add: 1});"}),
    );
    let score = |s: &mut Session| {
        run(s, "world.inspect", json!({"limit": 1}))["vars"]["moves"]
            .as_f64()
            .unwrap()
    };
    turn(&mut s, 1.0);
    assert_eq!(score(&mut s), 1.0);
    turn(&mut s, 0.0);
    assert_eq!(score(&mut s), 2.0);
    run(&mut s, "sim.undo", json!({}));
    assert_eq!(score(&mut s), 1.0);
    run(&mut s, "sim.undo", json!({}));
    assert_eq!(score(&mut s), 0.0);
    // A variable changed since the last turn waits for a step; undone with the turn it came
    // after, its rule is not fired later. Set again, it fires.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "seen", "when": {"event": "var", "name": "score"}, "once": false, "do": [
            {"command": "var.set", "params": {"name": "seen", "value": 1}}
        ]}),
    );
    turn(&mut s, 1.0);
    run(&mut s, "var.set", json!({"name": "score", "value": 7}));
    run(&mut s, "sim.undo", json!({}));
    run(&mut s, "sim.step", json!({}));
    assert_eq!(score(&mut s), 0.0);
    assert_eq!(
        run(&mut s, "world.inspect", json!({"limit": 1}))["vars"]["seen"],
        json!(0.0)
    );
    run(&mut s, "var.set", json!({"name": "score", "value": 7}));
    run(&mut s, "sim.step", json!({}));
    assert_eq!(
        run(&mut s, "world.inspect", json!({"limit": 1}))["vars"]["seen"],
        json!(1.0)
    );
    // Starting again forgets every turn.
    run(&mut s, "sim.stop", json!({}));
    run(&mut s, "sim.start", json!({}));
    refuse(&mut s, "sim.undo", json!({}), &["no turn to undo"]);
}

#[test]
fn sim_undo_needs_a_simulation_and_a_turn_based_world() {
    let mut s = example();
    refuse(
        &mut s,
        "sim.undo",
        json!({}),
        &["no simulation is running", "sim.start"],
    );
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 5}));
    refuse(
        &mut s,
        "sim.undo",
        json!({}),
        &["steps by the clock", "turn_based", "view.set"],
    );
    refuse(
        &mut s,
        "sim.undo",
        json!({"turns": 3}),
        &["steps by the clock"],
    );
    // Turned on while playing, the rule counts turns from then on.
    run(&mut s, "view.set", json!({"turn_based": true}));
    refuse(&mut s, "sim.undo", json!({}), &["no turn to undo"]);
    run(&mut s, "sim.step", json!({"ticks": 1}));
    turn(&mut s, 0.0);
    let kept = at(&mut s);
    run(&mut s, "sim.undo", json!({}));
    assert_eq!(at(&mut s).0, kept.0 - 1);
}

#[test]
fn sim_undo_keeps_a_limited_number_of_turns() {
    let mut s = turn_playing();
    let limit = gamecraft_engine::TURN_HISTORY_LIMIT;
    let first = at(&mut s);
    for i in 0..(limit + 3) as i64 {
        turn(&mut s, if i % 2 == 0 { 1.0 } else { 0.0 });
    }
    let error = s
        .run("sim.undo", &json!({"turns": limit as u64 + 1}))
        .unwrap_err();
    let msg = error.to_string();
    assert!(msg.contains(&format!("at most {limit} turns")), "{msg}");
    let answer = run(&mut s, "sim.undo", json!({"turns": limit}));
    assert_eq!(answer["turns"], json!(limit as u64));
    // Three turns more than the limit were played: the start is gone.
    assert_eq!(at(&mut s).0, first.0 + 3);
}

#[test]
fn a_journal_with_an_undo_replays_to_the_same_hash_and_saves_after_it() {
    let mut s = turn_playing();
    turn(&mut s, 1.0);
    turn(&mut s, 0.0);
    run(&mut s, "sim.undo", json!({}));
    turn(&mut s, 1.0);
    turn(&mut s, 1.0);
    let end = at(&mut s);
    let journal = s.journal().unwrap();
    let undo = journal
        .entries
        .iter()
        .filter(|e| e.command == "sim.undo")
        .count();
    assert_eq!(undo, 1);
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!((replay.tick, replay.hash.clone()), end);
    assert_eq!(replay.session.current_world(), s.current_world());
    // The replayed session kept the turns the run kept.
    let mut again = replay.session;
    run(&mut again, "sim.undo", json!({}));
    assert_eq!(at(&mut again).0, end.0 - 1);
    // A save made after an undo loads to the same state hash.
    let save = run(&mut s, "sim.save", json!({}));
    run(&mut s, "sim.undo", json!({}));
    let loaded = run(&mut s, "sim.load", json!({"save": save}));
    assert_eq!(loaded["hash"], json!(end.1), "{loaded}");
    assert_eq!(loaded["tick"], json!(end.0));
    // ... and the loaded run can still undo the turns its history replayed.
    run(&mut s, "sim.undo", json!({"turns": 3}));
    assert_eq!(at(&mut s).0, end.0 - 3);
}
