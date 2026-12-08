//! Turn-based worlds (`docs/design/turns.md`): a world whose view rule says `turn_based`
//! steps a tick only for a move, never by the clock, and keeps the state at the end of each
//! turn, so `sim.undo` gives back the state hash of an earlier turn exactly. A move is an
//! input record sent with a control on, a step a host asks to be one (`sim.step {move: true}`:
//! the move of a menu's button, of a game master, of a host that passes a turn), or a turn a
//! script asked for (`request_turn()`).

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
    let started = run(&mut s, "sim.start", json!({}));
    assert_eq!(started["hash"], json!(at(&mut s).1), "{started}");
    // No turn yet.
    assert_eq!(s.turns_kept(), 0);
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

/// One turn: the scout's input record changes to the control named (`forward` or `right`, on),
/// and one step.
fn turn(s: &mut Session, control: &str) -> Value {
    run(s, "sim.input", json!({"entity": "Scout", control: 1}));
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
fn a_turn_based_world_steps_only_for_a_record_sent_with_a_control_on() {
    let mut s = turn_playing();
    assert_eq!(at(&mut s).0, 0);
    // No move: no tick, however often a host asks.
    for _ in 0..3 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        assert_eq!(step["tick"], json!(0), "{step}");
    }
    // A control goes on: one tick, the move.
    let moved = turn(&mut s, "forward");
    assert_eq!(moved["tick"], json!(1), "{moved}");
    // Letting go leaves an idle record: no tick, though the host asks. A command that names
    // no control keeps the record as it was: no move either.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 0}),
    );
    assert_eq!(
        run(&mut s, "sim.step", json!({"ticks": 1}))["tick"],
        json!(1)
    );
    run(&mut s, "sim.input", json!({"entity": "Scout"}));
    assert_eq!(
        run(&mut s, "sim.step", json!({"ticks": 1}))["tick"],
        json!(1)
    );
    // A record is a move each time a host sends it with a control on: a host sends a held
    // button once, and again for a new move. The tick counts the moves.
    assert_eq!(turn(&mut s, "forward")["tick"], json!(2));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1}),
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(3));
    // Where the character looks is no control: the facing changes, the tick does not.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "yaw_deg": 90}),
    );
    assert_eq!(
        run(&mut s, "sim.step", json!({"ticks": 1}))["tick"],
        json!(3)
    );
    // An input that is refused changes nothing.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Nobody", "forward": 1}),
        &["Nobody"],
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(3));
    // A world command changes the running world without a turn.
    run(&mut s, "var.set", json!({"name": "score", "value": 1}));
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(step["tick"], json!(3), "{step}");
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
    run(
        &mut s,
        "trigger.add",
        json!({"id": "seen", "when": {"event": "var", "name": "score"}, "do": [
            {"command": "var.set", "params": {"name": "seen", "value": 1}}
        ]}),
    );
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
    turn(&mut a, "forward");
    turn(&mut a, "right");
    turn(&mut a, "forward");
    turn(&mut b, "forward");
    for _ in 0..50 {
        run(&mut b, "sim.step", json!({}));
    }
    turn(&mut b, "right");
    for _ in 0..7 {
        run(&mut b, "sim.step", json!({"ticks": 0}));
    }
    turn(&mut b, "forward");
    assert_eq!(at(&mut a), at(&mut b));
}

#[test]
fn sim_undo_gives_back_the_state_hash_of_the_earlier_turn_exactly() {
    let mut s = turn_playing();
    let start = at(&mut s);
    turn(&mut s, "forward");
    let first = at(&mut s);
    turn(&mut s, "right");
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
        &["no turn is kept", "sim.start", "sim.load"],
    );
    // Back at the start, the same move gives the same first turn again.
    turn(&mut s, "forward");
    assert_eq!(at(&mut s), first);
    turn(&mut s, "right");
    assert_eq!(at(&mut s), second);
    // Two turns at once, and a request for more than are kept.
    let answer = run(&mut s, "sim.undo", json!({"turns": 2}));
    assert_eq!(answer["turns"], json!(2), "{answer}");
    assert_eq!(at(&mut s), start);
    turn(&mut s, "forward");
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
    refuse(
        &mut s,
        "sim.undo",
        json!({"turns": -1}),
        &["`turns` must be a whole number", "-1"],
    );
    refuse(
        &mut s,
        "sim.undo",
        json!({"turns": 1.5}),
        &["`turns` must be integer", "1.5"],
    );
}

