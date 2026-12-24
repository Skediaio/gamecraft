//! The world's `materials` table through commands while the world plays
//! (`docs/design/ballistics.md`, *Materials*): `material.set` adds a material and changes one,
//! and from the next tick a round meets the new numbers as the closed form says (a board, a
//! plate a character wears, the ground's ricochet, the burst a hit raises); `material.remove`
//! is refused while a surface still names it, naming them, and works when none does; the
//! document is untouched while the world plays; a journal replays the live edits to the same
//! hash and `sim.undo` takes one back; bad parameters name the parameter.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_sim::penetrate::front_mm2;
use gamecraft_world::{Material, ModelBox, Terrain, TerrainSource, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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

/// A flat range of 512 m without wind, with a few materials: drywall that lets a rifle round
/// through, sheet steel and a concrete block that stop it, and earth that bounces nothing
/// until its material says so.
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
        ("earth", m(100.0, false, 0.0, 500.0)),
    ] {
        w.materials.insert(name.into(), material);
    }
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The launcher of a 5.56 with a steel tip (0.6 against hard materials), on a post at `at`,
/// that fires from 1.4 m and goes 25 cm through tissue.
fn add_gun(s: &mut Session, at: [f64; 3]) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": at, "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "sound_range_m": 0, "diameter_mm": 5.7, "penetrator": 0.6,
            "tissue_depth_m": 0.25, "muzzle_height_m": 1.4}]}),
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

/// A soldier with hit zones at `at`, turned `facing` degrees, wearing a plate of `material`
/// 20 mm thick over the front of the thorax.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], facing: f64, material: &str) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "rotation_y_deg": facing, "components": [
            {"type": "character"}, {"type": "health"}, {"type": "hit_zones"},
            {"type": "plates", "plates": [
                {"zone": "thorax", "facing": "front", "material": material,
                 "thickness_m": 0.02}]}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

fn start(s: &mut Session) {
    run(s, "sim.start", json!({}));
}

fn shoot(s: &mut Session, gun: u64, ticks: u64) -> Value {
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

fn one<'a>(answer: &'a Value, event: &str) -> &'a Value {
    let [one] = events(answer, event)[..] else {
        panic!("not exactly one {event} in {answer}")
    };
    one
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

/// The tick and state hash now.
fn at(s: &mut Session) -> (u64, String) {
    let state = run(s, "sim.state", json!({}));
    (
        state["tick"].as_u64().unwrap(),
        state["hash"].as_str().unwrap().to_string(),
    )
}

