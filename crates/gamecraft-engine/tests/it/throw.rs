//! Taking a rigid body in the hands and throwing it (`docs/design/physics.md`, *Pick up and
//! throw*): `body.pick_up`, `body.put_down` and `body.throw` while playing, with a sentence for
//! every refusal; `sim.input` does the same as a person plays (`interact`, and the primary
//! action held and let go); `sim.state` shows what a character holds and its charge; triggers
//! fire on `picked_up`, `put_down` and `thrown`; a script reads `held`; a launcher fires
//! nothing while it holds a body; the journal records it all and replays to the same hash.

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
use gamecraft_project::hud::{HudCatalog, HudEntry, Profile};
use gamecraft_world::{VarValue, World};
use serde_json::{Value, json};
use std::sync::Arc;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A flat yard with a thrower at the origin facing north (a `throw` block, the engine's
/// numbers, and a launcher), a ball of 10 kg in its reach and a crate of 30 kg beside it.
/// Not playing yet.
fn yard() -> Session {
    let mut s = Session::new(World::new("yard", 7));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Thrower", "at": [0, 0], "components": [
            {"type": "character", "throw": {}}, {"type": "launcher", "rate_s": 1},
            {"type": "tags", "tags": ["player"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Ball", "position": [0.3, 0, -0.8], "components": [
            {"type": "shape", "kind": "sphere", "size": [0.4, 0.4, 0.4]},
            {"type": "body", "mass_kg": 10}]}),
    );
    run(
        "entity.add",
        json!({"name": "Crate", "position": [-0.4, 0, -0.9], "components": [
            {"type": "shape", "kind": "box", "size": [0.6, 0.6, 0.6]},
            {"type": "body", "mass_kg": 30}]}),
    );
    s
}

fn playing() -> Session {
    let mut s = yard();
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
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

fn var(s: &Session, name: &str) -> VarValue {
    s.current_world().vars[name].clone()
}

#[test]
fn the_three_commands_work_while_playing_and_refuse_before_with_a_sentence() {
    let mut s = yard();
    refuse(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
        &["no simulation is running"],
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    // The crate is too heavy: the sentence names the mass and the limit.
    refuse(
        &mut s,
        "body.pick_up",
        json!({"entity": "Crate", "by": "Thrower"}),
        &["30 kg", "20 kg", "character.throw.max_mass_kg"],
    );
    refuse(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball"}),
        &["missing `by`"],
    );
    refuse(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Nowhere"}),
        &["Nowhere"],
    );
    // Pick up: the answer and `sim.state` say what it holds.
    let r = run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
    );
    assert_eq!(r["body"], 2, "{r}");
    assert_eq!(r["by"], 1, "{r}");
    assert_eq!(r["held"]["body"], 2, "{r}");
    assert_eq!(r["held"]["charge"], 0.0, "{r}");
    assert_eq!(r["held"]["speed_mps"], 5.0, "{r}");
    let state = run(&mut s, "sim.state", json!({}));
    let held = character(&state, "Thrower")["held"].clone();
    assert_eq!(held["body"], 2, "{held}");
    assert_eq!(held["ticks"], 0, "{held}");
    assert!(character(&state, "Crate").get("held").is_none());
    // Already holding: refused, and the ball is in the thrower's hands for anybody else.
    refuse(
        &mut s,
        "body.pick_up",
        json!({"entity": "Crate", "by": "Thrower"}),
        &["already holds entity 2"],
    );
    // Throw at half a charge: 11.5 m/s, up by the bias, from where it was held.
    let r = run(
        &mut s,
        "body.throw",
        json!({"entity": "Ball", "charge": 0.5}),
    );
    assert!(
        (r["speed_mps"].as_f64().unwrap() - 11.5).abs() < 1e-9,
        "{r}"
    );
    assert!((r["from"][1].as_f64().unwrap() - 1.25).abs() < 1e-9, "{r}");
    assert!(
        (r["velocity_mps"][2].as_f64().unwrap() + 11.5 * 0.984_807_753).abs() < 1e-6,
        "{r}"
    );
    assert!(
        character(&run(&mut s, "sim.state", json!({})), "Thrower")
            .get("held")
            .is_none()
    );
    refuse(
        &mut s,
        "body.throw",
        json!({"entity": "Ball"}),
        &["nobody's hands"],
    );
    refuse(
        &mut s,
        "body.throw",
        json!({"entity": "Crate", "charge": 2}),
        &["`charge` is 2", "0 (a tap) to 1"],
    );
    // The crate stays too heavy, and is in nobody's hands.
    refuse(
        &mut s,
        "body.pick_up",
        json!({"entity": "Crate", "by": "Thrower"}),
        &["30 kg", "20 kg"],
    );
    refuse(
        &mut s,
        "body.put_down",
        json!({"entity": "Crate"}),
        &["nobody's hands"],
    );
    // A character without the block takes nothing.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Bystander", "at": [1.5, -1.5], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    refuse(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Bystander"}),
        &["no `throw` block"],
    );
}