#[test]
fn sim_undo_undoes_what_the_turns_changed_in_the_world() {
    // A script on each turn: the rules run in the tick of a move, and their work is undone.
    // The counter is the document's, so the state the run started from has it.
    let mut s = turn_world();
    run(&mut s, "var.set", json!({"name": "moves", "value": 0}));
    run(&mut s, "var.set", json!({"name": "score", "value": 0}));
    run(&mut s, "var.set", json!({"name": "seen", "value": 0}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "seen", "when": {"event": "var", "name": "score"}, "do": [
            {"command": "var.set", "params": {"name": "seen", "value": 1}}
        ]}),
    );
    run(
        &mut s,
        "script.add",
        json!({"id": "tick-score", "when": {"event": "tick", "period_ticks": 1},
               "source": "emit(\"var.set\", #{name: \"moves\", add: 1});"}),
    );
    run(&mut s, "sim.start", json!({}));
    let score = |s: &mut Session| {
        run(s, "world.inspect", json!({"limit": 1}))["vars"]["moves"]
            .as_f64()
            .unwrap()
    };
    turn(&mut s, "forward");
    assert_eq!(score(&mut s), 1.0);
    turn(&mut s, "right");
    assert_eq!(score(&mut s), 2.0);
    run(&mut s, "sim.undo", json!({}));
    assert_eq!(score(&mut s), 1.0);
    run(&mut s, "sim.undo", json!({}));
    assert_eq!(score(&mut s), 0.0);
    // A variable changed since the last turn waits for a step; taken back with the turns
    // after it, its rule is not fired later. Set again, it fires.
    turn(&mut s, "forward");
    run(&mut s, "var.set", json!({"name": "score", "value": 7}));
    run(&mut s, "sim.undo", json!({}));
    run(&mut s, "sim.step", json!({}));
    assert_eq!(score(&mut s), 0.0);
    assert_eq!(
        run(&mut s, "world.inspect", json!({"limit": 1}))["vars"]["seen"],
        json!(0.0)
    );
    run(&mut s, "var.set", json!({"name": "score", "value": 7}));
    let step = run(&mut s, "sim.step", json!({}));
    let fired = |step: &Value| {
        step["fired"]
            .as_array()
            .is_some_and(|f| f.iter().any(|f| f["trigger"] == "seen" && f["ok"] == true))
    };
    assert!(fired(&step), "{step}");
    assert_eq!(
        run(&mut s, "world.inspect", json!({"limit": 1}))["vars"]["seen"],
        json!(1.0)
    );
    // Starting again forgets every turn.
    run(&mut s, "sim.stop", json!({}));
    run(&mut s, "sim.start", json!({}));
    refuse(&mut s, "sim.undo", json!({}), &["no turn is kept"]);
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
    refuse(&mut s, "sim.undo", json!({}), &["no turn is kept"]);
    // The record held since before the rule is no new move.
    run(&mut s, "sim.step", json!({"ticks": 1}));
    refuse(&mut s, "sim.undo", json!({}), &["no turn is kept"]);
    turn(&mut s, "right");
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
        turn(&mut s, if i % 2 == 0 { "forward" } else { "right" });
    }
    let error = s
        .run("sim.undo", &json!({"turns": limit as u64 + 1}))
        .unwrap_err();
    let msg = error.to_string();
    assert!(msg.contains(&format!("at most {limit} turns")), "{msg}");
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["turns"], json!(limit as u64), "{state}");
    // Fewer than the limit: the end of the turn that many moves back. Three moves more than
    // the limit were played, so the first three ends are gone: all but one back is the
    // fourth move.
    let back = run(&mut s, "sim.undo", json!({"turns": limit - 1}));
    assert_eq!(back["turns"], json!((limit - 1) as u64));
    assert_eq!(at(&mut s).0, first.0 + 4, "{back}");
    // One more leads to where the run started: it is always the oldest kept; nothing is kept
    // to go further.
    run(&mut s, "sim.undo", json!({"turns": 1}));
    assert_eq!(at(&mut s), first);
    refuse(&mut s, "sim.undo", json!({}), &["no turn is kept"]);
    // The whole limit at once, from a run one move over it.
    for i in 0..=limit as i64 {
        turn(&mut s, if i % 2 == 0 { "forward" } else { "right" });
    }
    let answer = run(&mut s, "sim.undo", json!({"turns": limit}));
    assert_eq!(answer["turns"], json!(limit as u64));
    assert_eq!(at(&mut s), first, "{answer}");
}