#[test]
fn material_set_adds_a_material_and_changes_only_what_is_given() {
    let mut s = Session::new(range());
    let answer = run(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60}),
    );
    assert_eq!(
        answer,
        json!({"name": "wood", "resistance_mpa": 60.0, "hard": false, "ricochet_deg": 0.0,
               "deflect_mrad_per_m": 0.0, "density_kg_m3": null, "created": true}),
        "{answer}"
    );
    // Listed with every field, as the file writes only what is not the default.
    let inspect = run(&mut s, "world.inspect", json!({"entities": false}));
    assert_eq!(
        inspect["materials"]["wood"],
        json!({"resistance_mpa": 60.0, "hard": false,
        "ricochet_deg": 0.0, "deflect_mrad_per_m": 0.0, "density_kg_m3": null}),
        "{inspect}"
    );
    assert!(
        s.document()
            .to_json()
            .unwrap()
            .contains("\"wood\": {\n      \"resistance_mpa\": 60.0\n    }")
    );
    // Changed: only the fields given.
    let answer = run(
        &mut s,
        "material.set",
        json!({"name": "wood", "ricochet_deg": 5, "deflect_mrad_per_m": 400, "hard": true,
               "density_kg_m3": 600, "wear": {"radius_m": 0.025, "loss_m_per_j": 1e-5},
               "effect": {"preset": "sparks", "count": 50}}),
    );
    assert_eq!(
        answer,
        json!({"name": "wood", "resistance_mpa": 60.0, "hard": true, "ricochet_deg": 5.0,
               "deflect_mrad_per_m": 400.0, "density_kg_m3": 600.0,
               "wear": {"radius_m": 0.025, "loss_m_per_j": 1e-5},
               "effect": {"preset": "sparks", "count": 50}, "created": false}),
        "{answer}"
    );
    let inspect = run(&mut s, "world.inspect", json!({"entities": false}));
    assert_eq!(
        inspect["materials"]["wood"]["effect"], answer["effect"],
        "{inspect}"
    );
    assert_eq!(
        inspect["materials"]["wood"]["wear"], answer["wear"],
        "{inspect}"
    );
    assert_eq!(
        inspect["materials"]["wood"]["density_kg_m3"],
        json!(600.0),
        "{inspect}"
    );
    // The document reads back as it was written.
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains("\"wood\": {") && text.contains("\"effect\": {") && text.contains("sparks"),
        "{text}"
    );
    assert_eq!(&World::from_json(&text).unwrap(), s.document());
    // A null takes a field off, and the material that is left is what the table had.
    run(
        &mut s,
        "material.set",
        json!({"name": "wood", "hard": false, "ricochet_deg": 0, "deflect_mrad_per_m": 0,
               "density_kg_m3": null, "wear": null, "effect": null}),
    );
    let inspect = run(&mut s, "world.inspect", json!({"entities": false}));
    assert_eq!(
        inspect["materials"]["wood"]["resistance_mpa"],
        json!(60.0),
        "{inspect}"
    );
    assert!(inspect["materials"]["wood"].get("wear").is_none());
    assert!(inspect["materials"]["wood"].get("effect").is_none());
    let text = s.document().to_json().unwrap();
    assert!(
        !text.contains("\"wear\"") && !text.contains("\"effect\""),
        "{text}"
    );
    let wood = s.document().material("wood");
    assert_eq!(
        wood.map(|w| {
            (
                w.resistance_mpa,
                w.hard,
                w.ricochet_deg,
                w.deflect_mrad_per_m,
                w.density_kg_m3,
                &w.wear,
                &w.effect,
            )
        }),
        Some((60.0, false, 0.0, 0.0, None, &None, &None))
    );
    // Each is one undo step, back to a world without it.
    let mut c = s.clone();
    c.undo().unwrap();
    assert!(
        c.document()
            .material("wood")
            .is_some_and(|w| w.hard && w.wear.is_some())
    );
    c.undo().unwrap();
    assert!(
        c.document()
            .material("wood")
            .is_some_and(|w| !w.hard && w.ricochet_deg == 0.0 && w.wear.is_none())
    );
    c.undo().unwrap();
    assert!(c.document().material("wood").is_none());
    assert!(!c.can_undo());
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = Session::new(range());
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 0}),
        &[
            "`resistance_mpa` is 0",
            "above 0 and at most 1000000 megapascals",
        ],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60, "ricochet_deg": 91}),
        &["`ricochet_deg` is 91", "0 to 90"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60, "deflect_mrad_per_m": -1}),
        &["`deflect_mrad_per_m` is -1", "0 to 10000"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60, "density_kg_m3": 30001}),
        &["`density_kg_m3` is 30001", "at most 30000"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60, "wear": {"radius_m": 0.025}}),
        &["`wear` must be the block {radius_m, loss_m_per_j, fails_after_j?}"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60,
               "wear": {"radius_m": 0.6, "loss_m_per_j": 1e-5}}),
        &["`wear.radius_m` is 0.6", "at most 0.5"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60, "effect": {"preset": "fire"}}),
        &["`effect.preset` is \"fire\"", "it must name a preset"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60, "effect": {"type": "shape"}}),
        &["`effect` must be an effect", "unknown field `type`"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "concrete block", "resistance_mpa": 60}),
        &[
            "`name` is \"concrete block\"",
            "ASCII letters, digits, `-` and `_`",
        ],
    );
    // A new material needs its resistance; one the world has does not.
    refuse(
        &mut s,
        "material.set",
        json!({"name": "wood"}),
        &[
            "missing `resistance_mpa`",
            "needs its penetration resistance",
        ],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "drywall", "hard": "yes"}),
        &["`hard` must be boolean"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "drywall", "density": 800}),
        &[
            "unknown parameter `density`",
            "did you mean `density_kg_m3`?",
        ],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": 5, "resistance_mpa": 60}),
        &["`name` must be string"],
    );
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "sheet_stel"}),
        &[
            "`name` is \"sheet_stel\"",
            "did you mean \"sheet_steel\"?",
            // The names as the table keeps them: in order.
            "the materials are: concrete_block, drywall, earth, sheet_steel",
        ],
    );
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "wood"}),
        &[
            "no material has that name",
            "the materials are: concrete_block, drywall, earth, sheet_steel",
        ],
    );
    let mut bare = Session::new(World::new("bare", 1));
    refuse(
        &mut bare,
        "material.remove",
        json!({"name": "wood"}),
        &["no material has that name; the world's `materials` is empty (material.set adds one)"],
    );
    // A long name is cut in the sentence.
    let e = s
        .run(
            "material.set",
            &json!({"name": "x".repeat(500), "resistance_mpa": 60}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("`name` is \"xxxx") && e.len() < 400, "{e}");
}

