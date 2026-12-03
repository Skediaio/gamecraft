//! Bleeding out through a session's commands (`docs/design/ballistics.md`, *Bleeding*): a
//! soldier whose thigh has `bleed_ml_per_min` is hit, the step's answer says `bleeding`,
//! `sim.state` lists what it has lost while it bleeds and the tick it will go down at, a
//! trigger on `bleeding` fires for its `$target`, the `down` at that tick says `cause: bleed`,
//! a journal replays it to the same hash, the fields round-trip, and what is refused names
//! the field.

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

/// A 5.56 with a steel tip that goes `depth` metres through tissue, on a post at `at` that
/// fires from `muzzle_height_m`, without spread.
fn add_gun(s: &mut Session, at: [f64; 3], muzzle_height_m: f64, depth: f64) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": at, "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "sound_range_m": 0, "diameter_mm": 5.7, "penetrator": 0.6,
            "tissue_depth_m": depth, "muzzle_height_m": muzzle_height_m}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A soldier with the hit zones `zones` at `at`, facing north, and a `health` of 1000 with
/// `blood` added (its volume and its down share).
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], zones: Value, blood: Value) -> u64 {
    let mut health = json!({"type": "health", "max": 1000, "current": 1000, "armor": 0});
    health
        .as_object_mut()
        .unwrap()
        .extend(blood.as_object().unwrap().clone());
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "character"}, health,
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

/// The right thigh of a standing body of 1.8 m: its axis 0.35 of the body's radius (0.3 m)
/// to the right, its capsule from 0.21 to 0.726 m up. A round at 0.4 m, 0.105 m to the
/// right, goes through its middle.
const THIGH_X_M: f64 = 0.105;
const THIGH_M: f64 = 0.4;

#[test]
fn a_soldier_wounded_in_a_zone_that_bleeds_goes_down_when_it_has_lost_its_share() {
    let mut s = Session::new(range());
    // 2000 mL/min; 5000 mL of blood, down at 0.05 of it: 250 mL in 7.5 s = 450 ticks.
    let gun = add_gun(&mut s, [THIGH_X_M, 0.0, 0.0], THIGH_M, 0.2);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([{"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
                "damage": 0.6, "limb": "leg_right", "bleed_ml_per_min": 2000}]),
        json!({"blood_volume_ml": 5000, "bleed_down_share": 0.05}),
    );
    // The document round-trips the fields.
    let listed = run(&mut s, "entity.get", json!({"id": target}));
    let components = listed["components"].as_array().unwrap();
    let health = components.iter().find(|c| c["type"] == "health").unwrap();
    assert_eq!(health["blood_volume_ml"], json!(5000.0), "{listed}");
    assert_eq!(health["bleed_down_share"], json!(0.05), "{listed}");
    let thigh = &components
        .iter()
        .find(|c| c["type"] == "hit_zones")
        .unwrap()["zones"][0];
    assert_eq!(thigh["bleed_ml_per_min"], json!(2000.0), "{listed}");
    assert!(thigh.get("bleed_above_j").is_none(), "{listed}");
    run(
        &mut s,
        "trigger.add",
        json!({"id": "struck", "when": {"event": "bleeding", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "$target", "name": "Doomed"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["zone"], "leg_right");
    assert!(events(&answer, "down").is_empty(), "{answer}");
    let [bleeding] = events(&answer, "bleeding")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*bleeding).clone(),
        json!({"tick": 1, "event": "bleeding", "who": gun, "target": target,
               "zone": "leg_right", "ml_per_min": 2000.0, "down_at_tick": 451}),
        "{answer}"
    );
    // The trigger on `bleeding` fired for `$target`.
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "struck")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], json!(true), "{answer}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": target}))["name"],
        "Doomed"
    );
    // The state says what it has lost, how fast, and when it will go down.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(c["blood_lost_ml"], json!(0.555), "{state}");
    assert_eq!(c["bleed_ml_per_min"], json!(2000.0), "{state}");
    assert_eq!(c["down_at_tick"], json!(451), "{state}");
    assert_eq!(c["health"]["down"], false, "{state}");
    // Seven and a half seconds on: 250 mL to the tick before, down from the tick itself.
    let answer = run(&mut s, "sim.step", json!({"ticks": 449}));
    assert_eq!(answer["tick"], json!(450), "{answer}");
    assert!(events(&answer, "down").is_empty(), "{answer}");
    let c = character(&answer, target);
    assert_eq!(c["blood_lost_ml"], json!(250.0), "{answer}");
    assert_eq!(c["health"]["down"], false, "{answer}");
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    let [down] = events(&answer, "down")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*down).clone(),
        json!({"tick": 451, "event": "down", "who": gun, "target": target, "zone": "leg_right",
               "delayed": true, "cause": "bleed"}),
        "{answer}"
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(c["health"]["down"], true, "{state}");
    assert!(c.get("down_at_tick").is_none(), "{state}");
    assert!(
        c.get("blood_lost_ml").is_none() && c.get("bleed_ml_per_min").is_none(),
        "{state}"
    );
    // A journal replays the shot and the bleeding to the same hash.
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(
        replay.session.current_world(),
        s.current_world(),
        "the replayed world is the recorded one"
    );
}

#[test]
fn what_is_refused_names_the_field() {
    let mut s = Session::new(range());
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0], json!([]), json!({}));
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "bleed_ml_per_min": 2001}]}}),
        &["components.hit_zones.zones[0].bleed_ml_per_min", "2000"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "bleed_ml_per_min": -1}]}}),
        &["components.hit_zones.zones[0].bleed_ml_per_min", "-1"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "bleed_above_j": 150}]}}),
        &[
            "components.hit_zones.zones[0].bleed_above_j",
            "bleed_ml_per_min",
        ],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "bleed_ml_per_min": 200,
             "bleed_above_j": -5}]}}),
        &["components.hit_zones.zones[0].bleed_above_j", "-5"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "health", "max": 100, "current": 100,
            "armor": 0, "blood_volume_ml": 0}}),
        &["health.blood_volume_ml", "above 0"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "health", "max": 100, "current": 100,
            "armor": 0, "bleed_down_share": 0.91}}),
        &["health.bleed_down_share", "0.9"],
    );
}
