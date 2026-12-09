//! Incapacitation through a session's commands (`docs/design/ballistics.md`, *Down, revive and
//! die*): a `health` whose `incapacitation` block is on makes a character that goes down down
//! and alive on a clock; `sim.input` with `treat.item` revives it, `sim.state` lists the clock,
//! the clock running out gives a `died` event, a trigger fires for a `died` and for a `revived`
//! event, the catalog describes the block and the revive, and what is refused names the field
//! and changes nothing.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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

/// A gun on a post at [0, 0, 0] firing level along the body's axis from a metre up: a round
/// of 170 health points at 10 m, enough to bring a body of 100 down at once.
fn add_gun(s: &mut Session) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": [0.0, 0.0, 0.0], "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.1,
            "sound_range_m": 0, "diameter_mm": 5.7, "penetrator": 0.6,
            "tissue_depth_m": 0.2, "muzzle_height_m": 1.0}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A gun on a post at `at`, as the one above, by name.
fn add_gun_at(s: &mut Session, name: &str, at: [f64; 3]) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.1,
            "sound_range_m": 0, "diameter_mm": 5.7, "penetrator": 0.6,
            "tissue_depth_m": 0.2, "muzzle_height_m": 1.0}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A soldier by name at `at`, a plain capsule with `health`.
fn add_body_at(s: &mut Session, name: &str, at: [f64; 3], health: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "character"}, health]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// The target at [0, 0, -10], with `health`, a plain capsule.
fn add_target(s: &mut Session, health: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": "Target", "position": [0.0, 0.0, -10.0], "components": [
            {"type": "character"}, health]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A health of 100 with the block on: down and alive for ten seconds, brought back with three
/// tenths of its health.
fn down_and_alive() -> Value {
    json!({"type": "health", "max": 100, "current": 100, "armor": 0,
           "incapacitation": {"enabled": true, "bleed_out_s": 10, "revive_health": 0.3}})
}