#[test]
fn the_table_holds_at_most_256_materials() {
    let mut s = Session::new(range());
    for i in 4..256 {
        run(
            &mut s,
            "material.set",
            json!({"name": format!("m{i}"), "resistance_mpa": 100}),
        );
    }
    assert_eq!(s.document().materials.len(), 256);
    refuse(
        &mut s,
        "material.set",
        json!({"name": "one_more", "resistance_mpa": 100}),
        &["at most 256 materials and has 256", "material.remove"],
    );
    // A material that is there can still change.
    run(
        &mut s,
        "material.set",
        json!({"name": "m4", "resistance_mpa": 200}),
    );
    assert_eq!(s.document().material("m4").unwrap().resistance_mpa, 200.0);
}

#[test]
fn a_round_meets_the_new_numbers_from_the_next_tick_as_the_closed_form_says() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    // A board of drywall 12 mm thick, 10 m away, and a block behind that stops what goes on.
    let board = add_wall(
        &mut s,
        "Board",
        [0.0, 0.0, -10.006],
        [4.0, 3.0, 0.012],
        "drywall",
    );
    add_wall(
        &mut s,
        "Block",
        [0.0, 0.0, -30.1],
        [4.0, 3.0, 0.2],
        "concrete_block",
    );
    start(&mut s);
    // Drywall is soft: the round goes through, and what it loses is R times its path times
    // its front (design/ballistics.md, *The mechanism*).
    let answer = shoot(&mut s, gun, 120);
    let through = one(&answer, "penetrate");
    assert_eq!(
        (through["target"].as_u64(), through["material"].as_str()),
        (Some(board), Some("drywall")),
        "{through}"
    );
    let front = front_mm2(5.7);
    let entry = through["entry_energy_j"].as_f64().unwrap();
    let path = through["thickness_m"].as_f64().unwrap();
    let out = through["energy_j"].as_f64().unwrap();
    assert!(
        close(out, entry - 270.0 * path * front, 2.5e-3 * entry),
        "{through}"
    );
    let first_out = out;
    let hash_before = at(&mut s).1;
    // The same board, made of something that stops the round, while the world plays: from the
    // next tick the round stops in it, e / R metres in.
    let answer = run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "resistance_mpa": 5400, "hard": true}),
    );
    assert_eq!(answer["created"], json!(false), "{answer}");
    let hash_after = at(&mut s).1;
    assert_ne!(hash_before, hash_after, "the table is in the state hash");
    let answer = shoot(&mut s, gun, 120);
    assert!(events(&answer, "penetrate").is_empty(), "{answer}");
    let hit = one(&answer, "hit");
    assert_eq!(
        (hit["target"].as_u64(), hit["material"].as_str()),
        (Some(board), Some("drywall")),
        "{hit}"
    );
    let energy = hit["energy_j"].as_f64().unwrap();
    let depth = hit["depth_m"].as_f64().unwrap();
    assert!(close(depth, energy * 0.6 / front / 5400.0, 1e-6), "{hit}");
    assert!(depth < 0.012, "{hit}");
    // The document is untouched while the world plays: the change is the running world's.
    assert_eq!(
        s.document().material("drywall").unwrap().resistance_mpa,
        270.0
    );
    assert_eq!(
        s.current_world()
            .material("drywall")
            .map(|d| (d.resistance_mpa, d.hard)),
        Some((5400.0, true))
    );
    // Back to what the table said: the next round goes through as the first one did.
    run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "resistance_mpa": 270, "hard": false}),
    );
    let answer = shoot(&mut s, gun, 120);
    let through = one(&answer, "penetrate");
    assert_eq!(through["energy_j"].as_f64(), Some(first_out), "{through}");
    assert_eq!(through["entry_energy_j"].as_f64(), Some(entry), "{through}");
    // Stopping the world throws the running one away.
    run(&mut s, "sim.stop", json!({}));
    assert_eq!(
        s.document().material("drywall"),
        range().material("drywall")
    );
}

