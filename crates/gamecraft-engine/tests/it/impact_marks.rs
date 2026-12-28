//! The holes and dust a round leaves, through a session's commands (`docs/design/ballistics.md`,
//! *Impact marks*): a shot through a wall leaves an entry and an exit mark on its two sides, a
//! shot into the ground one, a shot at a character one on its body that follows it when it is
//! moved and turned, a shot at a crate that is a rigid body one that follows a teleport, a
//! round that glances off the ground or off a steel plate a scuff along its way; the marks
//! start and stop with the simulation, and the state hash is the same with or without anybody
//! looking at them.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::{Anchor, DEFAULT_CALIBRE_MM, Session};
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

/// Where each mark is now, as the running simulation has what it stays on.
fn marks_now(s: &Session) -> Vec<(gamecraft_engine::Placed, bool)> {
    let Some(sim) = s.live() else {
        return Vec::new();
    };
    s.impact_marks()
        .marks()
        .map(|m| {
            (
                m.in_world(
                    |id| sim.world().entity(id),
                    |id| sim.posture(id),
                    |id| sim.seated_place(id),
                )
                .expect("on what is in the world"),
                m.on_body(),
            )
        })
        .collect()
}

fn near(a: [f64; 3], b: [f64; 3], within: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= within)
}

fn eid(id: u64) -> gamecraft_world::EntityId {
    gamecraft_world::EntityId(id)
}

#[test]
fn a_shot_at_a_character_leaves_a_mark_on_its_body_that_follows_it_and_the_hash_is_the_same() {
    let hash_of = |with_marks_asked: bool| {
        let mut s = Session::new(range());
        let gun = add_gun(&mut s);
        let target = id(run(
            &mut s,
            "entity.add",
            json!({"name": "Target", "position": [0, 0, -20], "components": [
                {"type": "character"}, {"type": "health"}, {"type": "hit_zones"}]}),
        ));
        run(&mut s, "sim.start", json!({}));
        run(&mut s, "sim.fire", json!({"entity": gun}));
        let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
        let events = answer["events"].as_array().unwrap();
        let hits: Vec<&Value> = events
            .iter()
            .filter(|e| e["event"] == "hit" && e["target"] == target)
            .collect();
        assert_eq!(hits.len(), 1, "the round hit the character once: {answer}");
        assert!(hits[0]["zone"].is_string(), "in a zone: {}", hits[0]);
        let went_through = events
            .iter()
            .filter(|e| e["event"] == "penetrate" && e["target"] == target)
            .count();
        // One mark where it went in, and an entry and an exit for every zone it passed.
        let marks: Vec<_> = s.impact_marks().marks().cloned().collect();
        assert_eq!(
            marks.len(),
            1 + 2 * went_through,
            "a character is marked: {marks:?}"
        );
        assert!(marks.iter().all(|m| m.on_body()), "{marks:?}");
        assert!(
            marks.iter().all(
                |m| matches!(m.on, Some(Anchor::Body { entity, .. }) if entity == eid(target))
            ),
            "{marks:?}"
        );
        if with_marks_asked {
            // Where the body stands (still, facing the gun): the round entered a zone under
            // the skin, and the mark is on the skin over it: the same height, one radius of
            // the standing capsule (0.3 m) ahead of its axis, on the side the body faces. The
            // mark is on the body, so it raises no dust.
            let then = marks_now(&s);
            assert_eq!(then.len(), marks.len());
            let hit_at = triple(&hits[0]["point"]);
            let first = &then[0].0;
            assert!(
                (first.point[0] - hit_at[0]).abs() < 1e-6
                    && (first.point[1] - hit_at[1]).abs() < 1e-6
                    && (first.point[2] + 20.0 - 0.3).abs() < 1e-6,
                "{first:?} over {hit_at:?}"
            );
            assert!(
                near(first.normal, [0.0, 0.0, 1.0], 1e-6),
                "{:?}",
                first.normal
            );
            assert!(then.iter().all(|p| p.1 && p.0.along.is_none()));

            // Moved and turned by a command while the world plays: each mark is the same
            // place on the body, 5 m on and facing back the way it faced.
            run(
                &mut s,
                "entity.set",
                json!({"id": target, "position": [5, 0, -20], "rotation_y_deg": 180}),
            );
            let base_then = [0.0, 0.0, -20.0];
            let base_now = [5.0, 0.0, -20.0];
            let offset =
                |p: [f64; 3], base: [f64; 3]| [p[0] - base[0], p[1] - base[1], p[2] - base[2]];
            for (was, (now, _)) in then.iter().zip(marks_now(&s)) {
                let o = offset(was.0.point, base_then);
                assert!(
                    near(
                        now.point,
                        [base_now[0] - o[0], base_now[1] + o[1], base_now[2] - o[2]],
                        1e-6
                    ),
                    "{:?} moved to {:?}",
                    was.0.point,
                    now.point
                );
                let n = was.0.normal;
                assert!(
                    near(now.normal, [-n[0], n[1], -n[2]], 1e-6),
                    "{n:?} turned to {:?}",
                    now.normal
                );
            }
            assert!(marks_now(&s).iter().all(|p| p.1), "still on the body");
        }
        answer["hash"].clone()
    };
    // Nobody looking at the marks changes nothing of the simulation.
    assert_eq!(hash_of(false), hash_of(true));
}