/// A medic within reach of the target (1.5 m beside it) carrying a kit with a revive that
/// takes six seconds.
fn add_medic(s: &mut Session) -> (u64, u64) {
    let reviver = run(
        s,
        "entity.add",
        json!({"name": "Reviver", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "revive", "duration_s": 6}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let medic = run(
        s,
        "entity.add",
        json!({"name": "Medic", "position": [1.5, 0.0, -10.0], "components": [
            {"type": "character"},
            {"type": "health", "max": 1000, "current": 1000, "armor": 0},
            {"type": "container", "slots": [{"name": "kit", "items": [reviver]}]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    (medic, reviver)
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

/// What the medic's kit holds.
fn kit(s: &mut Session, medic: u64) -> Vec<Value> {
    let entity = run(s, "entity.get", json!({"id": medic}));
    entity["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "container")
        .flat_map(|c| c["slots"].as_array().unwrap().iter())
        .flat_map(|slot| slot["items"].as_array().cloned().unwrap_or_default())
        .collect()
}

#[test]
fn a_character_down_and_alive_is_revived_through_a_command_and_its_clock_is_listed() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    let target = add_target(&mut s, down_and_alive());
    let (medic, reviver) = add_medic(&mut s);
    // A trigger on `revived` renames the one that was brought back.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "back", "when": {"event": "revived", "who": "Medic", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "$target", "name": "Back"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    let [down] = events(&answer, "down")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*down).clone(),
        json!({"tick": 1, "event": "down", "who": gun, "target": target}),
        "{answer}"
    );
    // Down and alive: its clock is listed, the health says down.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(
        c["health"],
        json!({"max": 100.0, "current": 0.0, "armor": 0.0, "down": true})
    );
    assert_eq!(c["down_since_tick"], json!(1), "{state}");
    assert_eq!(c["downed_by"], json!(gun), "{state}");
    assert_eq!(c["down_dies_in_s"], json!(10.0), "{state}");
    assert!(c.get("died").is_none(), "{state}");
    assert!(character(&state, medic).get("down_since_tick").is_none());
    // The medic revives it with the item it carries: the state lists the application.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "item": "Reviver"}}),
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"],
        json!({"treater": medic, "zone": "", "kind": "revive", "started_tick": 1,
               "out_at_tick": 1, "done_at_tick": 361, "progress": 0.0, "left_s": 6.0,
               "phase": "application"}),
        "{state}"
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 359}));
    assert_eq!(answer["tick"], json!(360), "{answer}");
    let [treating] = events(&answer, "treating")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treating).clone(),
        json!({"tick": 1, "event": "treating", "who": medic, "target": target,
               "zone": "", "kind": "revive", "done_at_tick": 361}),
        "{answer}"
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"]["progress"],
        json!(0.9972222222222222)
    );
    assert_eq!(
        character(&state, target)["down_dies_in_s"],
        json!(241.0 / 60.0)
    );
    // Done at the start of tick 361: `treated`, then `revived`, and the trigger fired.
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(answer["tick"], json!(361), "{answer}");
    let [treated] = events(&answer, "treated")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treated).clone(),
        json!({"tick": 361, "event": "treated", "who": medic, "target": target,
               "zone": "", "kind": "revive", "down_at_tick": null}),
        "{answer}"
    );
    let [revived] = events(&answer, "revived")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*revived).clone(),
        json!({"tick": 361, "event": "revived", "who": medic, "target": target,
               "health": 30.0}),
        "{answer}"
    );
    let c = character(&answer, target);
    assert_eq!(
        c["health"],
        json!({"max": 100.0, "current": 30.0, "armor": 0.0, "down": false})
    );
    assert!(c.get("down_since_tick").is_none(), "{answer}");
    assert!(c.get("down_dies_in_s").is_none(), "{answer}");
    assert!(c.get("treating").is_none(), "{answer}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": target}))["name"],
        "Back"
    );
    assert!(
        kit(&mut s, medic).is_empty(),
        "the unit {reviver} is used up"
    );
    // The document keeps what was set: the block is still there.
    let health = run(&mut s, "entity.get", json!({"id": target}))["components"][1].clone();
    assert_eq!(health["incapacitation"]["enabled"], json!(true));
    // It lives past the tick its first clock named.
    let answer = run(&mut s, "sim.step", json!({"ticks": 300}));
    assert!(events(&answer, "died").is_empty(), "{answer}");
    assert_eq!(character(&answer, target)["health"]["current"], json!(30.0));
}

#[test]
fn the_clock_running_out_gives_a_died_event_and_the_state_says_of_what() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    let target = add_target(&mut s, down_and_alive());
    run(
        &mut s,
        "trigger.add",
        json!({"id": "dead", "when": {"event": "died", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "$target", "name": "Died"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 601}));
    assert_eq!(answer["tick"], json!(601), "{answer}");
    let [died] = events(&answer, "died")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*died).clone(),
        json!({"tick": 601, "event": "died", "who": gun, "target": target, "cause": "clock"}),
        "{answer}"
    );
    assert_eq!(events(&answer, "down").len(), 1, "{answer}");
    let c = character(&answer, target);
    assert_eq!(c["down_since_tick"], json!(1), "{answer}");
    assert_eq!(c["downed_by"], json!(gun), "{answer}");
    assert_eq!(
        c["died"],
        json!({"tick": 601, "cause": "clock"}),
        "{answer}"
    );
    assert!(c.get("down_dies_in_s").is_none(), "{answer}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": target}))["name"],
        "Died"
    );
    // Nothing brings it back: a revive on the dead is refused, naming when it died.
    add_medic(&mut s);
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Died", "item": "Reviver"}}),
        &["treat.target", "died in tick 601", "nothing brings it back"],
    );
}

#[test]
fn without_the_block_a_character_at_zero_is_dead_at_once_and_a_revive_is_refused() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    let target = add_target(
        &mut s,
        json!({"type": "health", "max": 100, "current": 100, "armor": 0}),
    );
    add_medic(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(events(&answer, "down").len(), 1, "{answer}");
    let c = character(&answer, target);
    assert!(c.get("down_since_tick").is_none(), "{answer}");
    assert!(c.get("downed_by").is_none(), "{answer}");
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "item": "Reviver"}}),
        &[
            "treat.target",
            "down (its health is 0) and dead",
            "no `incapacitation` block that is on",
            "nothing brings it back",
        ],
    );
}