#[test]
fn a_plate_a_character_wears_follows_its_material_while_the_world_plays() {
    let mut range = range();
    range
        .materials
        .insert("ceramic".into(), m(5000.0, true, 25.0, 60.0));
    let mut s = Session::new(range);
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0], 180.0, "ceramic");
    start(&mut s);
    // A plate of ceramic 20 mm thick stops the round: 40 J/mm2 against 5000 MPa is 8 mm.
    let answer = shoot(&mut s, gun, 30);
    let hit = one(&answer, "hit");
    assert_eq!(
        (hit["target"].as_u64(), hit["plate"].as_str()),
        (Some(target), Some("ceramic")),
        "{hit}"
    );
    assert!(
        close(
            hit["depth_m"].as_f64().unwrap(),
            hit["energy_j"].as_f64().unwrap() * 0.6 / front_mm2(5.7) / 5000.0,
            1e-6
        ),
        "{hit}"
    );
    // The same plate of a weaker ceramic, changed between two shots: the round goes through
    // it into the thorax, losing R times its path times its front over its penetrator.
    run(
        &mut s,
        "material.set",
        json!({"name": "ceramic", "resistance_mpa": 1500}),
    );
    let answer = shoot(&mut s, gun, 30);
    assert_eq!(
        answer["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["event"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["penetrate", "hit"],
        "{answer}"
    );
    let through = one(&answer, "penetrate");
    assert_eq!(
        (
            through["target"].as_u64(),
            through["material"].as_str(),
            through["zone"].as_str()
        ),
        (Some(target), Some("ceramic"), Some("thorax")),
        "{through}"
    );
    // The round comes in a little off the normal, so its path is a hair over 20 mm.
    let path = through["thickness_m"].as_f64().unwrap();
    assert!(close(path, 0.02, 1e-4), "{through}");
    let entry = through["entry_energy_j"].as_f64().unwrap();
    let e = entry * 0.6 / front_mm2(5.7);
    assert!(
        close(
            through["energy_j"].as_f64().unwrap(),
            entry * (1.0 - 1500.0 * path / e),
            2.5e-3 * entry
        ),
        "{through}"
    );
    let hit = one(&answer, "hit");
    assert_eq!(
        (hit["target"].as_u64(), hit["zone"].as_str()),
        (Some(target), Some("thorax")),
        "{hit}"
    );
    assert!(hit.get("plate").is_none(), "{hit}");
    // A plate keeps no record while its material does not wear; give the material a `wear`
    // block while the world plays and the next stopped round is kept, taken off and nothing is.
    assert!(
        run(&mut s, "entity.get", json!({"id": target}))
            .get("plates")
            .is_none()
    );
    run(
        &mut s,
        "material.set",
        json!({"name": "ceramic", "resistance_mpa": 5000,
               "wear": {"radius_m": 0.025, "loss_m_per_j": 1e-6, "fails_after_j": 2500}}),
    );
    let answer = shoot(&mut s, gun, 30);
    let hit = one(&answer, "hit");
    assert_eq!(hit["plate"], "ceramic", "{hit}");
    assert!(hit["plate_wear"].as_f64().unwrap() > 0.0, "{hit}");
    let listed = run(&mut s, "entity.get", json!({"id": target}));
    assert_eq!(listed["plates"][0]["material"], "ceramic", "{listed}");
    // ... and `plate.replace`, which needs a material that wears, works from then on.
    run(
        &mut s,
        "plate.replace",
        json!({"entity": target, "zone": "thorax"}),
    );
    assert!(
        run(&mut s, "entity.get", json!({"id": target}))
            .get("plates")
            .is_none()
    );
    // The `wear` taken off: a plate that took something keeps no more record of it.
    let answer = shoot(&mut s, gun, 30);
    assert_eq!(one(&answer, "hit")["plate"], "ceramic", "{answer}");
    assert!(
        run(&mut s, "entity.get", json!({"id": target}))
            .get("plates")
            .is_some(),
        "a stopped round is kept again"
    );
    run(
        &mut s,
        "material.set",
        json!({"name": "ceramic", "wear": null}),
    );
    assert!(
        run(&mut s, "entity.get", json!({"id": target}))
            .get("plates")
            .is_none()
    );
    // The document's ceramic is the one the world started with, untouched.
    assert_eq!(
        s.document().material("ceramic"),
        Some(&m(5000.0, true, 25.0, 60.0))
    );
}

