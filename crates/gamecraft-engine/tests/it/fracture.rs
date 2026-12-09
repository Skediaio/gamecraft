//! A bone in a limb's zone through a session's commands (`docs/design/ballistics.md`,
//! *Bodies*): the fields round-trip in `entity.get`, a round through a thigh breaks the leg
//! (a `fracture` event before the `hit`), `sim.state` lists the broken bone and the body prone,
//! an input asking to stand changes nothing, what is refused names the field, and a journal
//! replays the shot to the same hash.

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

/// A soldier with hit zones at `at`, facing north (its right side to the east), without a bone.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3]) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "character"}, {"type": "health"}, {"type": "hit_zones"}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// The `hit_zones` of a soldier whose thighs and upper arms have bones: a quarter of the zone
/// wide, broken by a round that reaches them with 50 J left. A zone replaces its default as a
/// whole, so each row repeats the default's.
fn bones() -> Value {
    json!({"type": "hit_zones", "zones": [
        {"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
         "damage": 0.6, "limb": "leg_right", "bone_radius": 0.25, "fracture_above_j": 50.0},
        {"name": "leg_left", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": -0.35,
         "damage": 0.6, "limb": "leg_left", "bone_radius": 0.25, "fracture_above_j": 50.0},
        {"name": "arm_right", "from": 0.44, "to": 0.8, "radius": 0.18, "offset": 0.72,
         "damage": 0.6, "limb": "arm_right", "bone_radius": 0.25, "fracture_above_j": 50.0},
        {"name": "arm_left", "from": 0.44, "to": 0.8, "radius": 0.18, "offset": -0.72,
         "damage": 0.6, "limb": "arm_left", "bone_radius": 0.25, "fracture_above_j": 50.0}]})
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
fn the_bone_fields_round_trip_in_entity_get() {
    let mut s = Session::new(range());
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0]);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": bones()}),
    );
    let got = run(&mut s, "entity.get", json!({"id": target}));
    let zones = &got["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "hit_zones")
        .unwrap()["zones"];
    assert_eq!(zones, &bones()["zones"], "{got}");
    assert_eq!(zones[0]["bone_radius"], 0.25);
    assert_eq!(zones[0]["fracture_above_j"], 50.0);
    // The component is listed with its fields and an example that has them.
    let list = run(&mut s, "component.list", json!({}));
    let listed = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "hit_zones")
        .unwrap();
    let field = listed["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "zones")
        .unwrap();
    let doc = field["doc"].as_str().unwrap();
    assert!(
        doc.contains("bone_radius") && doc.contains("fracture_above_j"),
        "{doc}"
    );
    let text = field["type"].as_str().unwrap();
    assert!(
        text.contains("bone_radius?") && text.contains("fracture_above_j?"),
        "{text}"
    );
    // The example is a component a world takes, and has the bones.
    let example = listed["example"].clone();
    assert!(example["zones"][1]["bone_radius"].is_number(), "{example}");
    let mut other = Session::new(range());
    run(
        &mut other,
        "entity.add",
        json!({"name": "Soldier", "position": [5, 0, -10], "components": [
            {"type": "character"}, example]}),
    );
    other.document().validate().unwrap();
}

#[test]
fn a_round_through_a_thigh_breaks_the_leg_says_it_and_keeps_the_body_down() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.105, 0.0, 0.0], 0.4, 0.2);
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0]);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": bones()}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 10, "hash": false}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1, "hash": false}));
    let names: Vec<&str> = answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["fracture", "hit"], "{answer}");
    let fracture = &answer["events"].as_array().unwrap()[0];
    assert_eq!(
        (
            fracture["tick"].as_u64(),
            fracture["target"].as_u64(),
            fracture["limb"].as_str(),
            fracture["zone"].as_str(),
        ),
        (Some(11), Some(target), Some("leg_right"), Some("leg_right")),
        "{fracture}"
    );
    let mut keys: Vec<&str> = fracture
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["event", "limb", "point", "target", "tick", "zone"],
        "{fracture}"
    );
    let point = fracture["point"].as_array().unwrap();
    // The thigh's front is 12 cm before its axis, the bone's 3 cm: 9 cm in.
    assert!(
        (point[0].as_f64().unwrap() - 0.105).abs() < 0.002
            && (point[1].as_f64().unwrap() - 0.4).abs() < 0.01
            && (point[2].as_f64().unwrap() + 9.97).abs() < 0.006,
        "{fracture}"
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(c["stance"], "prone", "{c}");
    assert_eq!(c["stance_height"], 1.0, "prone up on the elbows: {c}");
    assert_eq!(
        c["limbs"],
        json!({"arm_left": 1.0, "arm_right": 1.0, "leg_left": 1.0, "leg_right": 0.0,
               "broken": ["leg_right"]}),
        "{c}"
    );
    assert_eq!(c["health"]["down"], false, "{c}");
    // Asked to stand: the stored input says so, the body does not.
    run(
        &mut s,
        "sim.input",
        json!({"entity": target, "stance": "stand", "jump": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 120, "hash": false}));
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(c["stance"], "prone", "{c}");
    assert_eq!(c["position"][1], 0.0, "on the ground: {c}");
    assert_eq!(c["limbs"]["broken"], json!(["leg_right"]));
    // A sound body lists no bones, as it lists no limbs.
    let sound = add_soldier(&mut s, "Sound", [5.0, 0.0, -10.0]);
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(character(&state, sound).get("limbs").is_none(), "{state}");
}

#[test]
fn what_is_refused_names_the_field() {
    let mut s = Session::new(range());
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0]);
    let thigh = |extra: Value| {
        let mut z = json!({"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4,
            "offset": 0.35, "limb": "leg_right"});
        for (k, v) in extra.as_object().unwrap() {
            z[k] = v.clone();
        }
        json!({"id": target, "component": {"type": "hit_zones", "zones": [z]}})
    };
    refuse(
        &mut s,
        "entity.set_component",
        thigh(json!({"bone_radius": 0})),
        &["components.hit_zones.zones[0].bone_radius", "above 0"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        thigh(json!({"bone_radius": 1.5})),
        &["components.hit_zones.zones[0].bone_radius", "1.5"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        thigh(json!({"bone_radius": 0.25, "fracture_above_j": -5})),
        &["components.hit_zones.zones[0].fracture_above_j", "-5"],
    );
    // A threshold without a bone.
    refuse(
        &mut s,
        "entity.set_component",
        thigh(json!({"fracture_above_j": 50})),
        &[
            "components.hit_zones.zones[0].fracture_above_j",
            "`bone_radius`",
        ],
    );
    // A bone where no limb is to lose.
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [
            {"name": "thorax", "from": 0.7, "to": 0.86, "radius": 0.63, "bone_radius": 0.5}]}}),
        &["components.hit_zones.zones[0].bone_radius", "`limb`"],
    );
    // The same on a running world, where a pack changes a body between two shots.
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1, "hash": false}));
    refuse(
        &mut s,
        "entity.set_component",
        thigh(json!({"bone_radius": 0.25, "fracture_above_j": 2e9})),
        &["components.hit_zones.zones[0].fracture_above_j"],
    );
}

#[test]
fn a_journal_replays_a_fracture_to_the_same_hash() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.105, 0.0, 0.0], 0.4, 0.2);
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0]);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": bones()}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 10}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 60}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": target, "stance": "stand", "forward": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
}
