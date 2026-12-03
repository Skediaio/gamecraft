//! Timers as scenario data: `timer.add`, `timer.remove`, `timer.start`, `timer.stop`, the
//! `timer` event and the triggers that wait for it or start and stop a timer, and the journal.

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

const PLAYER: u64 = 1;

/// A flat field with the player (tagged `player`) at [0, 20] and a round zone "Gate" at the
/// origin, 6 m across.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 3));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut s,
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Player", "at": [0, 20], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["player"]}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Gate", "at": [0, 0], "components": [
            {"type": "zone", "shape": "circle", "radius_m": 3, "height_m": 3}]}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn timer(listed: &Value, id: &str) -> Value {
    listed["timers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no timer {id} in {listed}"))
}

#[test]
fn timer_add_and_remove_work_on_the_document_and_on_a_running_world() {
    let mut s = field();
    let r = ok(&mut s, "timer.add", json!({"id": "bell", "duration_s": 30}));
    assert_eq!(r, json!({"id": "bell", "duration_s": 30.0}));
    assert_eq!(s.document().timers.len(), 1);
    assert_eq!(s.document().timer("bell").unwrap().duration_s, 30.0);
    assert!(s.can_undo(), "one undo step on the document");
    s.undo().unwrap();
    assert!(s.document().timers.is_empty());
    ok(
        &mut s,
        "timer.add",
        json!({"id": "bell", "duration_s": 30.5}),
    );
    assert_eq!(
        ok(&mut s, "timer.remove", json!({"id": "bell"})),
        Value::Null
    );
    assert!(s.document().timers.is_empty());

    // While playing: on the running world, the document untouched.
    ok(
        &mut s,
        "timer.add",
        json!({"id": "bell", "duration_s": 30.5}),
    );
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "timer.add", json!({"id": "horn", "duration_s": 5}));
    let names: Vec<&str> = s
        .live()
        .unwrap()
        .world()
        .timers
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(names, vec!["bell", "horn"]);
    assert_eq!(s.document().timers.len(), 1, "the document is untouched");
    ok(&mut s, "timer.remove", json!({"id": "bell"}));
    assert_eq!(s.live().unwrap().world().timers[0].id, "horn");
    assert_eq!(s.document().timers[0].id, "bell");

    // The queries list them, with their state only while playing.
    let listed = ok(&mut s, "scenario.inspect", json!({}));
    assert_eq!(
        listed["timers"],
        json!([{"id": "horn", "duration_s": 5.0, "state": "idle", "remaining_s": null}])
    );
    let state = ok(&mut s, "sim.state", json!({}));
    assert_eq!(state["timers"], listed["timers"]);
    let o = ok(&mut s, "gm.overview", json!({}));
    assert_eq!(o["timers"], state["timers"]);
    ok(&mut s, "sim.stop", json!({}));
    let listed = ok(&mut s, "scenario.inspect", json!({}));
    assert_eq!(
        listed["timers"],
        json!([{"id": "bell", "duration_s": 30.5, "state": null, "remaining_s": null}])
    );
}

