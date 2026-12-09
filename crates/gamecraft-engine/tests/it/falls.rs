//! A fall through a session's commands: a trigger waits for `fall` by who (name or tag), fires
//! when a character jumps off a ledge and the landing hurts it, gets `$who`, and refuses what is
//! not the event's; a landing nobody feels fires nothing; a fall into deep water hurts by the
//! speed the body entered the water with, which `sim.state` lists only while it is under the
//! surface.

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
use gamecraft_sim::{DT, FALL_DAMAGE_PER_MPS, GRAVITY_MPS2, WATER_SAFE_ENTRY_MPS};
use gamecraft_world::{VarValue, World};
use serde_json::{Value, json};

/// One tick of gravity.
const ONE_TICK_MPS: f64 = GRAVITY_MPS2 * DT;

/// The closed-form speed of a drop of `h` metres.
fn impact(h: f64) -> f64 {
    (2.0 * GRAVITY_MPS2 * h).sqrt()
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn var(s: &Session, name: &str) -> VarValue {
    s.current_world().vars[name].clone()
}

/// A flat terrain at height 0, 128 m square.
fn flat() -> Session {
    let mut s = Session::new(World::new("Falls", 1));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    s
}

/// A platform 4 m high, 4 m by 6 m, whose top is a ledge on every side; `Jumper` on it, half a
/// metre from its northern edge, tagged `clumsy`; and `Other` on the ground nearby. Both have
/// 100 health.
fn ledge_world() -> Session {
    let mut s = flat();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Platform", "position": [0, 0, 5.5], "components": [
            {"type": "shape", "kind": "box", "size": [4.0, 4.0, 6.0], "solid": true}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Jumper", "position": [0, 4, 3.0], "components": [
            {"type": "character"}, {"type": "health"}, {"type": "tags", "tags": ["clumsy"]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Other", "position": [10, 0, 0], "components": [
            {"type": "character"}, {"type": "health"}]}),
    );
    s
}

/// Steps `n` ticks one at a time: the events of them, the triggers they fired, and per tick
/// what the step's answer said of the character `name` (its report in `characters`).
fn stepped(s: &mut Session, n: u32, name: &str) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let mut events = Vec::new();
    let mut fired = Vec::new();
    let mut reports = Vec::new();
    for _ in 0..n {
        let r = s.run("sim.step", &json!({"ticks": 1})).unwrap();
        events.extend(r["events"].as_array().into_iter().flatten().cloned());
        fired.extend(r["fired"].as_array().into_iter().flatten().cloned());
        reports.push(
            r["characters"]
                .as_array()
                .and_then(|list| list.iter().find(|c| c["name"] == name))
                .cloned()
                .unwrap_or(Value::Null),
        );
    }
    (events, fired, reports)
}

/// Steps one tick at a time until a `fall` shows, at most `max` ticks: the events of them, the
/// triggers fired, and how many ticks it took.
fn step_until_fall(s: &mut Session, max: u32) -> (Vec<Value>, Vec<Value>, u32) {
    for took in 1..=max {
        let (events, fired, _) = stepped(s, 1, "Jumper");
        if events.iter().any(|e| e["event"] == "fall") {
            return (events, fired, took);
        }
    }
    panic!("no fall in {max} ticks");
}