#[test]
fn a_journal_with_an_undo_replays_to_the_same_hash_and_saves_after_it() {
    let mut s = turn_playing();
    turn(&mut s, "forward");
    turn(&mut s, "right");
    run(&mut s, "sim.undo", json!({}));
    turn(&mut s, "right");
    turn(&mut s, "forward");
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

// ---- moves that are not a player's control (2026-12-07) --------------------------------------

/// A tick script that asks for another turn while `more` is 1, and counts the turns.
fn requesting_world() -> Session {
    let mut s = turn_world();
    for name in ["more", "turns_seen"] {
        run(&mut s, "var.set", json!({"name": name, "value": 0}));
    }
    run(
        &mut s,
        "script.add",
        json!({"id": "a-count", "when": {"event": "tick", "period_ticks": 1},
               "source": "emit(\"var.set\", #{name: \"turns_seen\", add: 1});"}),
    );
    run(
        &mut s,
        "script.add",
        json!({"id": "z-again", "when": {"event": "tick", "period_ticks": 1},
               "source": "if variable(\"more\") == 1 { request_turn(); }"}),
    );
    run(&mut s, "sim.start", json!({}));
    s
}

fn turns_seen(s: &mut Session) -> u64 {
    run(s, "world.inspect", json!({"limit": 1}))["vars"]["turns_seen"]
        .as_f64()
        .unwrap() as u64
}

#[test]
fn a_step_asked_to_be_a_move_gives_a_tick_without_a_record() {
    let mut s = turn_playing();
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["move_pending"], json!(false), "{state}");
    assert_eq!(
        run(&mut s, "sim.step", json!({"ticks": 1}))["tick"],
        json!(0),
        "no move, no tick"
    );
    // The move of somebody who is not a player's control: a menu's button, a game master, a
    // host that passes a turn. One tick, as a press gives one, and nothing in a second step.
    let step = run(&mut s, "sim.step", json!({"ticks": 1, "move": true}));
    assert_eq!(step["tick"], json!(1), "{step}");
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(false)
    );
    assert_eq!(
        run(&mut s, "sim.step", json!({"ticks": 1}))["tick"],
        json!(1)
    );
    // A step of no tick with `move` notes the move for the next step.
    assert_eq!(
        run(&mut s, "sim.step", json!({"ticks": 0, "move": true}))["tick"],
        json!(1)
    );
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(2));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(false)
    );
    // A record with a control on not stepped yet is a pending move too, said the same way.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1}),
    );
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    // A release sent before the tick does not take the press back: what a host sends is what
    // counts, and the tick comes for the press.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 0}),
    );
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(3));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(false)
    );
    // Still one tick at the most, whatever asks for the move.
    refuse(
        &mut s,
        "sim.step",
        json!({"ticks": 3, "move": true}),
        &["`ticks` is 3", "one tick", "move"],
    );
    refuse(
        &mut s,
        "sim.step",
        json!({"seconds": 0.5, "move": true}),
        &["`seconds` is 0.5", "one tick"],
    );
    // The parameter is a boolean, named with what was given when it is not one.
    refuse(
        &mut s,
        "sim.step",
        json!({"move": "yes"}),
        &["`move` must be boolean, got the string \"yes\""],
    );
    refuse(
        &mut s,
        "sim.step",
        json!({"move": 1}),
        &["`move` must be boolean, got the number 1"],
    );
    // A move is a turn: sim.undo takes it back as a press's.
    assert_eq!(s.turns_kept(), 3);
    let back = run(&mut s, "sim.undo", json!({"turns": 2}));
    assert_eq!(
        (back["tick"].as_u64(), back["turns"].as_u64()),
        (Some(1), Some(2))
    );
    // In a world that steps by the clock `move` changes nothing: every step ticks, and the
    // answer of sim.state keeps its shape.
    let mut s = example();
    run(&mut s, "sim.start", json!({}));
    let step = run(&mut s, "sim.step", json!({"ticks": 3, "move": true}));
    assert_eq!(step["tick"], json!(3), "{step}");
    let state = run(&mut s, "sim.state", json!({}));
    assert!(state.get("move_pending").is_none(), "{state}");
    assert!(state.get("turns").is_none(), "{state}");
    // Without a simulation it is refused as any step.
    let mut s = example();
    refuse(
        &mut s,
        "sim.step",
        json!({"move": true}),
        &["no simulation is running"],
    );
}

