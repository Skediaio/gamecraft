//! Materials through a session's commands: a shot through a wall gives `penetrate` and `hit`
//! events a trigger can act on, the game master changes what a wall is made of while playing,
//! a material that is not there is refused naming it, the ground's material is set and listed,
//! the state lists a round's energy and turns, and a journal replays a burst to the same hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{Material, Terrain, TerrainSource, World};
use serde_json::{Value, json};

fn m(resistance_mpa: f64, hard: bool, ricochet_deg: f64, deflect_mrad_per_m: f64) -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa,
        hard,
        ricochet_deg,
        deflect_mrad_per_m,
        density_kg_m3: Some(1700.0),
        wear: None,
    }
}

/// A flat range of 512 m without wind, with a few materials.
fn range() -> World {
    let mut w = World::new("Range", 11);
    w.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    for (name, material) in [
        ("drywall", m(270.0, false, 0.0, 300.0)),
        ("sheet_steel", m(5400.0, true, 20.0, 100.0)),
        ("concrete_block", m(450.0, true, 20.0, 250.0)),
        ("earth", m(100.0, false, 20.0, 500.0)),
    ] {
        w.materials.insert(name.into(), material);
    }
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The launcher of a 5.56 with a steel tip, on a post at `at`.
fn add_gun(s: &mut Session, at: [f64; 3]) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": at, "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "diameter_mm": 5.7, "penetrator": 0.6}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

fn add_wall(s: &mut Session, name: &str, at: [f64; 3], size: [f64; 3], material: &str) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "shape", "kind": "box", "size": size},
            {"type": "material", "material": material}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// Starts, fires one round north from `gun`, steps `ticks`, and gives the step's answer.
fn shoot(s: &mut Session, gun: u64, ticks: u64) -> Value {
    run(s, "sim.start", json!({}));
    run(s, "sim.fire", json!({"entity": gun}));
    run(s, "sim.step", json!({"ticks": ticks}))
}

fn events<'a>(answer: &'a Value, event: &str) -> Vec<&'a Value> {
    answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == event)
        .collect()
}

#[test]
fn a_shot_through_a_wall_gives_events_and_fires_a_trigger_on_them() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    // A drywall board 10 m away and someone behind it.
    let wall = add_wall(
        &mut s,
        "Wall",
        [0.0, 0.0, -10.006],
        [4.0, 3.0, 0.012],
        "drywall",
    );
    let target = run(
        &mut s,
        "entity.add",
        json!({"name": "Target", "position": [0, 0, -20], "components": [
            {"type": "character"}, {"type": "health"}]}),
    )["id"]
        .as_u64()
        .unwrap();
    // A trigger names the wall that was gone through, and counts the holes.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "holed", "when": {"event": "penetrate", "who": "Gun", "target": "Wall"},
               "do": [{"command": "entity.set", "params": {"id": "$target", "name": "Holed"}},
                      {"command": "var.set", "params": {"name": "holes", "value": 1}}]}),
    );
    let answer = shoot(&mut s, gun, 60);
    let [through] = events(&answer, "penetrate")[..] else {
        panic!("{answer}")
    };
    assert_eq!(through["target"].as_u64(), Some(wall), "{through}");
    assert_eq!(through["shooter"].as_u64(), Some(gun));
    assert_eq!(through["material"], "drywall");
    assert!((through["thickness_m"].as_f64().unwrap() - 0.012).abs() < 1e-4);
    assert!((through["point"][2].as_f64().unwrap() + 10.0).abs() < 1e-4);
    assert!((through["exit"][2].as_f64().unwrap() + 10.012).abs() < 1e-4);
    assert!(through["speed_mps"].as_f64().unwrap() > 850.0);
    assert!(through["energy_j"].as_f64().unwrap() < through["entry_energy_j"].as_f64().unwrap());
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(target), "{hit}");
    assert!(hit.get("material").is_none());
    // The trigger ran for the event, with the wall as `$target`.
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "holed")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], true);
    assert_eq!(fired[0]["event"], "penetrate");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": wall}))["name"],
        "Holed"
    );
    assert_eq!(
        run(&mut s, "scenario.inspect", json!({}))["vars"]["holes"],
        json!(1.0)
    );
}

#[test]
fn a_trigger_fires_on_a_ricochet_with_the_ground_as_no_target() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    run(
        &mut s,
        "trigger.add",
        json!({"id": "skip", "once": false,
        "when": {"event": "ricochet", "who": "Gun"},
        "do": [{"command": "var.set", "params": {"name": "skips", "value": 1}}]}),
    );
    // Ground that bounces a round, met at five degrees.
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4, "material": "earth"}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun, "pitch_deg": -5}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 30}));
    let skips = events(&answer, "ricochet");
    assert!(!skips.is_empty(), "{answer}");
    assert_eq!(skips[0]["target"], Value::Null);
    assert_eq!(skips[0]["material"], "earth");
    assert!(
        answer["fired"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["trigger"] == "skip" && f["ok"] == true),
        "{answer}"
    );
    // The world says what its ground is made of, and what the materials are.
    let inspect = run(&mut s, "world.inspect", json!({"entities": false}));
    assert_eq!(inspect["terrain"]["material"], "earth");
    assert_eq!(inspect["materials"]["earth"]["resistance_mpa"], 100.0);
    assert_eq!(inspect["materials"]["earth"]["hard"], false, "{inspect}");
    assert_eq!(inspect["materials"]["earth"]["density_kg_m3"], 1700.0);
    assert_eq!(inspect["materials"]["earth"]["ricochet_deg"], 20.0);
    assert_eq!(inspect["materials"]["earth"]["deflect_mrad_per_m"], 500.0);
    assert_eq!(inspect["materials"]["sheet_steel"]["hard"], true);
}