#[test]
fn the_ground_bounces_a_round_once_its_material_says_so() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    // Ground of earth, which bounces nothing as the table numbers it.
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4, "material": "earth"}),
    );
    start(&mut s);
    run(&mut s, "sim.fire", json!({"entity": gun, "pitch_deg": -5}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert!(events(&answer, "ricochet").is_empty(), "{answer}");
    let hit = one(&answer, "hit");
    assert_eq!(
        (&hit["target"], hit["material"].as_str()),
        (&Value::Null, Some("earth")),
        "{hit}"
    );
    // The ground stops a round: no depth in it.
    assert!(hit.get("depth_m").is_none(), "{hit}");
    // Twenty degrees of it, while the world plays: the next round skips off.
    run(
        &mut s,
        "material.set",
        json!({"name": "earth", "ricochet_deg": 20}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun, "pitch_deg": -5}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 30}));
    let [skip] = events(&answer, "ricochet")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (&skip["target"], skip["material"].as_str()),
        (&Value::Null, Some("earth")),
        "{skip}"
    );
    assert!(
        skip["speed_mps"].as_f64().unwrap() < skip["entry_speed_mps"].as_f64().unwrap(),
        "{skip}"
    );
    assert_eq!(s.document().material("earth").unwrap().ricochet_deg, 0.0);
}

#[test]
fn what_a_hit_raises_follows_the_material_s_effect_set_while_the_world_plays() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    add_wall(
        &mut s,
        "Board",
        [0.0, 0.0, -10.006],
        [4.0, 3.0, 0.012],
        "drywall",
    );
    start(&mut s);
    let impacts = |s: &mut Session| -> Vec<u64> {
        run(s, "query.particles", json!({}))["runs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["source"] == "impact")
            .map(|r| {
                r["emitter"]["emission"]["params"]["count"]
                    .as_u64()
                    .unwrap()
            })
            .collect()
    };
    // A degree up: more than the board turns a round and gravity takes, so each leaves the
    // terrain without a burst on the ground behind the board, whatever its draw.
    let up = json!({"entity": gun, "pitch_deg": 1});
    // Drywall is soft: a hit raises the engine's dust, in and out.
    run(&mut s, "sim.fire", up.clone());
    run(&mut s, "sim.step", json!({"ticks": 45}));
    assert_eq!(impacts(&mut s), [36, 36]);
    run(&mut s, "effect.clear", json!({}));
    // What the material says now: fifty sparks.
    run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "effect": {"preset": "sparks", "count": 50}}),
    );
    run(&mut s, "sim.fire", up.clone());
    run(&mut s, "sim.step", json!({"ticks": 45}));
    assert_eq!(impacts(&mut s), [50, 50]);
    run(&mut s, "effect.clear", json!({}));
    // None at all, then the engine's default again.
    run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "effect": {"preset": "none"}}),
    );
    run(&mut s, "sim.fire", up.clone());
    run(&mut s, "sim.step", json!({"ticks": 45}));
    assert!(impacts(&mut s).is_empty());
    run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "effect": null}),
    );
    run(&mut s, "sim.fire", up.clone());
    run(&mut s, "sim.step", json!({"ticks": 45}));
    assert_eq!(impacts(&mut s), [36, 36]);
    assert!(s.document().material("drywall").unwrap().effect.is_none());
}

const HOUSE: &str = "models/house.glb";

/// A house whose model collides as its own geometry, with one part the asset says is made of
/// sheet steel.
fn add_house(s: &mut Session) -> u64 {
    s.set_model_bounds(BTreeMap::from([(
        HOUSE.to_string(),
        gamecraft_world::ModelBounds {
            min: [-4.0, 0.0, -0.15],
            max: [4.0, 4.0, 0.15],
        },
    )]));
    let id = run(
        s,
        "entity.add",
        json!({"name": "House", "position": [20, 0, 0], "components": [
            {"type": "model", "asset": "models/house.glb", "solid": true, "collider": "mesh"}]}),
    )["id"]
        .as_u64()
        .unwrap();
    s.set_model_parts(
        BTreeMap::from([(
            HOUSE.to_string(),
            vec![ModelBox {
                center: [0.0, 2.0, 0.0],
                half: [4.0, 2.0, 0.15],
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                roll_deg: 0.0,
            }],
        )]),
        BTreeMap::from([(HOUSE.to_string(), vec![Some("sheet_steel".to_string())])]),
    );
    id
}