#[test]
fn the_input_takes_and_throws_as_a_person_plays_and_the_state_shows_the_charge() {
    let mut s = playing();
    // A press of `interact` takes the nearest light body in reach.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "interact": true}),
    );
    let r = run(&mut s, "sim.step", json!({"ticks": 1}));
    let picked: Vec<Value> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "picked_up")
        .cloned()
        .collect();
    assert_eq!(picked.len(), 1, "{r}");
    assert_eq!(picked[0]["who"], 1);
    assert_eq!(picked[0]["target"], 2);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "interact": false, "fire": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    let held = character(&run(&mut s, "sim.state", json!({})), "Thrower")["held"].clone();
    assert_eq!(held["ticks"], 30, "{held}");
    assert!(
        (held["charge"].as_f64().unwrap() - 0.5).abs() < 1e-12,
        "{held}"
    );
    assert!(
        (held["speed_mps"].as_f64().unwrap() - 11.5).abs() < 1e-12,
        "{held}"
    );
    // Letting the primary action go throws the ball: the event says how fast.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "fire": false}),
    );
    let r = run(&mut s, "sim.step", json!({"ticks": 1}));
    let thrown: Vec<Value> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "thrown")
        .cloned()
        .collect();
    assert_eq!(thrown.len(), 1, "{r}");
    assert_eq!(thrown[0]["who"], 1);
    assert_eq!(thrown[0]["target"], 2);
    assert!(
        (thrown[0]["speed_mps"].as_f64().unwrap() - 11.5).abs() < 1e-9,
        "{thrown:?}"
    );
    assert!(
        character(&run(&mut s, "sim.state", json!({})), "Thrower")
            .get("held")
            .is_none()
    );
    // A second press on nothing in reach does nothing: no event, no problem.
    run(&mut s, "sim.step", json!({"ticks": 120}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "interact": true}),
    );
    let r = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(
        r["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["event"] != "picked_up" && e["event"] != "put_down"),
        "{r}"
    );
    let state = run(&mut s, "sim.state", json!({}));
    assert!(state["problems"].as_array().unwrap().is_empty(), "{state}");
}

#[test]
fn a_launcher_fires_nothing_while_a_body_is_in_the_hands() {
    let mut s = playing();
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
    );
    // The primary action charges the throw; no shot comes of it.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "fire": true}),
    );
    let r = run(&mut s, "sim.step", json!({"ticks": 10}));
    assert!(
        r["shots"].as_array().unwrap().is_empty(),
        "no shot while it holds: {r}"
    );
    // Put down: the same hold fires the launcher.
    run(&mut s, "body.put_down", json!({"entity": "Ball"}));
    let r = run(&mut s, "sim.step", json!({"ticks": 10}));
    assert!(
        !r["shots"].as_array().unwrap().is_empty(),
        "it fires with empty hands: {r}"
    );
}