#[test]
fn the_catalog_describes_the_block_and_the_revive_and_what_is_refused_names_the_field() {
    let mut s = Session::new(range());
    let list = run(&mut s, "component.list", json!({}));
    let kind = |name: &str| {
        list["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == name)
            .unwrap_or_else(|| panic!("{list}"))
            .clone()
    };
    let health = kind("health");
    let names: Vec<&str> = health["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["max", "current", "armor", "incapacitation"]);
    assert_eq!(health["example"]["incapacitation"]["enabled"], json!(true));
    assert!(
        health["summary"]
            .as_str()
            .unwrap()
            .contains("incapacitation"),
        "{health}"
    );
    let treatment = kind("treatment");
    let kind_field = treatment["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "kind")
        .unwrap();
    assert!(
        kind_field["type"]
            .as_str()
            .unwrap()
            .ends_with("|\"revive\""),
        "{kind_field}"
    );
    let revive = treatment["examples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "revive")
        .expect("a revive example");
    assert_eq!(revive["revive_health"], json!(0.5));
    // A block out of range, and a share on another kind, are refused by their field.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "T", "position": [0.0, 0.0, 0.0], "components": [
            {"type": "character"},
            {"type": "health", "max": 100, "current": 100,
             "incapacitation": {"enabled": true, "bleed_out_s": 0, "revive_health": 0.3}}]}),
        &["health.incapacitation.bleed_out_s", "above 0"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "T", "position": [0.0, 0.0, 0.0], "components": [
            {"type": "character"},
            {"type": "health", "max": 100, "current": 100,
             "incapacitation": {"enabled": true, "bleed_out_s": 10, "revive_health": 1.5}}]}),
        &["health.incapacitation.revive_health", "at most 1"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "heal", "duration_s": 1,
             "health_per_s": 1, "revive_health": 0.5}]}),
        &["treatment.revive_health", "revive"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "revive", "duration_s": 1,
             "applies_to": ["limb"]}]}),
        &["treatment.applies_to", "revive"],
    );
    // A revive by its kind, without an item, is refused as every kind but the tourniquet:
    // its number is an item's.
    let gun = add_gun(&mut s);
    let _target = add_target(&mut s, down_and_alive());
    add_medic(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "kind": "revive",
                 "duration_s": 6}}),
        &["`treat.kind` is revive", "name the item"],
    );
    // A zone with a revive is refused: it is for the whole body.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "zone": "head",
                 "item": "Reviver"}}),
        &["treat.zone", "revive is for the whole body"],
    );
}

#[test]
fn the_same_commands_give_the_same_hash_twice() {
    let story = || {
        let mut s = Session::new(range());
        let gun = add_gun(&mut s);
        let target = add_target(&mut s, down_and_alive());
        add_medic(&mut s);
        run(&mut s, "sim.start", json!({}));
        run(&mut s, "sim.fire", json!({"entity": gun}));
        let first = run(&mut s, "sim.step", json!({"ticks": 1}));
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Medic", "treat": {"target": "Target", "item": "Reviver"}}),
        );
        let second = run(&mut s, "sim.step", json!({"ticks": 400}));
        let [revived] = events(&second, "revived")[..] else {
            panic!("{second}")
        };
        assert_eq!(
            character(&second, target)["health"]["current"],
            json!(30.0),
            "{second}"
        );
        (
            first["hash"].clone(),
            second["hash"].clone(),
            (*revived).clone(),
        )
    };
    let (first, second, revived) = story();
    let (again_first, again_second, again_revived) = story();
    assert_eq!(first, again_first);
    assert_eq!(second, again_second);
    assert_eq!(revived, again_revived);
    assert_ne!(first, second);
}

