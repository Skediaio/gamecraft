//! Reperfusion through a session's commands (`docs/design/ballistics.md`, *Reperfusion*): the
//! `reperfusion` block of a hit zone's `ischaemia` is set by a command and refused when it says
//! what it should not, `sim.state` lists what a release of each limb would cost now, the
//! step's answer says `reperfused` when the tourniquet came off, a trigger on it fires for its
//! `$target`, and a journal replays it all to the same hash.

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

/// Someone with the hit zones `zones` beside the defaults at `at`, facing north, and a
/// `health` of `max`.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], zones: Value, max: f64) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "character"}, {"type": "health", "max": max, "current": max, "armor": 0},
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

/// A right thigh whose limb suffers after an hour without blood and is lost after two, and
/// whose release costs the body nothing for 60 s, then a straight line to half its health at
/// 120 s, and no more.
fn loaded_thigh() -> Value {
    json!({"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
           "damage": 0.6, "limb": "leg_right",
           "ischaemia": {"suffers_after_s": 3600, "lost_after_s": 7200,
                         "reperfusion": {"above_s": 60, "worst_at_s": 120, "takes": 0.5}}})
}

/// The tourniquet the `Medic` puts on (or, with `remove`, takes off) the right thigh of
/// `target`, in no time.
fn tourniquet(s: &mut Session, target: u64, remove: bool) {
    run(
        s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": target, "zone": "leg_right",
               "kind": "tourniquet", "duration_s": 0.0, "remove": remove}}),
    );
}

#[test]
fn a_release_costs_the_body_what_its_block_says_and_sim_state_shows_what_it_would_cost_now() {
    let mut s = Session::new(range());
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([loaded_thigh()]),
        1000.0,
    );
    let medic = add_soldier(&mut s, "Medic", [MEDIC_X_M, 0.0, -10.0], json!([]), 1000.0);
    // The trigger on `reperfused` for its `$target` renames the medic that saw it.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "back", "when": {"event": "reperfused", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "Medic", "name": "SawIt"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    // One tick for the bodies to settle on the ground; the tourniquet is asked for in tick 1
    // and on from the start of tick 2: by the end of tick t the limb was t - 1 ticks without
    // blood. Nothing of it shows before.
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let before = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&before, target);
    assert!(c.get("reperfusion").is_none(), "{before}");
    assert_eq!(c["health"]["current"], json!(1000.0), "{before}");
    tourniquet(&mut s, target, false);
    // A minute and a half: nothing paid yet, and the load is there with what a release would
    // take now: a quarter of the way to the worst, an eighth of the health.
    let answer = run(&mut s, "sim.step", json!({"ticks": 5400}));
    assert_eq!(answer["tick"], json!(5401), "{answer}");
    let c = character(&answer, target);
    assert_eq!(
        c["reperfusion"],
        json!([{"limb": "leg_right", "zone": "leg_right", "without_blood_s": 90.0,
                "damage": 250.0}]),
        "{answer}"
    );
    assert_eq!(c["health"]["current"], json!(1000.0), "{answer}");
    assert!(events(&answer, "reperfused").is_empty(), "{answer}");
    // Off: said in the tick it is done in, with who took it off, and paid at once.
    tourniquet(&mut s, target, true);
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(answer["tick"], json!(5402), "{answer}");
    let said = events(&answer, "reperfused");
    assert_eq!(said.len(), 1, "{answer}");
    assert_eq!(
        (*said[0]).clone(),
        json!({"tick": 5402, "event": "reperfused", "who": medic, "target": target,
               "limb": "leg_right", "zone": "leg_right", "without_blood_s": 90.0,
               "damage": 250.0}),
        "{answer}"
    );
    let c = character(&answer, target);
    assert_eq!(
        c["health"],
        json!({"max": 1000.0, "current": 750.0, "armor": 0.0, "down": false}),
        "{answer}"
    );
    assert!(c.get("reperfusion").is_none(), "no load any more: {answer}");
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "back")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], json!(true), "{answer}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": medic}))["name"],
        "SawIt"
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
    let say = |reperfusion: Value| {
        json!({"name": "Bad", "position": [3.0, 0.0, -10.0], "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "leg_right", "from": 0.05, "to": 0.47,
             "radius": 0.4, "limb": "leg_right",
             "ischaemia": {"suffers_after_s": 3600, "lost_after_s": 7200,
                           "reperfusion": reperfusion}}]}]})
    };
    // The worst before the first cost.
    refuse(
        &mut s,
        "entity.add",
        say(json!({"above_s": 120, "worst_at_s": 60, "takes": 0.5})),
        &[
            "zones[0].ischaemia.reperfusion.worst_at_s",
            "60",
            "ischaemia.reperfusion.above_s",
            "120",
        ],
    );
    // More than the whole health.
    refuse(
        &mut s,
        "entity.add",
        say(json!({"above_s": 60, "worst_at_s": 120, "takes": 1.5})),
        &["zones[0].ischaemia.reperfusion.takes", "1.5", "at most 1"],
    );
    // A number that is no time at all.
    refuse(
        &mut s,
        "entity.add",
        say(json!({"above_s": 0, "worst_at_s": 120, "takes": 0.5})),
        &["zones[0].ischaemia.reperfusion.above_s", "86400"],
    );
    // A field the block does not have.
    refuse(
        &mut s,
        "entity.add",
        say(json!({"above_s": 60, "worst_at_s": 120, "takes": 0.5, "per_hour": 0.1})),
        &["per_hour"],
    );
    // While playing, on the running world.
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([loaded_thigh()]),
        100.0,
    );
    run(&mut s, "sim.start", json!({}));
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "limb": "leg_right",
             "ischaemia": {"suffers_after_s": 3600, "lost_after_s": 7200,
                           "reperfusion": {"above_s": 60, "worst_at_s": 120, "takes": -1}}},
            {"name": "pelvis", "from": 0.50, "to": 0.58, "radius": 0.57}]}}),
        &["zones[0].ischaemia.reperfusion.takes"],
    );
}

#[test]
fn the_catalog_documents_the_block() {
    let mut s = Session::new(range());
    let listed = run(&mut s, "component.list", json!({}));
    let text = listed.to_string();
    assert!(
        text.contains("reperfusion?: {above_s, worst_at_s, takes}"),
        "{text}"
    );
}