#[test]
fn triggers_fire_on_picked_up_put_down_and_thrown_with_who_and_target() {
    let mut s = yard();
    for name in ["taken", "down", "flung", "said"] {
        run(&mut s, "var.set", json!({"name": name, "value": 0}));
    }
    run(
        &mut s,
        "trigger.add",
        json!({"id": "took", "once": false, "when": {"event": "picked_up", "who": "tag:player", "target": "Ball"},
                "do": [{"command": "var.set", "params": {"name": "taken", "add": 1}},
                       {"command": "message.show", "params": {"text": "Got $target", "to": "$who", "seconds": 1}}]}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "dropped", "once": false, "when": {"event": "put_down"},
                "do": [{"command": "var.set", "params": {"name": "down", "add": 1}}]}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "threw", "once": false, "when": {"event": "thrown", "target": "Crate"},
                "do": [{"command": "var.set", "params": {"name": "flung", "add": 1}}]}),
    );
    // A trigger cannot act on the simulation: the three commands are not among its own.
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "hands-off", "when": {"event": "picked_up"},
                "do": [{"command": "body.put_down", "params": {"entity": "$target"}}]}),
        &["play command cannot run in a trigger"],
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(var(&s, "taken"), VarValue::Number(1.0));
    // A press puts it down.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "interact": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "interact": false}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        var(&s, "down"),
        VarValue::Number(1.0),
        "put down by the press"
    );
    assert!(
        character(&run(&mut s, "sim.state", json!({})), "Thrower")
            .get("held")
            .is_none()
    );
    // The crate passes the block's limit once the limit is raised; a press puts it down.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Thrower", "component": {"type": "character", "throw": {"max_mass_kg": 50}}}),
    );
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Crate", "by": "Thrower"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        var(&s, "taken"),
        VarValue::Number(1.0),
        "the crate is not the ball"
    );
    assert_eq!(var(&s, "down"), VarValue::Number(1.0));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "interact": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "interact": false}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        var(&s, "down"),
        VarValue::Number(2.0),
        "the crate, put down"
    );
    // The ball left the hands by the throw: no put_down for it, and the throw counts.
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
    );
    run(&mut s, "body.throw", json!({"entity": "Ball"}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        var(&s, "down"),
        VarValue::Number(2.0),
        "a throw is not a put_down"
    );
    assert_eq!(
        var(&s, "flung"),
        VarValue::Number(0.0),
        "the ball is not the crate"
    );
    let state = run(&mut s, "sim.state", json!({}));
    assert!(
        state["trigger_errors"].as_array().unwrap().is_empty(),
        "{state}"
    );
}

#[test]
fn a_script_reads_what_a_character_holds() {
    let mut s = yard();
    run(&mut s, "var.set", json!({"name": "in_hands", "value": -1}));
    run(
        &mut s,
        "var.set",
        json!({"name": "is_ball", "value": false}),
    );
    // `id` names a body for a comparison with `held`, as a judge does that must not count a
    // ball in the thrower's hands as thrown.
    run(
        &mut s,
        "script.add",
        json!({
            "id": "watch-hands",
            "when": {"event": "tick", "period_ticks": 1},
            "source": r#"emit("var.set", #{name: "in_hands", value: held("Thrower")});
        emit("var.set", #{name: "is_ball", value: held("Thrower") == id("Ball")});"#
        }),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 5}));
    assert_eq!(var(&s, "in_hands"), VarValue::Number(0.0));
    // A comparison is a boolean.
    assert_eq!(var(&s, "is_ball"), VarValue::Bool(false), "nothing held");
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 3}));
    assert_eq!(var(&s, "in_hands"), VarValue::Number(2.0));
    assert_eq!(var(&s, "is_ball"), VarValue::Bool(true), "the ball is held");
    run(&mut s, "body.throw", json!({"entity": "Ball"}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    assert_eq!(var(&s, "in_hands"), VarValue::Number(0.0));
    assert_eq!(var(&s, "is_ball"), VarValue::Bool(false));
    // `expr.check` lists the function.
    let checked = run(
        &mut s,
        "expr.check",
        json!({"source": "held(\"Thrower\") == 2"}),
    );
    assert_eq!(checked["ok"], true, "{checked}");
}

#[test]
fn the_journal_records_the_three_commands_and_replays_to_the_same_hash() {
    let mut s = playing();
    let step = |s: &mut Session, ticks: u32| run(s, "sim.step", json!({"ticks": ticks}));
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "fire": true, "pitch_deg": 15}),
    );
    step(&mut s, 40);
    // Thrown by the command at the charge it has; it lands a few metres on.
    run(
        &mut s,
        "body.throw",
        json!({"entity": "Ball", "charge": 0.5}),
    );
    step(&mut s, 120);
    // Brought back within reach, taken again and put down by the commands.
    run(
        &mut s,
        "body.teleport",
        json!({"entity": "Ball", "position": [0.3, 0.0, -0.8]}),
    );
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
    );
    run(&mut s, "body.put_down", json!({"entity": "Ball"}));
    let end = step(&mut s, 30);
    let journal = s.journal().expect("a journal while playing");
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "sim.step",
            "body.pick_up",
            "sim.input",
            "sim.step",
            "body.throw",
            "sim.step",
            "body.teleport",
            "body.pick_up",
            "body.put_down",
            "sim.step"
        ],
        "the three commands are recorded, in order"
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(replay.hash, end["hash"].as_str().unwrap());
}