#[test]
fn a_journal_replays_the_down_the_death_and_the_revive_to_the_same_hash() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    let target = add_target(&mut s, down_and_alive());
    // A second soldier of the same kind further on, left to die of its clock.
    let gun_two = add_gun_at(&mut s, "GunTwo", [0.0, 0.0, -20.0]);
    let second = add_body_at(&mut s, "Second", [0.0, 0.0, -30.0], down_and_alive());
    add_medic(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.fire", json!({"entity": gun_two}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "item": "Reviver"}}),
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 600}));
    assert_eq!(
        events(&answer, "revived")[0]["tick"],
        json!(361),
        "{answer}"
    );
    let [died] = events(&answer, "died")[..] else {
        panic!("{answer}")
    };
    assert_eq!((*died)["target"], json!(second), "{answer}");
    assert_eq!((*died)["tick"], json!(601), "{answer}");
    assert_eq!(character(&answer, target)["health"]["current"], json!(30.0));
    // A journal replays the two shots, the steps and the revive to the same hash.
    let live = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, live.as_str().unwrap());
}

/// The built-in HUD's state for `for`: its health bindings by name, and the words it draws.
fn hud(s: &mut Session, for_: &str) -> (BTreeMap<String, Value>, Vec<String>) {
    let id = run(s, "entity.get", json!({"id": for_}))["id"]
        .as_u64()
        .unwrap();
    let bound = gamecraft_engine::hud_cmds::bindings(s, EntityId(id))
        .into_iter()
        .filter(|(name, _)| name.starts_with("health."))
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    let hud = run(s, "hud.state", json!({"for": for_}));
    let widgets = hud["widgets"].as_array().unwrap();
    let words = widgets
        .iter()
        .filter(|w| w["drawn"] == true)
        .filter_map(|w| w["text"].as_str().map(str::to_string))
        .collect();
    (bound, words)
}