#[test]
fn a_started_timer_runs_down_fires_its_trigger_and_is_listed() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "timer.add", json!({"id": "bell", "duration_s": 2}));
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "bell-rung", "when": {"event": "timer", "timer": "bell"}, "do": [
            {"command": "message.show", "params": {"text": "Time is up.", "to": "tag:player", "seconds": 5}},
            {"command": "var.set", "params": {"name": "rung", "add": 1}}
        ]}),
    );
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "other-bell", "when": {"event": "timer", "timer": "no-such-bell"}, "do": [
            {"command": "var.set", "params": {"name": "wrong", "value": true}}]}),
    );
    let r = ok(&mut s, "timer.start", json!({"id": "bell"}));
    assert_eq!(r["id"], "bell");
    assert_eq!(r["state"], "running");
    assert!(near(r["remaining_s"].as_f64().unwrap(), 2.0), "{r}");
    assert!(near(r["ends_at_s"].as_f64().unwrap(), 2.0), "{r}");
    let step = ok(&mut s, "sim.step", json!({"seconds": 1}));
    assert!(step["events"].as_array().unwrap().is_empty(), "{step}");
    let state = ok(&mut s, "sim.state", json!({}));
    let bell = timer(&state, "bell");
    assert_eq!(bell["state"], "running", "{bell}");
    assert!(near(bell["remaining_s"].as_f64().unwrap(), 1.0), "{bell}");
    assert_eq!(bell["duration_s"], 2.0);
    let step = ok(&mut s, "sim.step", json!({"seconds": 1}));
    // The timer's event, then the `var` event of the variable its trigger set.
    assert_eq!(
        step["events"],
        json!([
            {"tick": 120, "event": "timer", "timer": "bell"},
            {"tick": 120, "event": "var", "name": "rung"}
        ]),
        "{step}"
    );
    assert_eq!(
        step["fired"],
        json!([{"trigger": "bell-rung", "tick": 120, "event": "timer", "ok": true}]),
        "{step}"
    );
    let o = ok(&mut s, "gm.overview", json!({}));
    assert_eq!(timer(&o, "bell")["state"], "elapsed");
    assert!(timer(&o, "bell")["remaining_s"].is_null());
    assert_eq!(o["messages"][0]["text"], "Time is up.");
    assert_eq!(o["messages"][0]["recipients"], json!([PLAYER]));
    assert_eq!(o["vars"]["rung"], 1.0);
    assert!(
        o["vars"].get("wrong").is_none(),
        "another timer's trigger did not run"
    );
    assert!(
        o["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "timer"),
        "{o}"
    );
    // Once: it ran, and the elapsed timer gives no second event.
    let step = ok(&mut s, "sim.step", json!({"seconds": 5}));
    assert!(step["events"].as_array().unwrap().is_empty(), "{step}");
    assert!(step["fired"].as_array().unwrap().is_empty(), "{step}");
    // Started again from the whole duration; stopped, it gives no event.
    let r = ok(&mut s, "timer.start", json!({"id": "bell"}));
    assert_eq!(r["state"], "running");
    assert!(near(r["ends_at_s"].as_f64().unwrap(), 9.0), "{r}");
    let stopped = ok(&mut s, "timer.stop", json!({"id": "bell"}));
    assert_eq!(
        stopped,
        json!({"id": "bell", "state": "idle", "remaining_s": null})
    );
    let step = ok(&mut s, "sim.step", json!({"seconds": 5}));
    assert!(step["events"].as_array().unwrap().is_empty(), "{step}");
    assert_eq!(
        timer(&ok(&mut s, "sim.state", json!({})), "bell")["state"],
        "idle"
    );
}

/// The world of the gate tests: a bell of `duration_s`, objective "run" (open), a trigger
/// that starts the bell when the player enters the Gate, one that stops it when the player
/// leaves, and one that fails the objective when the bell rings while it is open.
fn gate_world(duration_s: f64) -> Session {
    let mut s = field();
    ok(
        &mut s,
        "timer.add",
        json!({"id": "bell", "duration_s": duration_s}),
    );
    ok(
        &mut s,
        "objective.add",
        json!({"id": "run", "title": "Pass the gate before the bell rings"}),
    );
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "gate", "when": {"event": "enter", "zone": "Gate", "who": "tag:player"}, "do": [
            {"command": "timer.start", "params": {"id": "bell"}},
            {"command": "message.show", "params": {"text": "The gate is passed.", "seconds": 5}}
        ]}),
    );
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "left-gate", "when": {"event": "leave", "zone": "Gate", "who": "tag:player"}, "do": [
            {"command": "timer.stop", "params": {"id": "bell"}}
        ]}),
    );
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "bell-rung", "when": {"event": "timer", "timer": "bell"}, "if": {"objective": "run", "status": "open"}, "do": [
            {"command": "objective.set", "params": {"id": "run", "status": "failed"}},
            {"command": "message.show", "params": {"text": "Too late: the bell rang.", "seconds": 30}}]}),
    );
    ok(&mut s, "sim.start", json!({}));
    ok(
        &mut s,
        "sim.input",
        json!({"entity": "Player", "face": [0, -40], "forward": 1}),
    );
    s
}