#[test]
fn a_trigger_waits_for_a_fall_by_who_and_fires_for_a_jump_off_a_ledge() {
    let mut s = ledge_world();
    // A `fall` is about its character alone: no `target`, and no filter by speed (the event
    // itself is a landing that hurts).
    for (when, needles) in [
        (
            json!({"event": "fall", "target": "Jumper"}),
            &["target"][..],
        ),
        (
            json!({"event": "fall", "min_speed_mps": 1}),
            &["min_speed_mps"][..],
        ),
    ] {
        refuse(
            &mut s,
            "trigger.add",
            json!({"id": "t", "when": when,
                    "do": [{"command": "message.show", "params": {"text": "!"}}]}),
            needles,
        );
    }
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "fall"},
                "do": [{"command": "entity.set", "params": {"id": "$target", "name": "Nobody"}}]}),
        &["$target"][..],
    );
    assert!(s.document().triggers.is_empty());
    // Every filter a `fall` takes: none, and who by name or tag.
    for (id, when) in [
        ("any", json!({"event": "fall"})),
        ("who", json!({"event": "fall", "who": "Jumper"})),
        ("tagged", json!({"event": "fall", "who": "tag:clumsy"})),
        ("other", json!({"event": "fall", "who": "Other"})),
    ] {
        run(&mut s, "var.set", json!({"name": id, "value": 0}));
        run(
            &mut s,
            "trigger.add",
            json!({"id": id, "when": when, "once": false,
                    "do": [{"command": "var.set", "params": {"name": id, "add": 1}}]}),
        );
    }
    // `$who` is the character that landed.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "named", "when": {"event": "fall"}, "once": false,
                "do": [{"command": "entity.set", "params": {"id": "$who", "name": "Hurt"}}]}),
    );
    // A `who` that names nothing is an error of the trigger when the event comes, not a
    // crash: it is said in `fired` and kept in `trigger_errors`.
    run(&mut s, "var.set", json!({"name": "ghost", "value": 0}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "ghost", "when": {"event": "fall", "who": "Nobody"}, "once": false,
                "do": [{"command": "var.set", "params": {"name": "ghost", "add": 1}}]}),
    );
    let jumper = s.current_world().find("Jumper").unwrap().0;
    // The round trip of the `when` through the file.
    let text = s.document().to_json().unwrap();
    assert!(text.contains(r#""event": "fall""#), "{text}");
    run(&mut s, "sim.start", json!({}));
    // A jump to the north, off the edge of the platform.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Jumper", "forward": 1, "run": true, "yaw_deg": 0, "jump": true}),
    );
    let (events, fired, took) = step_until_fall(&mut s, 600);
    assert!(took > 20, "it left the platform and fell: {took} ticks");
    let falls: Vec<&Value> = events.iter().filter(|e| e["event"] == "fall").collect();
    assert_eq!(falls.len(), 1, "{events:?}");
    let fall = falls[0];
    assert_eq!(fall["who"].as_u64(), Some(jumper), "{fall}");
    assert!(fall.get("target").is_none_or(|t| t.is_null()), "{fall}");
    // Off the top of its jump, some 5 m above the ground: about 9.9 m/s, and some 65 of its 100.
    let speed = fall["speed_mps"].as_f64().unwrap();
    let damage = fall["damage"].as_f64().unwrap();
    assert!((speed - impact(5.0)).abs() < 1.2, "{fall}");
    assert!((50.0..85.0).contains(&damage), "{fall}");
    for (id, count) in [
        ("any", 1.0),
        ("who", 1.0),
        ("tagged", 1.0),
        ("other", 0.0),
        ("ghost", 0.0),
    ] {
        assert_eq!(var(&s, id), VarValue::Number(count), "{id}");
    }
    // The four that match fired in the tick of the fall, each once, and all well; the one
    // whose `who` names nothing fired badly, saying so.
    let then: Vec<&Value> = fired
        .iter()
        .filter(|f| f["tick"] == fall["tick"] && f["event"] == "fall")
        .collect();
    let mut names: Vec<&str> = then
        .iter()
        .filter(|f| f["ok"] == json!(true))
        .map(|f| f["trigger"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["any", "named", "tagged", "who"], "{fired:?}");
    let bad: Vec<&Value> = then
        .iter()
        .copied()
        .filter(|f| f["ok"] == json!(false))
        .collect();
    assert_eq!(bad.len(), 1, "{fired:?}");
    assert_eq!(bad[0]["trigger"], "ghost", "{fired:?}");
    let error = bad[0]["error"].as_str().unwrap();
    assert!(error.contains("Nobody") && error.contains("who"), "{error}");
    let said = run(&mut s, "sim.state", json!({}));
    let errors = said["trigger_errors"].as_array().unwrap();
    assert!(
        errors
            .iter()
            .any(|e| e["trigger"] == "ghost" && e["tick"] == fall["tick"]),
        "{errors:?}"
    );
    assert_eq!(s.current_world().find("Hurt").unwrap().0, jumper);
    assert!(s.current_world().find("Jumper").is_err());
    // Hurt by the landing, not down.
    let state = run(&mut s, "sim.state", json!({}));
    let hurt = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Hurt")
        .unwrap();
    assert!(
        ((100.0 - damage) - hurt["health"]["current"].as_f64().unwrap()).abs() < 1e-9,
        "{hurt}"
    );
    assert_eq!(hurt["health"]["down"], json!(false), "{hurt}");
    assert!(!events.iter().any(|e| e["event"] == "down"), "{events:?}");
}

#[test]
fn a_landing_nobody_feels_fires_no_fall_trigger() {
    let mut s = ledge_world();
    run(&mut s, "var.set", json!({"name": "hurts", "value": 0}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "any", "when": {"event": "fall"}, "once": false,
                "do": [{"command": "var.set", "params": {"name": "hurts", "add": 1}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    // A jump in place on the platform: it leaves the ground and lands at its jump speed,
    // slower than a fall hurts from.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Jumper", "jump": true}),
    );
    let (mut events, mut fired, mut reports) = stepped(&mut s, 3, "Jumper");
    // The button is let go of: a jump that is held repeats at every landing.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Jumper", "jump": false}),
    );
    let (more, fired_more, later) = stepped(&mut s, 150, "Jumper");
    events.extend(more);
    fired.extend(fired_more);
    reports.extend(later);
    assert!(
        reports.iter().any(|c| c["grounded"] == json!(false)),
        "it was in the air"
    );
    assert_eq!(reports.last().unwrap()["grounded"], json!(true));
    assert!(!events.iter().any(|e| e["event"] == "fall"), "{events:?}");
    assert!(fired.is_empty(), "{fired:?}");
    assert_eq!(var(&s, "hurts"), VarValue::Number(0.0));
}

#[test]
fn a_fall_into_deep_water_hurts_by_the_speed_the_body_entered_it_with() {
    let mut s = flat();
    run(
        &mut s,
        "water.add",
        json!({"name": "Pond", "level_m": 3.0, "outline": [[2, -20], [12, -20], [12, 20], [2, 20]]}),
    );
    // A non-swimmer with 100 health, 20 m up, 17 m above the water: it sinks to the bed, and
    // its landing hurts by the speed its feet crossed the surface with.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Diver", "position": [7, 20, 0], "components": [
            {"type": "character"}, {"type": "health"}]}),
    );
    run(&mut s, "var.set", json!({"name": "hurts", "value": 0}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "wet", "when": {"event": "fall", "who": "Diver"}, "once": false,
                "do": [{"command": "var.set", "params": {"name": "hurts", "add": 1}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    let (events, fired, reports) = stepped(&mut s, 400, "Diver");
    let falls: Vec<&Value> = events.iter().filter(|e| e["event"] == "fall").collect();
    assert_eq!(falls.len(), 1, "{events:?}");
    let fall = falls[0];
    // The speed of a 17 m drop, not of the landing on the bed 3 m lower.
    let speed = fall["speed_mps"].as_f64().unwrap();
    assert!(
        (speed - impact(17.0)).abs() <= ONE_TICK_MPS + 1e-9,
        "{fall}"
    );
    let damage = fall["damage"].as_f64().unwrap();
    assert!(
        ((FALL_DAMAGE_PER_MPS * (speed - WATER_SAFE_ENTRY_MPS)) - damage).abs() < 1e-9,
        "{fall}"
    );
    assert!((35.0..48.0).contains(&damage), "{fall}");
    // The state said that speed from the tick after the crossing until the landing, and no
    // longer: the same number every tick it was said.
    let entries: Vec<Option<f64>> = reports
        .iter()
        .map(|c| c.get("water_entry_mps").and_then(Value::as_f64))
        .collect();
    let said: Vec<usize> = (0..entries.len())
        .filter(|&i| entries[i].is_some())
        .collect();
    assert!(
        said.len() >= 4,
        "under the surface for some ticks: {said:?}"
    );
    assert!(
        said.iter()
            .all(|&i| (entries[i].unwrap_or(f64::NAN) - speed).abs() < 1e-9),
        "{entries:?}"
    );
    assert!(
        said.windows(2).all(|w| w[1] == w[0] + 1),
        "said tick after tick: {said:?}"
    );
    assert!(entries.last().is_some_and(|e| e.is_none()), "{entries:?}");
    assert!(!events.iter().any(|e| e["event"] == "down"), "{events:?}");
    assert_eq!(var(&s, "hurts"), VarValue::Number(1.0));
    let then: Vec<&str> = fired
        .iter()
        .filter(|f| f["tick"] == fall["tick"] && f["event"] == "fall")
        .map(|f| f["trigger"].as_str().unwrap())
        .collect();
    assert_eq!(then, ["wet"], "{fired:?}");
}