#[test]
fn the_hud_and_the_overview_tell_a_character_down_and_alive_from_one_that_is_dead() {
    // `health.down` is true for a character that is down and alive and for one that is dead;
    // `health.dead` and `health.down_dies_in_s` (and the overview's fields, as `sim.state`
    // lists them) tell them apart, and the built-in HUD's words follow: the one's "YOU ARE
    // DOWN" with the clock, the other's "YOU ARE DEAD".
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    let target = add_target(&mut s, down_and_alive());
    run(&mut s, "sim.start", json!({}));
    // On its feet: neither, and no clock.
    let (bound, words) = hud(&mut s, "Target");
    assert_eq!(bound["health.down"], json!(false), "{bound:?}");
    assert_eq!(bound["health.dead"], json!(false), "{bound:?}");
    assert_eq!(bound["health.down_dies_in_s"], Value::Null, "{bound:?}");
    assert!(words.is_empty(), "{words:?}");
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    // Down and alive: down, not dead, ten seconds on its clock; the down one's words.
    let (bound, words) = hud(&mut s, "Target");
    assert_eq!(bound["health.down"], json!(true), "{bound:?}");
    assert_eq!(bound["health.dead"], json!(false), "{bound:?}");
    assert_eq!(bound["health.down_dies_in_s"], json!(10.0), "{bound:?}");
    assert!(
        words.iter().any(|w| w == "YOU ARE DOWN")
            && words.iter().any(|w| w == "YOU BLEED OUT IN 10 S")
            && words.iter().any(|w| w == "DOWNED BY Gun")
            && words.iter().any(|w| w == "10 M AWAY"),
        "{words:?}"
    );
    assert!(
        !words
            .iter()
            .any(|w| w.contains("DEAD") || w.contains("RESTART") || w.contains("STABILISED")),
        "{words:?}"
    );
    let overview = run(&mut s, "gm.overview", json!({}));
    let c = character(&overview, target);
    assert_eq!(c["down"], json!(true), "{c}");
    assert_eq!(c["down_since_tick"], json!(1), "{c}");
    assert_eq!(c["downed_by"], json!(gun), "{c}");
    assert_eq!(c["down_dies_in_s"], json!(10.0), "{c}");
    assert!(c.get("died").is_none(), "{c}");
    // The clock runs out: dead, down still, no clock; the dead one's words.
    run(&mut s, "sim.step", json!({"ticks": 600}));
    let (bound, words) = hud(&mut s, "Target");
    assert_eq!(bound["health.down"], json!(true), "{bound:?}");
    assert_eq!(bound["health.dead"], json!(true), "{bound:?}");
    assert_eq!(bound["health.down_dies_in_s"], Value::Null, "{bound:?}");
    assert!(
        words.iter().any(|w| w == "YOU ARE DEAD")
            && words.iter().any(|w| w == "PRESS ENTER TO RESTART"),
        "{words:?}"
    );
    assert!(
        !words
            .iter()
            .any(|w| w.contains("ARE DOWN") || w.contains("BLEED") || w.contains("DOWNED")),
        "{words:?}"
    );
    let overview = run(&mut s, "gm.overview", json!({}));
    let c = character(&overview, target);
    assert_eq!(c["down"], json!(true), "{c}");
    assert_eq!(c["died"], json!({"tick": 601, "cause": "clock"}), "{c}");
    assert!(c.get("down_dies_in_s").is_none(), "{c}");
    // Without the block a character at 0 is dead at once, as ever: the HUD says dead.
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    add_target(
        &mut s,
        json!({"type": "health", "max": 100, "current": 100, "armor": 0}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let (bound, words) = hud(&mut s, "Target");
    assert_eq!(bound["health.down"], json!(true), "{bound:?}");
    assert_eq!(bound["health.dead"], json!(true), "{bound:?}");
    assert_eq!(bound["health.down_dies_in_s"], Value::Null, "{bound:?}");
    assert!(words.iter().any(|w| w == "YOU ARE DEAD"), "{words:?}");
    assert!(!words.iter().any(|w| w.contains("ARE DOWN")), "{words:?}");
    // The document while editing reads the same: health 0 is dead, and no clock.
    let mut s = Session::new(range());
    add_target(
        &mut s,
        json!({"type": "health", "max": 100, "current": 0, "armor": 0}),
    );
    let (bound, words) = hud(&mut s, "Target");
    assert_eq!(bound["health.down"], json!(true), "{bound:?}");
    assert_eq!(bound["health.dead"], json!(true), "{bound:?}");
    assert_eq!(bound["health.down_dies_in_s"], Value::Null, "{bound:?}");
    assert!(words.iter().any(|w| w == "YOU ARE DEAD"), "{words:?}");
}

#[test]
fn the_state_lists_the_tick_a_revived_character_came_up_in_for_half_a_minute() {
    // For a picture that blends its getting up from it (`docs/design/animation.md`, *Down and
    // alive, and getting up*): `sim.step` and `sim.state` say from which tick a character is
    // up again, while it is up again and for half a minute after.
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    let target = add_target(&mut s, down_and_alive());
    let (medic, _reviver) = add_medic(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(
        character(&answer, target).get("up_since_tick").is_none(),
        "{answer}"
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        character(&state, target).get("up_since_tick").is_none(),
        "{state}"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "item": "Reviver"}}),
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 359}));
    assert!(
        character(&answer, target).get("up_since_tick").is_none(),
        "{answer}"
    );
    // Up in tick 361: said by the step that revived it and by the state.
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = character(&answer, target);
    assert_eq!(c["up_since_tick"], json!(361), "{answer}");
    assert!(c.get("down_since_tick").is_none(), "{answer}");
    assert!(character(&answer, medic).get("up_since_tick").is_none());
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(c["up_since_tick"], json!(361), "{state}");
    assert!(c.get("down_since_tick").is_none(), "{state}");
    assert!(c.get("down_dies_in_s").is_none(), "{state}");
    assert!(character(&state, medic).get("up_since_tick").is_none());
    // Half a minute on it is still said; the tick after, it is gone.
    let answer = run(&mut s, "sim.step", json!({"ticks": 1800}));
    assert_eq!(answer["tick"], json!(2161), "{answer}");
    assert_eq!(
        character(&answer, target)["up_since_tick"],
        json!(361),
        "{answer}"
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(answer["tick"], json!(2162), "{answer}");
    assert!(
        character(&answer, target).get("up_since_tick").is_none(),
        "{answer}"
    );
}