#[test]
fn a_script_may_ask_for_a_turn_and_the_next_step_gives_it() {
    let mut s = requesting_world();
    // Nothing asks: no tick.
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(0));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(false)
    );
    run(&mut s, "var.set", json!({"name": "more", "value": 1}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(false)
    );
    // The first turn comes for a move of the host; the script of that turn asks for the next,
    // which the following step gives, and so on: the tick counts the turns, never the frames.
    let step = run(&mut s, "sim.step", json!({"ticks": 1, "move": true}));
    assert_eq!(step["tick"], json!(1), "{step}");
    let fired = step["fired"].as_array().unwrap();
    let again = fired
        .iter()
        .find(|f| f["script"] == "z-again")
        .expect("the script fired");
    assert_eq!(again["ok"], json!(true), "{again}");
    assert_eq!(again["turn"], json!(true), "it asked for a turn: {again}");
    assert!(
        !fired
            .iter()
            .any(|f| f["script"] == "a-count" && f.get("turn").is_some()),
        "{fired:?}"
    );
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    // Each step that follows gives one tick, and never two: the script of the tick asks for
    // the next one.
    let mut idle = 0;
    for _ in 0..5 {
        let before = at(&mut s).0;
        let step = run(&mut s, "sim.step", json!({}));
        if step["tick"].as_u64() == Some(before) {
            idle += 1;
        }
        assert_eq!(step["tick"].as_u64(), Some(before + 1), "{step}");
    }
    assert_eq!(
        turns_seen(&mut s),
        6,
        "one turn a step while it is asked for"
    );
    assert_eq!(idle, 0);
    // The request ends when the script stops asking: that turn is the last.
    run(&mut s, "var.set", json!({"name": "more", "value": 0}));
    let step = run(&mut s, "sim.step", json!({}));
    assert_eq!(step["tick"], json!(7), "{step}");
    let fired = step["fired"].as_array().unwrap();
    let again = fired
        .iter()
        .find(|f| f["script"] == "z-again")
        .expect("the script fired");
    assert!(again.get("turn").is_none(), "{again}");
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(false)
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(7));
    assert_eq!(turns_seen(&mut s), 7);
}

#[test]
fn a_request_of_a_script_that_failed_is_not_a_move() {
    let mut s = turn_world();
    run(
        &mut s,
        "script.add",
        json!({"id": "bad", "when": {"event": "tick", "period_ticks": 1},
               "source": "request_turn(); emit(\"sim.input\", #{entity: \"Scout\", forward: 1});"}),
    );
    run(&mut s, "sim.start", json!({}));
    let step = run(&mut s, "sim.step", json!({"ticks": 1, "move": true}));
    assert_eq!(step["tick"], json!(1), "{step}");
    let fired = step["fired"].as_array().unwrap();
    let bad = fired
        .iter()
        .find(|f| f["script"] == "bad")
        .expect("it is reported");
    assert_eq!(bad["ok"], json!(false), "{bad}");
    assert!(bad.get("turn").is_none(), "{bad}");
    assert!(
        bad["error"]
            .as_str()
            .unwrap()
            .contains("a script cannot run `sim.input`"),
        "{bad}"
    );
    // Its commands were not applied, and neither was its request.
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(false)
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(1));
}