/// The widget of `kind` in what `hud.state` shows for the thrower in the `hands` profile.
fn hud_widget(s: &mut Session, kind: &str) -> Value {
    let state = run(
        s,
        "hud.state",
        json!({"for": "Thrower", "profile": "hands"}),
    );
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["kind"] == kind)
        .cloned()
        .unwrap_or_else(|| panic!("no {kind} widget in {state}"))
}

#[test]
fn the_hud_shows_what_is_held_how_far_it_is_charged_and_where_it_would_go() {
    let mut s = yard();
    let profile = Profile::parse(
        &json!({"gamecraft_hud": 1, "id": "hands", "widgets": [
            {"kind": "text", "bind": "held.body", "format": "In hands: {}"},
            {"kind": "bar", "bind": "throw.charge", "range": [0, 1], "length": 0.2},
            {"kind": "arc", "bind": "throw.arc", "color": [1, 0.8, 0.2, 0.9]},
            {"kind": "text", "bind": "held.item", "format": "{}"}
        ]})
        .to_string(),
        "hands.json",
    )
    .unwrap();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(profile),
            pack: Some("yard".into()),
        }],
        default: Some("hands".into()),
    });
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    // Empty hands: every binding reads null and nothing of it is drawn.
    for kind in ["text", "bar", "arc"] {
        let w = hud_widget(&mut s, kind);
        assert!(!w["drawn"].as_bool().unwrap(), "{kind}: {w}");
        assert!(w["value"].is_null(), "{kind}: {w}");
        assert!(w.get("points").is_none(), "{kind}: {w}");
    }
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Ball", "by": "Thrower"}),
    );
    let text = hud_widget(&mut s, "text");
    assert_eq!(text["value"], "Ball", "{text}");
    assert_eq!(text["text"], "In hands: Ball", "{text}");
    assert!(text["drawn"].as_bool().unwrap(), "{text}");
    let bar = hud_widget(&mut s, "bar");
    assert_eq!(bar["value"], 0.0, "{bar}");
    assert!(
        bar["drawn"].as_bool().unwrap(),
        "an empty bar is its track: {bar}"
    );
    assert_eq!(bar["strength"], 0.0, "{bar}");
    // The arc starts where the body is held and lands a few metres on.
    let arc = hud_widget(&mut s, "arc");
    assert!(arc["drawn"].as_bool().unwrap(), "{arc}");
    let points = arc["points"].as_array().unwrap();
    assert!(points.len() >= 3, "{arc}");
    let first = points[0].as_array().unwrap();
    assert!(
        (first[1].as_f64().unwrap() - 1.25).abs() < 1e-9,
        "{first:?}"
    );
    let last = points.last().unwrap().as_array().unwrap();
    assert!(
        last[1].as_f64().unwrap() <= 0.2 + 0.4 && last[2].as_f64().unwrap() < -3.0,
        "{last:?}"
    );
    // The charge climbs while the primary action is held, and the arc reaches further.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Thrower", "fire": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let bar = hud_widget(&mut s, "bar");
    assert!((bar["value"].as_f64().unwrap() - 1.0).abs() < 1e-9, "{bar}");
    assert!(
        (bar["strength"].as_f64().unwrap() - 1.0).abs() < 1e-9,
        "{bar}"
    );
    assert!(bar["drawn"].as_bool().unwrap(), "{bar}");
    let far = hud_widget(&mut s, "arc")["points"]
        .as_array()
        .unwrap()
        .len();
    assert!(
        far > points.len(),
        "{far} points at a full charge against {points:?}"
    );
}
