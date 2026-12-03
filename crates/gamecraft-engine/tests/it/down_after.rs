//! Delayed incapacitation through a session's commands (`docs/design/ballistics.md`,
//! *Bodies*): a soldier whose thorax has `down_after_s` is hit, the step's answer says
//! `wounded`, `sim.state` lists `down_at_tick` while the clock runs, a trigger on `wounded`
//! fires for its `$target` and survives the take-over of that, ten seconds later the `down`
//! event is `delayed`, a journal replays it to the same hash, a zone's `down_above_j` still
//! wins, and what is refused names the field.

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

/// The default row of the `thorax` with `more` added: a zone of the component replaces a
/// default of the same name as a whole, so a clock is added to the default's numbers.
fn thorax(more: Value) -> Value {
    let mut zone =
        json!({"name": "thorax", "from": 0.70, "to": 0.86, "radius": 0.63, "down_above_j": 2500});
    zone.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    zone
}

/// The default row of the `head` with `more` added.
fn head(more: Value) -> Value {
    let mut zone = json!({"name": "head", "from": 0.86, "to": 1.0, "radius": 0.40, "damage": 4, "down_above_j": 80});
    zone.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    zone
}

/// A soldier with the hit zones `zones` at `at`, facing south (towards a gun at the origin).
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], zones: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health"},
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

/// The thorax of a standing body of 1.8 m: a sphere at the middle of its band.
const THORAX_M: f64 = 1.404;
/// The head.
const HEAD_M: f64 = 1.674;

#[test]
fn a_soldier_wounded_in_a_zone_with_down_after_fights_on_and_is_downed_delayed() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0], THORAX_M, 0.25);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([thorax(json!({"down_after_s": 10}))]),
    );
    // The document round-trips the clock: the whole row, as it replaces the default.
    let listed = run(&mut s, "entity.get", json!({"id": target}));
    assert_eq!(
        listed["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "hit_zones")
            .unwrap()["zones"],
        json!([{"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "down_above_j": 2500.0,
                 "down_after_s": 10.0}]),
        "{listed}"
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "struck", "when": {"event": "wounded", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "$target", "name": "Doomed"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["zone"], "thorax");
    assert!(events(&answer, "down").is_empty(), "{answer}");
    let [wounded] = events(&answer, "wounded")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*wounded).clone(),
        json!({"tick": 1, "event": "wounded", "who": gun, "target": target, "zone": "thorax",
               "down_at_tick": 601}),
        "{answer}"
    );
    // The trigger on `wounded` fired for `$target`; the take-over of the rename kept the clock.
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "struck")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], true, "{answer}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": target}))["name"],
        "Doomed"
    );
    // The state says when it will go down; it is not down, and nothing else of it changed.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(c["down_at_tick"], json!(601), "{state}");
    assert_eq!(c["health"]["down"], false, "{state}");
    assert!(c.get("limbs").is_none(), "{state}");
    // Ten seconds on, to the tick: down from the start of it, by the clock.
    let answer = run(&mut s, "sim.step", json!({"ticks": 599}));
    assert_eq!(answer["tick"], json!(600), "{answer}");
    assert!(events(&answer, "down").is_empty(), "{answer}");
    assert_eq!(
        character(&answer, target)["down_at_tick"],
        json!(601),
        "{answer}"
    );
    assert_eq!(
        character(&answer, target)["health"]["down"],
        false,
        "{answer}"
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    let [down] = events(&answer, "down")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*down).clone(),
        json!({"tick": 601, "event": "down", "who": gun, "target": target, "zone": "thorax",
               "delayed": true}),
        "{answer}"
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(c["health"]["down"], true, "{state}");
    assert!(c.get("down_at_tick").is_none(), "{state}");
    // A journal replays the shot and the clock to the same hash.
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
fn the_rule_that_downs_at_once_wins_and_no_clock_is_said() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0], HEAD_M, 0.2);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([head(json!({"down_after_s": 10}))]),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert!(events(&answer, "wounded").is_empty(), "{answer}");
    let [down] = events(&answer, "down")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*down).clone(),
        json!({"tick": 1, "event": "down", "who": gun, "target": target, "zone": "head"}),
        "no `delayed` for a down by the hit itself: {answer}"
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        character(&state, target).get("down_at_tick").is_none(),
        "{state}"
    );
}

#[test]
fn what_is_refused_names_the_field() {
    let mut s = Session::new(range());
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0], json!([]));
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "down_after_s": 0}]}}),
        &["components.hit_zones.zones[0].down_after_s", "above 0"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "down_after_s": 3601}]}}),
        &["components.hit_zones.zones[0].down_after_s", "3600"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "down_after_above_j": 150}]}}),
        &[
            "components.hit_zones.zones[0].down_after_above_j",
            "down_after_s",
        ],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "down_after_s": 10,
             "down_after_above_j": -5}]}}),
        &["components.hit_zones.zones[0].down_after_above_j", "-5"],
    );
}