#[test]
fn a_removal_is_refused_while_a_surface_names_it_and_works_when_none_does() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    let board = add_wall(
        &mut s,
        "Board",
        [0.0, 0.0, -10.006],
        [4.0, 3.0, 0.012],
        "drywall",
    );
    let target = add_soldier(&mut s, "Target", [5.0, 0.0, -10.0], 180.0, "concrete_block");
    let house = add_house(&mut s);
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4, "material": "earth"}),
    );
    // Each refusal names the material and every surface that names it.
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "drywall"}),
        &[
            "the material \"drywall\" is still made into 1 surface: entity 2 \"Board\" (its `material` component)",
        ],
    );
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "earth"}),
        &["the material \"earth\" is still made into 1 surface: the ground"],
    );
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "concrete_block"}),
        &["still made into 1 surface: entity 3 \"Target\" (a plate over thorax)"],
    );
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "sheet_steel"}),
        &["still made into 1 surface: entity 4 \"House\" (a collider part of models/house.glb"],
    );
    // The same while the world plays, and then one surface at a time.
    start(&mut s);
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "drywall"}),
        &["still made into 1 surface: entity 2 \"Board\""],
    );
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "material": null}),
    );
    assert_eq!(
        run(&mut s, "material.remove", json!({"name": "earth"})),
        Value::Null
    );
    run(
        &mut s,
        "entity.remove_component",
        json!({"id": target, "type": "plates"}),
    );
    run(&mut s, "material.remove", json!({"name": "concrete_block"}));
    // A model's part is the asset's to say: the command names it, and the entity goes first.
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "sheet_steel"}),
        &["entity 4 \"House\""],
    );
    run(&mut s, "entity.remove", json!({"id": house}));
    run(&mut s, "material.remove", json!({"name": "sheet_steel"}));
    // A material that went comes back as a new one, with what the command gives.
    run(
        &mut s,
        "material.set",
        json!({"name": "earth", "resistance_mpa": 100}),
    );
    run(
        &mut s,
        "entity.set_component",
        json!({"id": board, "component": {"type": "material", "material": "earth"}}),
    );
    run(&mut s, "material.remove", json!({"name": "drywall"}));
    // Gone from the running world, still in the document.
    let names: Vec<String> = run(&mut s, "world.inspect", json!({"entities": false}))["materials"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(names, ["earth"], "{names:?}");
    assert_eq!(s.document().materials.len(), 4);
    // A round at the board, now of a material that is there, meets that one.
    let answer = shoot(&mut s, gun, 60);
    let met = answer["events"].as_array().unwrap().first().unwrap();
    assert_eq!(
        (met["target"].as_u64(), met["material"].as_str()),
        (Some(board), Some("earth")),
        "{met}"
    );
    // Adding it again makes a new one, and the document is untouched throughout.
    let answer = run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "resistance_mpa": 270}),
    );
    assert_eq!(answer["created"], json!(true));
    assert_eq!(
        s.document().material("drywall").unwrap().deflect_mrad_per_m,
        300.0
    );
}

