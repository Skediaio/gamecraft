//! Hit zones through a session's commands: a character with `hit_zones` is hit in a zone the
//! events name, a `plates` component stops a round and can be put on a running soldier between
//! two shots, a trigger on `down` fires for it, the state lists wounded limbs, what is refused
//! names the field, and a journal replays the shots to the same hash.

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
        density_kg_m3: None,
        wear: None,
    }
}

/// A flat range of 512 m without wind, with a steel and a ceramic plate in its table.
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
        ("sheet_steel", m(5400.0, true, 20.0, 100.0)),
        ("ceramic_plate", m(5000.0, true, 25.0, 60.0)),
    ] {
        w.materials.insert(name.into(), material);
    }
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A 5.56 with a steel tip that goes `depth` metres through tissue, on a post at `at` that
/// fires from `muzzle_height_m`.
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

/// A soldier with hit zones at `at`, turned `facing` degrees, with what `more` adds.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], facing: f64, more: Value) -> u64 {
    let mut components = vec![
        json!({"type": "character"}),
        json!({"type": "health"}),
        json!({"type": "hit_zones"}),
    ];
    if let Value::Array(extra) = more {
        components.extend(extra);
    }
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "rotation_y_deg": facing, "components": components}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A ceramic vest: 20 mm front and back over the thorax.
fn vest() -> Value {
    json!({"type": "plates", "plates": [
        {"zone": "thorax", "facing": "front", "material": "ceramic_plate", "thickness_m": 0.02},
        {"zone": "thorax", "facing": "back", "material": "ceramic_plate", "thickness_m": 0.02}]})
}

/// A helmet of 20 mm of ceramic all around the head, from 0.45 of the head's band up to its
/// top (a test of the band, not the recommended helmet: this rim is at the eyes): below it
/// the face and the nape stay open.
fn open_helmet() -> Value {
    json!({"type": "plates", "plates": [
        {"zone": "head", "facing": "all", "material": "ceramic_plate", "thickness_m": 0.02,
         "from": 0.45}]})
}

/// Starts, fires one round from `gun`, steps `ticks`, and gives the step's answer.
fn shoot(s: &mut Session, gun: u64, yaw_deg: f64, ticks: u64) -> Value {
    run(s, "sim.start", json!({}));
    run(s, "sim.fire", json!({"entity": gun, "yaw_deg": yaw_deg}));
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

fn character(answer: &Value, id: u64) -> &Value {
    answer["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id))
        .unwrap_or_else(|| panic!("{answer}"))
}

#[test]
fn a_round_to_the_head_downs_with_the_zone_and_fires_a_trigger() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0], 1.674, 0.2);
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0], 180.0, json!([]));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "fell", "when": {"event": "down", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "$target", "name": "Fell"}},
                      {"command": "var.set", "params": {"name": "fell", "value": 1}}]}),
    );
    let answer = shoot(&mut s, gun, 0.0, 60);
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(target), "{hit}");
    assert_eq!(hit["zone"], "head");
    assert!(hit.get("plate").is_none(), "{hit}");
    assert!(hit["point"][1].as_f64().unwrap() > 1.6);
    let [down] = events(&answer, "down")[..] else {
        panic!("{answer}")
    };
    assert_eq!(down["target"].as_u64(), Some(target), "{down}");
    assert_eq!(down["zone"], "head");
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "fell")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], true);
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": target}))["name"],
        "Fell"
    );
    assert_eq!(
        run(&mut s, "scenario.inspect", json!({}))["vars"]["fell"],
        json!(1.0)
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(character(&state, target)["health"]["down"], true);
    // A sound body lists no limbs.
    assert!(character(&state, target).get("limbs").is_none(), "{state}");
}

#[test]
fn the_game_master_puts_a_vest_on_a_soldier_between_two_shots() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0], 1.40, 0.25);
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0], 180.0, json!([]));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["zone"], "thorax");
    assert!(hit.get("plate").is_none(), "{hit}");
    let h = character(&answer, target)["health"]["current"]
        .as_f64()
        .unwrap();
    assert!(h > 14.0 && h < 19.0, "{h}");
    // The vest goes on while the world runs: the next round, in the same place, is stopped.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": vest()}),
    );
    let listed = run(&mut s, "entity.get", json!({"id": target}));
    assert_eq!(
        listed["components"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "plates")
            .count(),
        1,
        "{listed}"
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(target), "{hit}");
    assert_eq!(hit["zone"], "thorax");
    assert_eq!(hit["plate"], "ceramic_plate");
    assert_eq!(hit["material"], "ceramic_plate");
    let depth = hit["depth_m"].as_f64().unwrap();
    // 39 J/mm2 against 5000 MPa: 8 mm into the 20 mm plate.
    assert!(depth > 0.007 && depth < 0.009, "{depth}");
    let h2 = character(&answer, target)["health"]["current"]
        .as_f64()
        .unwrap();
    // A tenth of the 83.5 the round would have done.
    assert!(h - h2 > 7.5 && h - h2 < 9.5, "{h} {h2}");
    // Taken off again, it is the hit it was.
    run(
        &mut s,
        "entity.remove_component",
        json!({"id": target, "type": "plates"}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["zone"], "thorax");
    assert!(hit.get("plate").is_none(), "{hit}");
}