#[test]
fn a_shot_at_a_crate_that_is_a_rigid_body_leaves_a_mark_that_follows_a_teleport() {
    let mut s = Session::new(range());
    // A crate 2 m tall: the round leaves a bare launcher's bore about a metre up, and meets
    // the crate's near face there.
    let gun = id(run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0.5, 0], "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "diameter_mm": 5.7, "penetrator": 0.6}]}),
    ));
    let case = id(run(
        &mut s,
        "entity.add",
        json!({"name": "Case", "position": [0, 0, -10], "components": [
            {"type": "shape", "kind": "box", "size": [1.0, 2.0, 1.0]},
            {"type": "body", "mass_kg": 20}]}),
    ));
    run(&mut s, "sim.start", json!({}));
    // A tick at a time until the round is in the crate, then read the mark at once.
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let mut hit = None;
    let mut last = Value::Null;
    for _ in 0..60 {
        let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
        if let Some(e) = answer["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["event"] == "hit" && e["target"] == case)
        {
            hit = Some(e.clone());
            break;
        }
        last = answer;
    }
    let hit = hit.unwrap_or_else(|| panic!("the round hit the crate: {last}"));
    let marks: Vec<_> = s.impact_marks().marks().cloned().collect();
    assert_eq!(marks.len(), 1, "one hole in the crate: {marks:?}");
    assert!(!marks[0].on_body() && !marks[0].is_scuff());
    assert!(
        matches!(marks[0].on, Some(Anchor::Entity { entity, .. }) if entity == eid(case)),
        "{:?}",
        marks[0].on
    );
    assert_eq!(marks[0].material, None, "the crate names no material");
    let was = marks_now(&s);
    assert_eq!(was.len(), 1);
    assert!(
        near(was[0].0.point, triple(&hit["point"]), 0.01),
        "{:?} against {:?}",
        was[0].0.point,
        triple(&hit["point"])
    );
    // The near face, looking back at the gun (to the settling of the body: a hundredth of a
    // degree).
    assert!(
        near(was[0].0.normal, [0.0, 0.0, 1.0], 1e-4),
        "{:?}",
        was[0].0.normal
    );

    // Teleported 5 m east and turned a quarter: the hole went with it.
    run(
        &mut s,
        "body.teleport",
        json!({"entity": case, "position": [5, 0, -10], "yaw_deg": 90, "still": true}),
    );
    let now = marks_now(&s);
    let e = s.live().unwrap().world().entity(eid(case)).unwrap();
    assert_eq!(e.position, [5.0, 0.0, -10.0]);
    let local = |p: [f64; 3], base: [f64; 3]| [p[0] - base[0], p[1] - base[1], p[2] - base[2]];
    let before = local(was[0].0.point, [0.0, 0.0, -10.0]);
    let after = local(now[0].0.point, e.position);
    // (To a millimetre: the crate settled with a tilt of a hundredth of a degree.)
    assert!(
        near(after, [before[2], before[1], -before[0]], 1e-3),
        "turned with the crate: {before:?} then {after:?}"
    );
    // The face the hole is in looks east now (to the settling of the body).
    assert!(
        near(now[0].0.normal, [1.0, 0.0, 0.0], 1e-4),
        "the way out turned too: {:?}",
        now[0].0.normal
    );
}