#[test]
fn request_turn_is_a_script_s_not_an_expression_s() {
    let mut s = turn_world();
    // An expression (the `if` of a trigger) has no request_turn: the error names it.
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "var", "name": "score"},
               "if": {"expr": "request_turn() == 0"}, "do": []}),
        &["unknown function `request_turn`"],
    );
    // A script may call it, with nothing else in its source.
    let added = run(
        &mut s,
        "script.add",
        json!({"id": "ask", "when": {"event": "start"}, "source": "request_turn();"}),
    );
    assert_eq!(added["id"], json!("ask"), "{added}");
    // At the start of the run it asks: the first step is a turn.
    run(&mut s, "sim.start", json!({}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(1));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(false)
    );
    // A call with an argument is a runtime error of the script, reported as its others.
    run(
        &mut s,
        "script.add",
        json!({"id": "zz", "when": {"event": "tick", "period_ticks": 1},
               "source": "request_turn(1);"}),
    );
    let step = run(&mut s, "sim.step", json!({"ticks": 1, "move": true}));
    let fired = step["fired"].as_array().unwrap();
    let zz = fired
        .iter()
        .find(|f| f["script"] == "zz")
        .expect("it is reported");
    assert_eq!(zz["ok"], json!(false), "{zz}");
    assert!(zz.get("turn").is_none(), "{zz}");
    // In a world that steps by the clock a request changes nothing: every step ticks.
    let mut s = example();
    run(
        &mut s,
        "script.add",
        json!({"id": "ask", "when": {"event": "start"}, "source": "request_turn();"}),
    );
    run(&mut s, "sim.start", json!({}));
    let step = run(&mut s, "sim.step", json!({"ticks": 4}));
    assert_eq!(step["tick"], json!(4), "{step}");
    assert_eq!(step["fired"].as_array().unwrap().len(), 0, "{step}");
}

#[test]
fn sim_undo_and_a_replay_treat_a_requested_turn_as_any_turn() {
    let mut s = requesting_world();
    run(&mut s, "var.set", json!({"name": "more", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 1, "move": true}));
    let first = at(&mut s);
    run(&mut s, "sim.step", json!({}));
    let second = at(&mut s);
    // A turn a script asked for is a turn: taking it back gives the earlier turn's hash, and
    // the request that turn made still stands, so the next step gives that turn again, to the
    // same hash.
    run(&mut s, "sim.undo", json!({}));
    assert_eq!(at(&mut s), first);
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    run(&mut s, "sim.step", json!({}));
    assert_eq!(at(&mut s), second);
    // A journal with moves of the host and turns a script asked for replays to the same hash.
    for _ in 0..3 {
        run(&mut s, "sim.step", json!({}));
    }
    let end = at(&mut s);
    let journal = s.journal().unwrap();
    let moves = journal
        .entries
        .iter()
        .filter(|e| e.command == "sim.step" && e.params["move"] == json!(true))
        .count();
    assert_eq!(moves, 1, "the host's move is recorded; a script's is not");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!((replay.tick, replay.hash.clone()), end);
    let mut again = replay.session;
    // ... and the replayed run asks as the run did.
    assert_eq!(
        run(&mut again, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    run(&mut again, "sim.step", json!({}));
    assert_eq!(at(&mut again).0, end.0 + 1);
    // A save made after a requested turn loads to the same state.
    let save = run(&mut s, "sim.save", json!({}));
    let loaded = run(&mut s, "sim.load", json!({"save": save}));
    assert_eq!(loaded["hash"], json!(end.1), "{loaded}");
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
}

#[test]
fn where_a_request_is_made_says_which_step_gives_the_turn() {
    let mut s = turn_world();
    run(
        &mut s,
        "script.add",
        json!({"id": "ask", "when": {"event": "var", "name": "go"},
               "source": "request_turn();"}),
    );
    run(&mut s, "sim.start", json!({}));
    // A rule of what a command changed runs before the tick of a step: its request is in
    // time for the tick of that step.
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(step["tick"], json!(1), "{step}");
    let asked = step["fired"].as_array().unwrap();
    assert_eq!(
        asked
            .iter()
            .find(|f| f["script"] == "ask")
            .expect("it fired")["turn"],
        json!(true),
        "{asked:?}"
    );
    // A step of no tick runs the rules all the same; the request waits for the next step.
    run(&mut s, "var.set", json!({"name": "go", "value": 2}));
    let step = run(&mut s, "sim.step", json!({"ticks": 0}));
    assert_eq!(step["tick"], json!(1), "{step}");
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(2));
    // A rule of a tick's events runs after its tick began: its request is for the next step.
    run(
        &mut s,
        "script.add",
        json!({"id": "ask-tick", "when": {"event": "tick", "period_ticks": 1},
               "source": "if variable(\"go\") == 3 { request_turn(); }"}),
    );
    run(&mut s, "var.set", json!({"name": "go", "value": 3}));
    run(&mut s, "sim.step", json!({"ticks": 1, "move": true}));
    assert_eq!(at(&mut s).0, 3);
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(4));
    // One tick a step, though both asked in the same step.
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["move_pending"],
        json!(true)
    );
    assert_eq!(run(&mut s, "sim.step", json!({}))["tick"], json!(5));
}