#[test]
fn a_round_through_one_soldier_stops_in_the_next() {
    let mut s = Session::new(range());
    // 30 cm of depth: 24 cm in the first one's leg, then 6 cm into the second one's. Both
    // face the gun (south), so the right leg is west of the line.
    let gun = add_gun(&mut s, [-0.105, 0.0, 0.0], 0.4, 0.3);
    let first = add_soldier(&mut s, "First", [0.0, 0.0, -10.0], 180.0, json!([]));
    let second = add_soldier(&mut s, "Second", [0.0, 0.0, -12.0], 180.0, json!([]));
    let answer = shoot(&mut s, gun, 0.0, 60);
    let [through] = events(&answer, "penetrate")[..] else {
        panic!("{answer}")
    };
    assert_eq!(through["target"].as_u64(), Some(first), "{through}");
    assert_eq!(through["zone"], "leg_right");
    assert!(through.get("material").is_none(), "{through}");
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(second), "{hit}");
    assert_eq!(hit["zone"], "leg_right");
    assert!(events(&answer, "down").is_empty(), "{answer}");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    // Both legs are wounded, and the state says so.
    let limbs = |id: u64| character(&state, id)["limbs"].clone();
    assert!(
        limbs(first)["leg_right"].as_f64().unwrap() < 0.25,
        "{state}"
    );
    assert!(
        limbs(second)["leg_right"].as_f64().unwrap() > 0.75,
        "{state}"
    );
}

#[test]
fn a_wounded_arm_is_listed_only_once_wounded() {
    let mut s = Session::new(range());
    // East of the soldier, firing west along his right arm; 5 cm of depth stops it there.
    let gun = add_gun(&mut s, [3.216, 0.0, 0.0], 1.1, 0.05);
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, 0.0], 0.0, json!([]));
    run(&mut s, "sim.start", json!({}));
    let before = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        character(&before, target).get("limbs").is_none(),
        "{before}"
    );
    run(&mut s, "sim.fire", json!({"entity": gun, "yaw_deg": 90}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(target), "{hit}");
    assert_eq!(hit["zone"], "arm_right");
    assert!(events(&answer, "down").is_empty(), "{answer}");
    let after = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&after, target)["limbs"],
        json!({"arm_left": 1.0, "arm_right": 0.0, "leg_left": 1.0, "leg_right": 1.0}),
        "{after}"
    );
}

#[test]
fn a_helmet_with_a_band_leaves_the_face_open_and_says_its_band() {
    let mut s = Session::new(range());
    let forehead = add_gun(&mut s, [0.0, 0.0, 0.0], 1.72, 0.15);
    let face = add_gun(&mut s, [0.0, 0.0, -1.0], 1.63, 0.15);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        json!([open_helmet()]),
    );
    // As `entity.get` lists it: `from` is written, `to` (the top of the zone) is not.
    let listed = run(&mut s, "entity.get", json!({"id": target}));
    let worn = open_helmet();
    let plates: Vec<&Value> = listed["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "plates")
        .collect();
    assert_eq!(plates, vec![&worn], "{listed}");
    // The forehead, 9 cm above the helmet's rim (1.661 m): the plate stops it.
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": forehead}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(target), "{hit}");
    assert_eq!(hit["zone"], "head");
    assert_eq!(hit["plate"], "ceramic_plate");
    assert!(events(&answer, "down").is_empty(), "{answer}");
    let h = character(&answer, target)["health"]["current"]
        .as_f64()
        .unwrap();
    assert!(h > 66.0 && h < 70.0, "{h}");
    // The face, 3 cm under the rim: the same helmet, and the round enters the head as if it
    // wore nothing. The head's rule downs at once.
    run(&mut s, "sim.fire", json!({"entity": face}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(target), "{hit}");
    assert_eq!(hit["zone"], "head");
    assert!(hit.get("plate").is_none(), "{hit}");
    assert_eq!(events(&answer, "down").len(), 1, "{answer}");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(character(&state, target)["health"]["down"], true);
    // A plate may name several sides, and `entity.get` lists them as they were given.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Target", "component": {"type": "plates", "plates": [
            {"zone": "thorax", "facing": ["left", "right"], "material": "sheet_steel", "thickness_m": 0.006},
            {"zone": "thorax", "facing": "back", "material": "sheet_steel", "thickness_m": 0.006}]}}),
    );
    let listed = run(&mut s, "entity.get", json!({"id": "Target"}));
    let sides: Vec<&Value> = listed["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "plates")
        .collect();
    assert_eq!(
        sides,
        vec![&json!({"type": "plates", "plates": [
            {"zone": "thorax", "facing": ["left", "right"], "material": "sheet_steel", "thickness_m": 0.006},
            {"zone": "thorax", "facing": "back", "material": "sheet_steel", "thickness_m": 0.006}]})],
        "{listed}"
    );
}