#[test]
fn a_round_that_glances_off_a_steel_plate_leaves_a_scuff_that_stays_on_the_plate() {
    let mut w = range();
    w.materials.insert(
        "steel".into(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 400.0,
            hard: true,
            ricochet_deg: 20.0,
            deflect_mrad_per_m: 100.0,
            density_kg_m3: Some(7850.0),
            wear: None,
        },
    );
    let mut s = Session::new(w);
    let gun = id(run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "character"},
            {"type": "launcher", "muzzle_velocity_mps": 922, "mass_kg": 0.00402,
            "ballistic_coefficient": 135, "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30,
            "damage_per_joule": 0.05, "diameter_mm": 5.7, "penetrator": 0.6}]}),
    ));
    let plate = id(run(
        &mut s,
        "entity.add",
        json!({"name": "Plate", "position": [0, 0, -10], "components": [
            {"type": "shape", "kind": "box", "size": [4.0, 0.02, 4.0]},
            {"type": "material", "material": "steel"},
            {"type": "body", "mass_kg": 50}]}),
    ));
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": gun, "pitch_deg": -10}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let mut bounced = None;
    for _ in 0..30 {
        let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
        if let Some(e) = answer["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["event"] == "ricochet" && e["target"] == plate)
        {
            bounced = Some(e.clone());
            break;
        }
    }
    let bounced = bounced.expect("the round glanced off the plate");
    let marks: Vec<_> = s.impact_marks().marks().cloned().collect();
    assert_eq!(marks.len(), 1, "one scuff: {marks:?}");
    let scuff = &marks[0];
    assert!(scuff.is_scuff() && !scuff.on_body());
    assert!(matches!(scuff.on, Some(Anchor::Entity { entity, .. }) if entity == eid(plate)));
    assert_eq!(scuff.material.as_deref(), Some("steel"));
    let was = marks_now(&s);
    assert!(near(was[0].0.point, triple(&bounced["point"]), 0.01));
    // A scuff has a way: the round's as it glanced off, a low one (it rises little).
    let way = was[0].0.along.expect("a scuff has a way");
    let long = way.iter().map(|c| c * c).sum::<f64>().sqrt();
    assert!((long - 1.0).abs() < 1e-6 && way[1].abs() < 0.1, "{way:?}");

    // The plate thrown 5 m east and turned a quarter: the scuff and its way turned with it.
    run(
        &mut s,
        "body.teleport",
        json!({"entity": plate, "position": [5, 0, -10], "yaw_deg": 90, "still": true}),
    );
    let now = marks_now(&s);
    let local = |p: [f64; 3], base: [f64; 3]| [p[0] - base[0], p[1] - base[1], p[2] - base[2]];
    let before = local(was[0].0.point, [0.0, 0.0, -10.0]);
    let after = local(now[0].0.point, [5.0, 0.0, -10.0]);
    // (To a millimetre: the plate settled with a tilt of a hundredth of a degree.)
    assert!(
        near(after, [before[2], before[1], -before[0]], 1e-3),
        "{before:?} then {after:?}"
    );
    let turned = now[0].0.along.expect("still a scuff");
    assert!(
        near(turned, [way[2], way[1], -way[0]], 1e-3),
        "{way:?} turned to {turned:?}"
    );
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

#[test]
fn a_man_shot_dead_stops_nothing_where_he_stood_and_no_mark_stays_in_the_air() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    let man = id(run(
        &mut s,
        "entity.add",
        json!({"name": "Man", "position": [0, 0, -3], "components": [
            {"type": "character"}, {"type": "health"}, {"type": "hit_zones"}]}),
    ));
    run(&mut s, "sim.start", json!({}));
    let fire = |s: &mut Session, times: usize| {
        for _ in 0..times {
            run(s, "sim.fire", json!({"entity": gun}));
            run(s, "sim.step", json!({"ticks": 10}));
        }
    };
    fire(&mut s, 3);
    assert!(
        s.live()
            .unwrap()
            .world()
            .entity(eid(man))
            .unwrap()
            .is_down()
    );
    run(&mut s, "sim.step", json!({"ticks": 200}));
    let on_him = s.placed_marks().len();
    assert!(on_him >= 1);
    for up in [0.8, 0.9, 1.2, 1.5, 1.65, 1.75] {
        let hit = run(
            &mut s,
            "query.raycast",
            json!({"origin": [0, up, 0], "direction": [0, 0, -1], "max_m": 10}),
        );
        assert_eq!(hit["hit"], false, "{up} m over his place: {hit}");
    }
    fire(&mut s, 4);
    let marks = s.placed_marks();
    assert_eq!(
        marks.len(),
        on_him,
        "four rounds over him left a mark: {marks:?}"
    );
    assert!(marks.iter().all(|m| m.point[1] < 0.75), "{marks:?}");
    // He is taken out of the world, and his marks go with him.
    run(&mut s, "entity.remove", json!({"id": man}));
    assert!(s.placed_marks().is_empty());
}

#[test]
fn a_wall_that_is_taken_away_takes_its_marks_with_it() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s);
    add_wall(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(s.placed_marks().len(), 2);
    run(&mut s, "entity.remove", json!({"id": "Wall"}));
    assert!(s.placed_marks().is_empty());
}
