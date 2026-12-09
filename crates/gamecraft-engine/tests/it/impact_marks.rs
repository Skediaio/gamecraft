//! The holes and dust a round leaves, through a session's commands (`docs/design/ballistics.md`,
//! *Impact marks*): a shot through a wall leaves an entry and an exit mark on its two sides, a
//! shot into the ground one, a shot at a character none, a round that glances off the ground a
//! scuff along its way; the marks start and stop with the
//! simulation, and the state hash is the same with or without anybody looking at them.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::{DEFAULT_CALIBRE_MM, Session};
use gamecraft_world::{Material, Terrain, TerrainSource, World};
use serde_json::{Value, json};

fn range() -> World {
    let mut w = World::new("Range", 11);
    w.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.materials.insert(
        "drywall".into(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 270.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 300.0,
            density_kg_m3: None,
            wear: None,
        },
    );
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn id(v: Value) -> u64 {
    v["id"].as_u64().unwrap()
}

fn add_gun(s: &mut Session) -> u64 {
    id(run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "diameter_mm": 5.7, "penetrator": 0.6}]}),
    ))
}

fn add_wall(s: &mut Session) {
    run(
        s,
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -10.006], "components": [
            {"type": "shape", "kind": "box", "size": [4.0, 3.0, 0.012]},
            {"type": "material", "material": "drywall"}]}),
    );
}

#[test]
fn a_shot_through_a_wall_leaves_a_hole_on_each_side() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    add_wall(&mut s);
    assert!(s.impact_marks().is_empty());
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    let marks: Vec<_> = s.impact_marks().marks().cloned().collect();
    assert_eq!(marks.len(), 2, "{marks:?}");
    assert!(
        marks.iter().all(|m| !m.is_scuff()),
        "a round that went through leaves holes, no scuff: {marks:?}"
    );
    let entry = marks.iter().find(|m| !m.exit).expect("an entry mark");
    let exit = marks.iter().find(|m| m.exit).expect("an exit mark");
    assert_eq!(entry.material.as_deref(), Some("drywall"));
    assert!((entry.point[2] + 10.0).abs() < 0.02, "{entry:?}");
    assert!(exit.point[2] < entry.point[2], "{entry:?} {exit:?}");
    // The wall's near face looks back at the gun, its far side away from it.
    assert!(entry.normal[2] > 0.9 && exit.normal[2] < -0.9);
    assert_eq!(entry.calibre_mm, 5.7, "the launcher's diameter");
    // Starting again forgets them.
    run(&mut s, "sim.stop", json!({}));
    assert!(s.impact_marks().is_empty());
}

#[test]
fn a_shot_at_a_character_leaves_no_mark_and_the_hash_is_the_same() {
    let hash_of = |with_marks_asked: bool| {
        let mut s = Session::new(range());
        let gun = add_gun(&mut s);
        run(
            &mut s,
            "entity.add",
            json!({"name": "Target", "position": [0, 0, -20], "components": [
                {"type": "character"}, {"type": "health"}, {"type": "hit_zones"}]}),
        );
        run(&mut s, "sim.start", json!({}));
        run(&mut s, "sim.fire", json!({"entity": gun}));
        let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
        if with_marks_asked {
            let _ = s.impact_marks().marks().count();
        }
        assert!(
            answer["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["event"] == "hit"),
            "the round hit the character: {answer}"
        );
        assert!(s.impact_marks().is_empty(), "a body is not marked");
        answer["hash"].clone()
    };
    assert_eq!(hash_of(false), hash_of(true));
}

#[test]
fn a_shot_into_the_ground_leaves_a_mark_of_the_default_calibre() {
    let mut s = Session::new(range());
    // A launcher that names no diameter, fired at the ground.
    let gun = id(run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "position": [0, 1, 0], "components": [{"type": "character"}, {"type": "launcher",
            "muzzle_velocity_mps": 300, "mass_kg": 0.01, "ballistic_coefficient": 100,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05}]}),
    ));
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": gun, "pitch_deg": -45}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"seconds": 1}));
    let marks: Vec<_> = s.impact_marks().marks().cloned().collect();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].material, None);
    assert_eq!(marks[0].calibre_mm, DEFAULT_CALIBRE_MM);
    assert!(marks[0].normal[1] > 0.9, "the ground faces up: {marks:?}");
}