/// Walks the player north through the gate for `seconds`, a second at a time; the ticks at
/// which the triggers `gate`, `left-gate` and `bell-rung` first fired, and the bell as listed
/// right after the gate trigger started it.
fn through_the_gate(
    s: &mut Session,
    seconds: u64,
) -> (Option<u64>, Option<u64>, Option<u64>, Option<Value>) {
    let (mut gate, mut left, mut rang) = (None, None, None);
    let mut started = None;
    for _ in 0..seconds {
        let step = ok(s, "sim.step", json!({"seconds": 1}));
        let tick = step["tick"].as_u64().unwrap();
        for fired in step["fired"].as_array().unwrap() {
            assert_eq!(fired["ok"], true, "{fired}");
            match fired["trigger"].as_str().unwrap() {
                "gate" if gate.is_none() => {
                    gate = Some(tick);
                    started = Some(timer(&ok(s, "sim.state", json!({})), "bell"));
                }
                "left-gate" if left.is_none() => left = Some(tick),
                "bell-rung" if rang.is_none() => rang = Some(tick),
                _ => {}
            }
        }
    }
    (gate, left, rang, started)
}

#[test]
fn a_trigger_starts_a_timer_and_another_stops_it() {
    let mut s = gate_world(8.0);
    let (gate, left, rang, started) = through_the_gate(&mut s, 24);
    let gate = gate.expect("entering the gate started the bell");
    let left = left.expect("leaving the gate stopped the bell");
    assert!(rang.is_none(), "the bell never rang: it was stopped first");
    let started = started.unwrap();
    assert_eq!(started["state"], "running", "{started}");
    let remaining = started["remaining_s"].as_f64().unwrap();
    assert!(
        (7.0..=8.0).contains(&remaining),
        "started from its whole duration during the second it was read: {started}"
    );
    let o = ok(&mut s, "gm.overview", json!({}));
    assert_eq!(timer(&o, "bell")["state"], "idle", "{o}");
    assert_eq!(o["objectives"][0]["status"], "open", "the bell never rang");
    assert!(
        !o["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "timer"),
        "{o}"
    );
    let errors = ok(&mut s, "scenario.inspect", json!({}))["trigger_errors"].clone();
    assert_eq!(errors, json!([]), "{errors}");
    assert!(
        left > gate,
        "stopped at {left} after it was started at {gate}"
    );
}

#[test]
fn a_timer_started_by_a_trigger_rings_and_its_trigger_fails_the_objective() {
    let mut s = gate_world(1.0);
    // 13 s: the player entered the gate at about 10.6 s and is still inside it.
    let (gate, left, rang, _) = through_the_gate(&mut s, 13);
    let gate = gate.expect("the gate trigger ran");
    let rang = rang.expect("the bell rang while the player was in the gate");
    assert!(rang > gate);
    assert!(left.is_none(), "the player has not left the gate yet");
    let o = ok(&mut s, "gm.overview", json!({}));
    assert_eq!(o["objectives"][0]["status"], "failed", "{o}");
    assert_eq!(timer(&o, "bell")["state"], "elapsed");
    let texts: Vec<&str> = o["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert!(texts.contains(&"Too late: the bell rang."), "{texts:?}");
    assert_eq!(
        ok(&mut s, "scenario.inspect", json!({}))["trigger_errors"],
        json!([])
    );
}

#[test]
fn timer_start_and_stop_need_the_simulation_and_a_known_timer() {
    let mut s = field();
    refuse(&mut s, "timer.start", json!({"id": "bell"}), &["sim.start"]);
    refuse(&mut s, "timer.stop", json!({"id": "bell"}), &["sim.start"]);
    ok(&mut s, "timer.add", json!({"id": "bell", "duration_s": 3}));
    ok(&mut s, "sim.start", json!({}));
    refuse(
        &mut s,
        "timer.start",
        json!({"id": "gong"}),
        &["gong", "bell", "timer.add"],
    );
    refuse(
        &mut s,
        "timer.stop",
        json!({"id": "gong"}),
        &["gong", "bell"],
    );
    // Stopping a timer that does not run changes nothing.
    assert_eq!(
        ok(&mut s, "timer.stop", json!({"id": "bell"})),
        json!({"id": "bell", "state": "idle", "remaining_s": null})
    );
}

#[test]
fn timers_are_journaled_and_replay_to_the_same_hash() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "timer.add", json!({"id": "bell", "duration_s": 1}));
    ok(&mut s, "timer.start", json!({"id": "bell"}));
    ok(&mut s, "sim.step", json!({"seconds": 0.5}));
    ok(&mut s, "timer.stop", json!({"id": "bell"}));
    ok(&mut s, "sim.step", json!({"seconds": 0.5}));
    ok(&mut s, "timer.start", json!({"id": "bell"}));
    ok(&mut s, "sim.step", json!({"seconds": 2}));
    let hash = ok(&mut s, "sim.state", json!({}))["hash"].clone();
    let journal = s.journal().unwrap();
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    for wanted in ["timer.add", "timer.start", "timer.stop", "sim.step"] {
        assert!(commands.contains(&wanted), "{commands:?}");
    }
    assert_eq!(commands.iter().filter(|c| **c == "timer.start").count(), 2);
    let replay = journal.replay(None).unwrap();
    assert!(replay.divergence.is_none(), "{:?}", replay.divergence);
    assert_eq!(replay.hash, hash);
    // The same commands on a second session give the same hash.
    let mut again = field();
    again.run("sim.start", &json!({})).unwrap();
    for entry in &journal.entries {
        again.run(&entry.command, &entry.params).unwrap();
    }
    assert_eq!(again.run("sim.state", &json!({})).unwrap()["hash"], hash);
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = field();
    refuse(&mut s, "timer.add", json!({}), &["missing `id`"]);
    refuse(
        &mut s,
        "timer.add",
        json!({"id": "a"}),
        &["missing `duration_s`"],
    );
    refuse(
        &mut s,
        "timer.add",
        json!({"id": 5, "duration_s": 1}),
        &["`id` must be string"],
    );
    refuse(
        &mut s,
        "timer.add",
        json!({"id": "a", "duration_s": "1"}),
        &["`duration_s` must be number"],
    );
    for wrong in [json!(0), json!(-1), json!(90_000)] {
        refuse(
            &mut s,
            "timer.add",
            json!({"id": "a", "duration_s": wrong}),
            &["timers[0].duration_s", "above 0 and at most 86400"],
        );
    }
    refuse(
        &mut s,
        "timer.add",
        json!({"id": "", "duration_s": 1}),
        &["timers[0].id", "empty"],
    );
    ok(&mut s, "timer.add", json!({"id": "a", "duration_s": 1}));
    refuse(
        &mut s,
        "timer.add",
        json!({"id": "a", "duration_s": 2}),
        &["\"a\" exists", "timer.remove"],
    );
    refuse(&mut s, "timer.remove", json!({}), &["missing `id`"]);
    refuse(
        &mut s,
        "timer.remove",
        json!({"id": "zz"}),
        &["zz", "the timers are: a"],
    );
    ok(&mut s, "sim.start", json!({}));
    refuse(&mut s, "timer.start", json!({}), &["missing `id`"]);
    refuse(
        &mut s,
        "timer.start",
        json!({"id": [1]}),
        &["`id` must be string"],
    );
    refuse(&mut s, "timer.stop", json!({}), &["missing `id`"]);
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "timer"}, "do": []}),
        &["`when`", "timer"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "timer", "timer": ""}, "do": []}),
        &["when.timer", "empty"],
    );
    // A trigger may start and stop timers, and nothing else outside world commands.
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"}, "do": [
            {"command": "timer.start", "params": {"id": "a"}},
            {"command": "timer.stop", "params": {"id": "a"}}]}),
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t2", "when": {"event": "start"}, "do": [
            {"command": "sim.step", "params": {"seconds": 1}}]}),
        &["sim.step", "cannot run in a trigger"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t2", "when": {"event": "start"}, "do": [
            {"command": "timer.start", "params": {"id": "$who"}}]}),
        &["$who` stands for an entity", "`id` takes string"],
    );
}
