//! Ischaemia through a session's commands (`docs/design/ballistics.md`, *Treatment and
//! healing*): the `ischaemia` block of a hit zone is set by a command and refused when it
//! says what it should not, `sim.state` lists what each limb remembers of the tourniquets on
//! it, the step's answer says `limb_lost` once, a trigger on it fires for its `$target`, and a
//! journal replays it all to the same hash.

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

/// A flat range of 512 m without wind.
fn range() -> World {
    let mut w = World::new("Range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A soldier with the hit zones `zones` at `at`, facing north, and a `health` of 1000.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], zones: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "character"}, {"type": "health", "max": 1000, "current": 1000, "armor": 0},
            {"type": "hit_zones", "zones": zones}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

fn events<'a>(answer: &'a Value, event: &str) -> Vec<&'a Value> {
    answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == event)
        .collect()
}

fn character(answer: &Value, id: u64) -> &Value {
    answer["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id))
        .unwrap_or_else(|| panic!("{answer}"))
}

/// Where a medic stands from the one it treats: within its reach of 2 m.
const MEDIC_X_M: f64 = 1.5;

/// A right thigh whose limb suffers after 60 s without blood and is lost after 180 s.
fn ischaemic_thigh() -> Value {
    json!({"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
           "damage": 0.6, "limb": "leg_right",
           "ischaemia": {"suffers_after_s": 60, "lost_after_s": 180}})
}

#[test]
fn a_tourniquet_left_on_costs_the_limb_its_function_and_then_the_limb() {
    let mut s = Session::new(range());
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([ischaemic_thigh()]),
    );
    let medic = add_soldier(&mut s, "Medic", [MEDIC_X_M, 0.0, -10.0], json!([]));
    // The trigger on `limb_lost` renames the medic that saw it (the event has no `$who`).
    run(
        &mut s,
        "trigger.add",
        json!({"id": "lost", "when": {"event": "limb_lost", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "Medic", "name": "SawIt"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    // One tick for the bodies to settle on the ground; the tourniquet is asked for in tick 1
    // and on from the start of tick 2: by the end of tick t the limb was t - 1 ticks without
    // blood. Nothing of it shows before.
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let before = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&before, target);
    assert!(c.get("ischaemia").is_none(), "{before}");
    assert!(c.get("limbs").is_none(), "{before}");
    // A tourniquet in no time.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": target, "zone": "leg_right",
               "kind": "tourniquet", "duration_s": 0.0}}),
    );
    // Sixty seconds: nothing lost yet, and the count is there to see.
    let answer = run(&mut s, "sim.step", json!({"ticks": 3600}));
    assert_eq!(answer["tick"], json!(3601), "{answer}");
    let c = character(&answer, target);
    assert_eq!(
        c["ischaemia"],
        json!([{"limb": "leg_right", "zone": "leg_right", "without_blood_s": 60.0,
                "function": 1.0, "lost": false}]),
        "{answer}"
    );
    assert!(c.get("limbs").is_none(), "sound still: {answer}");
    // Two minutes: half the function.
    let answer = run(&mut s, "sim.step", json!({"ticks": 3600}));
    let c = character(&answer, target);
    assert_eq!(
        c["ischaemia"],
        json!([{"limb": "leg_right", "zone": "leg_right", "without_blood_s": 120.0,
                "function": 0.5, "lost": false}]),
        "{answer}"
    );
    assert_eq!(
        c["limbs"],
        json!({"arm_left": 1.0, "arm_right": 1.0, "leg_left": 1.0, "leg_right": 0.5}),
        "{answer}"
    );
    assert!(events(&answer, "limb_lost").is_empty(), "{answer}");
    // Three minutes: lost, said once; the trigger fired.
    let answer = run(&mut s, "sim.step", json!({"ticks": 3600}));
    assert_eq!(answer["tick"], json!(10801), "{answer}");
    let lost = events(&answer, "limb_lost");
    assert_eq!(lost.len(), 1, "{answer}");
    assert_eq!(
        (*lost[0]).clone(),
        json!({"tick": 10801, "event": "limb_lost", "target": target, "limb": "leg_right",
               "zone": "leg_right", "without_blood_s": 180.0}),
        "{answer}"
    );
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "lost")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], json!(true), "{answer}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": medic}))["name"],
        "SawIt"
    );
    let c = character(&answer, target);
    assert_eq!(
        c["ischaemia"],
        json!([{"limb": "leg_right", "zone": "leg_right", "without_blood_s": 180.0,
                "function": 0.0, "lost": true}]),
        "{answer}"
    );
    assert_eq!(
        c["limbs"],
        json!({"arm_left": 1.0, "arm_right": 1.0, "leg_left": 1.0, "leg_right": 0.0,
               "lost": ["leg_right"]}),
        "{answer}"
    );
    // On and on: said once, the count goes on.
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert!(events(&answer, "limb_lost").is_empty(), "{answer}");
    assert_eq!(
        character(&answer, target)["ischaemia"][0]["without_blood_s"],
        json!(181.0),
        "{answer}"
    );
    // A journal replays it all to the same hash.
    let live = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, live.as_str().unwrap());
}

#[test]
fn a_block_that_says_what_it_should_not_is_refused_by_a_command_naming_the_field() {
    let mut s = Session::new(range());
    // Lost before it suffers.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "position": [3.0, 0.0, -10.0], "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "leg_right", "from": 0.05, "to": 0.47,
             "radius": 0.4, "limb": "leg_right",
             "ischaemia": {"suffers_after_s": 7200, "lost_after_s": 3600}}]}]}),
        &[
            "zones[0].ischaemia.lost_after_s",
            "3600",
            "suffers_after_s",
            "7200",
        ],
    );
    // A number that is no time at all.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "position": [3.0, 0.0, -10.0], "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "leg_right", "from": 0.05, "to": 0.47,
             "radius": 0.4, "limb": "leg_right",
             "ischaemia": {"suffers_after_s": 0, "lost_after_s": 3600}}]}]}),
        &["zones[0].ischaemia.suffers_after_s", "86400"],
    );
    // On a zone that is no limb's.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "position": [3.0, 0.0, -10.0], "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "thorax", "from": 0.70, "to": 0.86,
             "radius": 0.63,
             "ischaemia": {"suffers_after_s": 60, "lost_after_s": 180}}]}]}),
        &["zones[0].ischaemia", "limb", "thorax"],
    );
    // While playing, on the running world.
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([ischaemic_thigh()]),
    );
    run(&mut s, "sim.start", json!({}));
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            ischaemic_thigh(),
            {"name": "pelvis", "from": 0.50, "to": 0.58, "radius": 0.57,
             "ischaemia": {"suffers_after_s": 60, "lost_after_s": 180}}]}}),
        &["zones[1].ischaemia", "limb", "pelvis"],
    );
}