fn triple(v: &Value) -> [f64; 3] {
    [0, 1, 2].map(|i| v[i].as_f64().unwrap())
}

#[test]
fn a_round_that_glances_off_the_ground_leaves_one_scuff_along_its_way_and_no_hole() {
    let hash_of = |with_marks_asked: bool| {
        let mut w = range();
        w.materials.insert(
            "earth".into(),
            Material {
                spall: None,
                effect: None,
                resistance_mpa: 100.0,
                hard: false,
                ricochet_deg: 20.0,
                deflect_mrad_per_m: 500.0,
                density_kg_m3: None,
                wear: None,
            },
        );
        w.terrain.as_mut().unwrap().material = Some("earth".into());
        let mut s = Session::new(w);
        let gun = id(run(
            &mut s,
            "entity.add",
            json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "character"},
                {"type": "launcher", "muzzle_velocity_mps": 922, "mass_kg": 0.00402,
                "ballistic_coefficient": 135, "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30,
                "damage_per_joule": 0.05, "diameter_mm": 5.7, "penetrator": 0.6}]}),
        ));
        run(&mut s, "sim.start", json!({}));
        // Ten degrees down into ground that bounces a round below twenty.
        run(
            &mut s,
            "sim.input",
            json!({"entity": gun, "pitch_deg": -10}),
        );
        run(&mut s, "sim.fire", json!({"entity": gun}));
        // A sixth of a second: the round has met the ground and is far from coming down again.
        let answer = run(&mut s, "sim.step", json!({"ticks": 10}));
        let events = answer["events"].as_array().unwrap();
        let bounces: Vec<&Value> = events.iter().filter(|e| e["event"] == "ricochet").collect();
        assert_eq!(bounces.len(), 1, "one bounce: {answer}");
        assert!(
            events.iter().all(|e| e["event"] != "hit"),
            "it flew on: {answer}"
        );
        if with_marks_asked {
            let marks: Vec<_> = s.impact_marks().marks().cloned().collect();
            assert_eq!(marks.len(), 1, "exactly one mark, the scuff: {marks:?}");
            let scuff = &marks[0];
            assert!(scuff.is_scuff() && !scuff.exit, "{scuff:?}");
            // At the point of the bounce, on the ground, of the launcher's round.
            assert_eq!(scuff.point, triple(&bounces[0]["point"]));
            assert_eq!(scuff.tick, bounces[0]["tick"].as_u64().unwrap());
            assert!(scuff.normal[1] > 0.99, "the ground faces up: {scuff:?}");
            assert_eq!(scuff.material.as_deref(), Some("earth"));
            assert_eq!(scuff.calibre_mm, 5.7);
            // Along the way the round flies on, as far as that lies in the ground: level, a
            // unit vector, the same heading as the event's `direction`.
            let along = scuff.along.unwrap();
            let way = triple(&bounces[0]["direction"]);
            let level = (way[0] * way[0] + way[2] * way[2]).sqrt();
            assert!(way[1] > 0.0 && level > 0.9, "it left the ground: {way:?}");
            assert!(along[1].abs() < 1e-12, "{along:?}");
            assert!(
                (along[0] - way[0] / level).abs() < 1e-9
                    && (along[2] - way[2] / level).abs() < 1e-9,
                "{along:?} against {way:?}"
            );
        }
        answer["hash"].clone()
    };
    // Nobody looking at the marks changes nothing of the simulation.
    assert_eq!(hash_of(false), hash_of(true));
}