#[test]
fn the_game_master_changes_what_a_wall_is_made_of_while_playing() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    let wall = add_wall(
        &mut s,
        "Wall",
        [0.0, 0.0, -10.1],
        [4.0, 3.0, 0.2],
        "drywall",
    );
    add_wall(
        &mut s,
        "Backstop",
        [0.0, 0.0, -30.1],
        [4.0, 3.0, 0.2],
        "concrete_block",
    );
    // Drywall 20 cm thick: the round goes through.
    let answer = shoot(&mut s, gun, 120);
    assert_eq!(events(&answer, "penetrate").len(), 1, "{answer}");
    // The same wall of concrete block, changed while playing: the next round stops in it.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": wall, "component": {"type": "material", "material": "concrete_block"}}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert!(events(&answer, "penetrate").is_empty(), "{answer}");
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(wall), "{hit}");
    assert_eq!(hit["material"], "concrete_block");
    assert!((hit["depth_m"].as_f64().unwrap() - 0.087).abs() < 0.004);
    // Taken off again: the wall stops every round as a wall without a material does.
    run(
        &mut s,
        "entity.remove_component",
        json!({"id": wall, "type": "material"}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(wall), "{hit}");
    assert!(hit.get("material").is_none());
}

#[test]
fn a_material_that_is_not_there_is_refused_naming_it_and_what_is() {
    let mut s = Session::new(range());
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -10], "components": [
            {"type": "shape", "kind": "box", "size": [4, 3, 0.1]},
            {"type": "material", "material": "mud_brik"}]}),
        &["components.material", "mud_brik", "concrete_block, drywall"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -10], "components": [
            {"type": "material", "material": "concrete block"}]}),
        &["components.material", "concrete block"],
    );
    refuse(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "material": "sand"}),
        &["terrain.material", "sand", "concrete_block, drywall"],
    );
    // Null clears the ground's material.
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "material": "earth"}),
    );
    let answer = run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "material": null}),
    );
    assert_eq!(answer["material"], Value::Null);
    assert_eq!(
        run(&mut s, "world.inspect", json!({"entities": false}))["terrain"].get("material"),
        None
    );
    // A world without the table says so.
    let mut bare = Session::new(World::new("bare", 1));
    refuse(
        &mut bare,
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -10], "components": [
            {"type": "material", "material": "drywall"}]}),
        &["components.material", "drywall", "`materials` is empty"],
    );
}

#[test]
fn the_state_lists_a_rounds_energy_and_turns_while_it_flies_on() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    add_wall(
        &mut s,
        "Plate",
        [0.0, 0.0, -10.0005],
        [60.0, 3.0, 0.001],
        "sheet_steel",
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun, "pitch_deg": 5}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 9}));
    let round = &answer["projectiles"][0];
    assert_eq!(round["turns"], 1, "{round}");
    // Tumbled, it slows fast: of its 1669 J at the plate it kept 86 %, and less than 900 m/s
    // a quarter of a second on.
    assert!(round["energy_j"].as_f64().unwrap() > 500.0, "{round}");
    assert!(round["energy_j"].as_f64().unwrap() < 1500.0, "{round}");
    let speed = round["speed_mps"].as_f64().unwrap();
    assert!(
        (round["energy_j"].as_f64().unwrap() - 0.5 * 0.00402 * speed * speed).abs() < 1e-6,
        "{round}"
    );
    assert_eq!(events(&answer, "penetrate").len(), 1);
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["projectiles"][0]["turns"], 1);
}

#[test]
fn a_journal_replays_a_burst_through_a_wall_to_the_same_hash() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    add_wall(
        &mut s,
        "Wall",
        [0.0, 0.0, -10.006],
        [4.0, 3.0, 0.012],
        "drywall",
    );
    add_wall(
        &mut s,
        "Door",
        [0.0, 0.0, -14.1],
        [4.0, 3.0, 0.2],
        "drywall",
    );
    run(&mut s, "sim.start", json!({}));
    for i in 0..4 {
        run(
            &mut s,
            "sim.fire",
            json!({"entity": gun, "yaw_deg": 0.2 * (i % 2) as f64, "pitch_deg": 0.05}),
        );
        run(&mut s, "sim.step", json!({"ticks": 7}));
    }
    run(&mut s, "sim.step", json!({"ticks": 30}));
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(
        replay.session.current_world(),
        s.current_world(),
        "the replayed world is the recorded one"
    );
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
}