#[test]
fn what_is_refused_names_the_field() {
    let mut s = Session::new(range());
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0], 180.0, json!([]));
    let crate_id = run(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "position": [0, 0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "plates", "plates": [
            {"zone": "chest", "material": "ceramic_plate", "thickness_m": 0.02}]}}),
        &["components.plates[0].zone", "chest", "thorax"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "plates", "plates": [
            {"zone": "thorax", "material": "ceramik_plate", "thickness_m": 0.02}]}}),
        &[
            "components.plates[0].material",
            "ceramik_plate",
            "ceramic_plate, sheet_steel",
        ],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "plates", "plates": [
            {"zone": "thorax", "material": "ceramic_plate", "thickness_m": 0.5}]}}),
        &["components.plates[0].thickness_m"],
    );
    // The band of a plate: shares of its zone's band, `to` above `from`.
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "plates", "plates": [
            {"zone": "head", "material": "sheet_steel", "thickness_m": 0.002, "from": -0.1}]}}),
        &["components.plates[0].from", "-0.1"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "plates", "plates": [
            {"zone": "head", "material": "sheet_steel", "thickness_m": 0.002, "to": 1.5}]}}),
        &["components.plates[0].to", "1.5"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "plates", "plates": [
            {"zone": "head", "material": "sheet_steel", "thickness_m": 0.002, "from": 0.6, "to": 0.45}]}}),
        &[
            "components.plates[0].to",
            "0.45",
            "above `components.plates[0].from` 0.6",
        ],
    );
    // The sides: at least one, `all` alone, each once, and a name that is one of them.
    for (facing, needles) in [
        (
            json!([]),
            vec!["components.plates[0].facing", "at least one"],
        ),
        (
            json!(["all", "front"]),
            vec!["components.plates[0].facing", "[all, front]", "`all`"],
        ),
        (
            json!(["left", "right", "left"]),
            vec!["components.plates[0].facing[2]", "more than once"],
        ),
        (json!("sideways"), vec!["sideways", "front"]),
    ] {
        refuse(
            &mut s,
            "entity.set_component",
            json!({"id": target, "component": {"type": "plates", "plates": [
                {"zone": "head", "facing": facing, "material": "sheet_steel", "thickness_m": 0.002}]}}),
            &needles,
        );
    }
    // Plates and zones belong to a character.
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": crate_id, "component": {"type": "plates", "plates": []}}),
        &["components.plates", "`character`"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": crate_id, "component": {"type": "hit_zones", "zones": []}}),
        &["components.hit_zones"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "head", "from": 0.9, "to": 0.8, "radius": 0.4}]}}),
        &["components.hit_zones.zones[0].to", "0.8"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "head", "from": 0.9, "to": 1.0, "radius": 0.9, "offset": 0.5}]}}),
        &["components.hit_zones.zones[0].radius", "at most 0.5"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "launcher", "tissue_depth_m": 0}}),
        &["launcher.tissue_depth_m"],
    );
    // A zone of the soldier's own, once declared, takes a plate.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "pouch", "from": 0.5, "to": 0.6, "radius": 0.5, "damage": 0.3}]}}),
    );
    run(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "plates", "plates": [
            {"zone": "pouch", "material": "sheet_steel", "thickness_m": 0.002}]}}),
    );
}

#[test]
fn a_journal_replays_shots_through_bodies_to_the_same_hash() {
    let mut s = Session::new(range());
    let head = add_gun(&mut s, [0.0, 0.0, 0.0], 1.674, 0.2);
    let leg = add_gun(&mut s, [-0.105, 0.0, 0.0], 0.4, 0.3);
    add_soldier(&mut s, "First", [0.0, 0.0, -10.0], 180.0, json!([vest()]));
    add_soldier(&mut s, "Second", [0.0, 0.0, -12.0], 180.0, json!([]));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": leg, "yaw_deg": 0.1}));
    run(&mut s, "sim.step", json!({"ticks": 7}));
    run(&mut s, "sim.fire", json!({"entity": head}));
    run(&mut s, "sim.step", json!({"ticks": 60}));
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Second", "component": vest()}),
    );
    run(&mut s, "sim.fire", json!({"entity": head}));
    run(&mut s, "sim.step", json!({"ticks": 60}));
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