#[test]
fn a_journal_with_the_live_edits_replays_to_the_same_hash() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0]);
    add_wall(
        &mut s,
        "Board",
        [0.0, 0.0, -10.006],
        [4.0, 3.0, 0.012],
        "drywall",
    );
    start(&mut s);
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "resistance_mpa": 5400, "hard": true, "wear": {"radius_m": 0.025, "loss_m_per_j": 1e-5}}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "resistance_mpa": 270, "hard": false, "wear": null}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 60}));
    run(
        &mut s,
        "material.set",
        json!({"name": "wood", "resistance_mpa": 60}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let journal = s.journal().expect("a journal while playing");
    assert!(
        journal
            .entries
            .iter()
            .filter(|e| e.command == "material.set")
            .count()
            == 3
    );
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

#[test]
fn sim_undo_takes_a_live_material_change_back_with_its_turn() {
    let mut s = Session::new(range());
    run(&mut s, "view.set", json!({"turn_based": true}));
    add_wall(
        &mut s,
        "Board",
        [0.0, 0.0, -10.006],
        [4.0, 3.0, 0.012],
        "drywall",
    );
    // A soldier who walks a step each turn, well beside the board.
    let walker = add_soldier(&mut s, "Walker", [20.0, 0.0, 0.0], 0.0, "drywall");
    run(&mut s, "sim.start", json!({}));
    let start = at(&mut s);
    let turn = |s: &mut Session| {
        run(s, "sim.input", json!({"entity": walker, "forward": 1}));
        run(s, "sim.step", json!({"ticks": 1}))
    };
    turn(&mut s);
    let first = at(&mut s);
    assert_eq!((first.0, s.turns_kept()), (1, 1));
    // A world command changes the running world without a turn, and the hash moves with it.
    run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "resistance_mpa": 5400}),
    );
    assert_ne!(at(&mut s).1, first.1);
    assert_eq!(at(&mut s).0, 1);
    assert_eq!(s.turns_kept(), 1, "no turn was played");
    // The next turn is played on the changed world.
    turn(&mut s);
    let second = at(&mut s);
    assert_eq!((second.0, s.turns_kept()), (2, 2));
    assert_eq!(
        s.current_world()
            .material("drywall")
            .map(|d| d.resistance_mpa),
        Some(5400.0)
    );
    run(
        &mut s,
        "material.set",
        json!({"name": "drywall", "resistance_mpa": 60}),
    );
    assert_ne!(at(&mut s).1, second.1);
    // Both turns taken back, with what was changed between them: the start, to the bit.
    run(&mut s, "sim.undo", json!({"turns": 2}));
    assert_eq!(at(&mut s), start);
    assert_eq!(s.turns_kept(), 0);
    assert_eq!(
        s.current_world()
            .material("drywall")
            .map(|d| d.resistance_mpa),
        Some(270.0)
    );
    // One turn played again from the start is the first one again.
    turn(&mut s);
    assert_eq!(at(&mut s), first);
}

#[test]
fn a_live_change_leaves_the_running_world_as_if_the_document_had_said_it() {
    // What the live change says of drywall.
    let said = json!({
        "name": "drywall", "resistance_mpa": 5000, "hard": true, "density_kg_m3": 800,
        "wear": {"radius_m": 0.025, "loss_m_per_j": 1e-5, "fails_after_j": 2500},
        "effect": {"preset": "sparks", "count": 20},
    });
    // Two ranges: one that hears it from the document, one from the command while it plays.
    let mut from_document = range();
    from_document.materials.insert(
        "drywall".into(),
        Material {
            effect: Some(serde_json::from_value(said["effect"].clone()).unwrap()),
            resistance_mpa: 5000.0,
            hard: true,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 300.0,
            density_kg_m3: Some(800.0),
            spall: None,
            wear: Some(serde_json::from_value(said["wear"].clone()).unwrap()),
        },
    );
    let mut heard_live = Session::new(range());
    let mut from_document = Session::new(from_document);
    let mut answers = Vec::new();
    for (s, live) in [(&mut heard_live, true), (&mut from_document, false)] {
        let at_board = add_gun(s, [0.0, 0.0, 0.0]);
        let at_plate = add_gun(s, [5.0, 0.0, 0.0]);
        add_wall(
            s,
            "Board",
            [0.0, 0.0, -10.006],
            [4.0, 3.0, 0.012],
            "drywall",
        );
        add_soldier(s, "Target", [5.0, 0.0, -10.0], 180.0, "drywall");
        start(s);
        run(s, "sim.step", json!({"ticks": 30}));
        if live {
            run(s, "material.set", said.clone());
        }
        run(s, "sim.fire", json!({"entity": at_board}));
        run(s, "sim.fire", json!({"entity": at_plate}));
        let answer = run(s, "sim.step", json!({"ticks": 120}));
        answers.push((at(s), answer["events"].clone()));
    }
    assert_eq!(answers[0], answers[1]);
    // The stopped rounds wore the plates the same way.
    let worn: Vec<String> = answers[0]
        .1
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "hit" || e["event"] == "penetrate")
        .map(|e| {
            format!(
                "{} {}",
                e["event"].as_str().unwrap(),
                e["material"].as_str().unwrap_or("")
            )
        })
        .collect();
    assert_eq!(worn, ["hit drywall", "hit drywall"], "{worn:?}");
    assert_eq!(heard_live.current_world(), from_document.current_world());
    assert_eq!(
        heard_live
            .current_world()
            .material("drywall")
            .unwrap()
            .wear
            .as_ref()
            .unwrap()
            .loss_m_per_j,
        1e-5
    );
}
