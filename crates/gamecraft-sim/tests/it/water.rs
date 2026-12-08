//! Water in the simulation: a character wades, slower by the depth, at the documented numbers;
//! deep water is refused; a character in deep water gets out; a world without water is
//! unchanged; hostile outlines never panic; what meets the surface going down, a round or a
//! landing, is said once as a `splash` event, where it met it; a round in water is slowed by
//! the water and spent, a grazing one skips off the surface, and a shot that meets no water
//! is the shot it always was, to the bit (`docs/design/ballistics.md`, *In water`).

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, flat_world, pos, settle, walk};
use gamecraft_sim::{
    DT, Event, EventKind, Input, Sim, WADE_FREE_DEPTH_M, WADE_MAX_DEPTH_M, WADE_SLOWEST_SHARE,
    wade_share,
};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Launcher, MadeOf, Shape, ShapeKind, Sound,
    Water, World,
};
use serde_json::json;

/// A flat world with a pond: water `level` high (so `level` deep over the flat ground at 0)
/// from x = 2 to x = 12, z from -20 to 20. Its west edge is at x = 2.
fn pond(level: f64) -> World {
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "Pond".into(),
            position: [7.0, level, 0.0],
            components: vec![Component::Water(Water::new(
                0.0,
                vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// A default character's walking speed, metres per second.
fn speed() -> f64 {
    gamecraft_world::Character::default().walk_speed_mps
}

/// Where a walker is after 10 s walking east from x = -3 through the pond's water at the share
/// `share` of its speed: 188 ticks of dry land (the 189th starts inside the pond), then 412
/// ticks of water.
fn after_ten_seconds(share: f64) -> f64 {
    let dry = (5.0 / (speed() * DT)).ceil();
    let wet = 600.0 - dry;
    -3.0 + dry * speed() * DT + wet * share * speed() * DT
}

/// Walks east (yaw -90) from x = -3 for `ticks` and returns where the character is.
fn walk_east(world: World, ticks: u32) -> (Sim, EntityId) {
    let mut world = world;
    let id = add_character(&mut world, [-3.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(-90.0)).unwrap();
    sim.step(ticks);
    (sim, id)
}

#[test]
fn the_documented_depths_slow_a_walker_as_written() {
    let ticks = 600;
    // 10 s: 5 m of dry land from x = -3 to the pond's edge at x = 2, then water.
    for (level, share) in [
        (0.0, 1.0),
        (WADE_FREE_DEPTH_M, 1.0),
        (1.0, 0.7),
        (1.4, 0.46),
    ] {
        assert!(
            (wade_share(Some(level)) - share).abs() < 1e-12,
            "{level}: {share}"
        );
    }
    // Knee-deep: as fast as on dry land (16 m in 10 s, past the pond's far end at x = 12).
    let (sim, id) = walk_east(pond(WADE_FREE_DEPTH_M), ticks);
    let [x, y, z] = pos(&sim, id);
    assert!((x - 13.0).abs() < 1e-9, "x {x}");
    assert!(y.abs() < 1e-9 && z.abs() < 1e-9);
    // Waist-deep (1.0 m): 0.7 of the speed in the water.
    let (sim, id) = walk_east(pond(1.0), ticks);
    let [x, _, _] = pos(&sim, id);
    let expected = after_ten_seconds(0.7);
    assert!((x - expected).abs() < 1e-9, "x {x}, expected {expected}");
    assert_eq!(sim.water_depth(id), Some(1.0));
    // 1.4 m: 0.46 of the speed.
    let (sim, id) = walk_east(pond(1.4), ticks);
    let [x, _, _] = pos(&sim, id);
    let expected = after_ten_seconds(wade_share(Some(1.4)));
    assert!((x - expected).abs() < 1e-9, "x {x}, expected {expected}");
}

#[test]
fn deep_water_is_refused_and_a_character_in_it_gets_out() {
    // 2 m deep: the walker stops at the pond's edge and stays there.
    let (sim, id) = walk_east(pond(2.0), 600);
    let [x, _, _] = pos(&sim, id);
    assert!(x < 2.0 && x > 1.9, "x {x}");
    assert_eq!(sim.water_depth(id), None, "still on dry land");
    // Exactly at the limit the water is wadeable (the slowest share).
    let (sim, id) = walk_east(pond(WADE_MAX_DEPTH_M), 600);
    let [x, _, _] = pos(&sim, id);
    let expected = after_ten_seconds(WADE_SLOWEST_SHARE);
    assert!((x - expected).abs() < 1e-9, "x {x}, expected {expected}");
    // A character dropped in the middle of the deep pond moves at the slowest share and
    // walks out onto dry land, where it is not held back any more.
    let mut world = pond(2.0);
    let id = add_character(&mut world, [7.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(90.0)).unwrap();
    assert_eq!(sim.water_depth(id), Some(2.0));
    sim.step(150);
    // 2.5 s at 0.4 x 1.6 m/s = 1.6 m west: still in the water, wading.
    let [x, _, _] = pos(&sim, id);
    assert!((x - (7.0 - 0.4 * 1.6 * 2.5)).abs() < 1e-9, "x {x}");
    sim.step(600);
    let [x, y, _] = pos(&sim, id);
    // Then 3.4 m of water at 0.64 m/s and the rest (4.69 s) on dry land at full speed:
    // about 7.5 m past the edge.
    assert!((x + 5.5).abs() < 0.05, "x {x}");
    assert!(x < 2.0, "out of the water: x {x}");
    assert!(y.abs() < 1e-9);
    assert_eq!(sim.water_depth(id), None);
    // Back east it is refused at the edge again.
    sim.set_input(id, walk(-90.0)).unwrap();
    sim.step(600);
    let [x, _, _] = pos(&sim, id);
    assert!(x < 2.0 && x > 1.9, "x {x}");
}

#[test]
fn water_everywhere_and_the_highest_surface_count() {
    // The sea at y = 0.3 over flat ground: 0.3 m deep everywhere, wadeable at full speed...
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "Sea".into(),
            position: [0.0, 0.3, 0.0],
            components: vec![Component::Water(Water::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let (sim, id) = walk_east(world, 600);
    let [x, _, _] = pos(&sim, id);
    assert!((x - 13.0).abs() < 1e-9, "x {x}");
    assert_eq!(sim.water_depth(id), Some(0.3));
    // ... and a deep pond inside it is refused.
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "Sea".into(),
            position: [0.0, 0.3, 0.0],
            components: vec![Component::Water(Water::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Pit".into(),
            position: [7.0, 0.3, 0.0],
            components: vec![Component::Water(Water::new(
                2.0,
                vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let (sim, id) = walk_east(world, 600);
    let [x, _, _] = pos(&sim, id);
    assert!(x < 2.0 && x > 1.9, "x {x}");
    assert_eq!(sim.water_depth(id), Some(0.3));
    assert!(sim.has_water());
}

#[test]
fn a_world_without_water_moves_as_before_to_the_bit() {
    // The same walk with and without a pond the walker never enters: every position and the
    // state hash are the same, tick by tick.
    let mut dry = flat_world(0.0);
    let a = add_character(&mut dry, [-3.0, 0.0, 0.0]);
    let mut wet = dry.clone();
    wet.add_entity(EntityDraft {
        name: "Far pond".into(),
        position: [100.0, 1.0, 100.0],
        components: vec![Component::Water(Water::new(
            0.0,
            vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
        ))],
        ..EntityDraft::default()
    })
    .unwrap();
    let mut sims = [Sim::new(dry).unwrap(), Sim::new(wet).unwrap()];
    assert!(!sims[0].has_water() && sims[1].has_water());
    for sim in &mut sims {
        sim.set_input(
            a,
            Input {
                forward: 1.0,
                right: 0.3,
                yaw_deg: 20.0,
                jump: true,
                ..Input::default()
            },
        )
        .unwrap();
    }
    for _ in 0..120 {
        for sim in &mut sims {
            sim.step(1);
        }
        assert_eq!(
            pos(&sims[0], a),
            pos(&sims[1], a),
            "tick by tick, to the bit"
        );
        assert_eq!(sims[0].body(a), sims[1].body(a));
    }
    assert_eq!(sims[0].water_depth(a), None);
    // An untouched walker settles the same on dry land.
    let mut world = pond(1.0);
    let far = add_character(&mut world, [-60.0, 5.0, 40.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.step(180);
    let [_, y, _] = pos(&sim, far);
    assert!(y.abs() < 1e-9 && sim.water_depth(far).is_none(), "y {y}");
}

#[test]
fn hostile_outlines_and_depths_never_panic() {
    let world = flat_world(0.0);
    // A self-intersecting outline, huge coordinates and a bow-tie: covered or not, never a panic.
    for outline in [
        vec![[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]],
        vec![[-1e6, -1e6], [1e6, 1e6], [1e6, -1e6], [-1e6, 1e6]],
        vec![[0.0, 0.0], [0.01, 0.0], [0.0, 0.01]],
    ] {
        let mut w = world.clone();
        w.add_entity(EntityDraft {
            name: "Odd".into(),
            position: [0.0, 1e6, 0.0],
            components: vec![Component::Water(Water::new(0.0, outline))],
            ..EntityDraft::default()
        })
        .unwrap();
        let id = add_character(&mut w, [0.0, 0.0, 0.0]);
        let mut sim = Sim::new(w).unwrap();
        sim.set_input(
            id,
            Input {
                forward: 1.0,
                right: 1.0,
                yaw_deg: 1e300,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(30);
        let [x, y, z] = pos(&sim, id);
        assert!(x.is_finite() && y.is_finite() && z.is_finite());
        let _ = sim.water_depth(id);
    }
    // A character at the coordinate limit with a surface beyond it.
    let mut w = flat_world(0.0);
    w.add_entity(EntityDraft {
        name: "High".into(),
        position: [0.0, 1e6, 0.0],
        components: vec![Component::Water(Water::new(1.0, Vec::new()))],
        ..EntityDraft::default()
    })
    .unwrap();
    let sim = Sim::new(w).unwrap();
    assert!(!sim.has_water(), "a surface beyond the limit is no water");
    assert_eq!(sim.water_depth(EntityId(1)), None);
}

/// A launcher on a post at `at`, firing an M855 without spread.
fn add_gun(w: &mut World, at: [f64; 3]) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(Launcher {
            muzzle_velocity_mps: 922.0,
            mass_kg: 0.00402,
            ballistic_coefficient: 135.0,
            dispersion_mrad: 0.0,
            rate_s: 0.1,
            magazine: 30,
            reload_s: 2.5,
            damage_per_joule: 0.05,
            muzzle_height_m: 1.5,
            max_flight_s: 10.0,
            diameter_mm: Some(5.7),
            penetrator: 0.6,
            ..Launcher::default()
        })],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The events of one shot of `gun` at `yaw`, `pitch`, until the round is gone.
fn shoot(world: World, gun: EntityId, yaw_deg: f64, pitch_deg: f64) -> (Sim, Vec<Event>) {
    let mut sim = Sim::new(world).unwrap();
    sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
    let mut all = Vec::new();
    for _ in 0..660 {
        sim.step(1);
        all.extend(sim.take_events());
        if sim.projectiles().is_empty() && sim.tick() > 1 {
            break;
        }
    }
    (sim, all)
}

/// The first event named `name`, as JSON (a test reads the fields it does not destructure).
fn named(events: &[Event], name: &str) -> Option<serde_json::Value> {
    events
        .iter()
        .find(|e| e.kind.name() == name)
        .map(|e| serde_json::to_value(&e.kind).unwrap())
}

/// The entity with the `water` component of `world`, when it is the only one.
fn the_water(world: &World) -> EntityId {
    world
        .entities()
        .find(|e| e.water().is_some())
        .map(|e| e.id)
        .unwrap()
}

#[test]
fn a_round_that_meets_the_surface_of_a_pond_is_said_to_splash_there_and_goes_into_it() {
    // The pond is 1 m deep from x = 2 to 12. A round from the origin, east and 10 degrees
    // down, leaves the muzzle 1.5 m up and crosses the level 2.84 m along its way.
    let mut w = pond(1.0);
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let (sim, events) = shoot(w, gun, -90.0, -10.0);
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["splash", "spent"], "{events:?}");
    let EventKind::Splash {
        projectile,
        who,
        target,
        point,
        speed_mps,
    } = &events[0].kind
    else {
        panic!("{events:?}")
    };
    assert_eq!(*who, gun);
    assert!(projectile.is_some());
    assert!(
        sim.world()
            .entity(*target)
            .is_some_and(|e| e.water().is_some())
    );
    assert!(
        (point[1] - 1.0).abs() < 1e-9 && (point[0] - 2.84).abs() < 0.05,
        "{point:?}"
    );
    assert!((point[2]).abs() < 1e-3, "{point:?}");
    assert!(*speed_mps > 900.0 && *speed_mps < 922.0, "{speed_mps}");
    // Ten degrees is over the critical angle: the round went in, and the water spent it
    // within a metre of the surface. Nothing reached the bed, 5.8 m along its way.
    let spent = named(&events, "spent").unwrap();
    let point = spent["point"].as_array().unwrap();
    let (x, y) = (point[0].as_f64().unwrap(), point[1].as_f64().unwrap());
    assert!(x > 2.84 && x < 4.2, "{spent}");
    assert!(y < 1.0 && y > 0.7, "{spent}");
    assert_eq!(spent["medium"], json!("water"));
    assert_eq!(spent["shooter"], json!(gun));
    assert!(sim.projectiles().is_empty());

    // The same shot outside the pond's outline (30 m to the side): no splash, a hit alone.
    let mut w = pond(1.0);
    let gun = add_gun(&mut w, [0.0, 0.0, 30.0]);
    let (_sim, events) = shoot(w, gun, -90.0, -10.0);
    assert_eq!(
        events.iter().map(|e| e.kind.name()).collect::<Vec<_>>(),
        ["hit"]
    );

    // Water everywhere (no outline) 1 m deep: the same round splashes where it crosses.
    let mut w = flat_world(0.0);
    w.add_entity(EntityDraft {
        name: "Sea".into(),
        position: [0.0, 1.0, 0.0],
        components: vec![Component::Water(Water::new(0.0, Vec::new()))],
        ..EntityDraft::default()
    })
    .unwrap();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let (_sim, events) = shoot(w, gun, -90.0, -10.0);
    let splashes: Vec<&Event> = events
        .iter()
        .filter(|e| e.kind.name() == "splash")
        .collect();
    assert_eq!(splashes.len(), 1, "{events:?}");
    // A surface below the ground is no water: nothing is said.
    let mut w = flat_world(0.0);
    w.add_entity(EntityDraft {
        name: "Dry".into(),
        position: [0.0, -1.0, 0.0],
        components: vec![Component::Water(Water::new(0.0, Vec::new()))],
        ..EntityDraft::default()
    })
    .unwrap();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let (_sim, events) = shoot(w, gun, -90.0, -10.0);
    assert_eq!(
        events.iter().map(|e| e.kind.name()).collect::<Vec<_>>(),
        ["hit"]
    );
}

#[test]
fn a_character_that_lands_in_water_splashes_where_its_feet_went_in() {
    // Dropped 3 m over the pond (1 m deep: it lands on the bed, hurt by the fall): one splash
    // at the surface over its feet, said with the fall.
    let mut w = pond(1.0);
    let id = w
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [7.0, 3.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    let mut all = Vec::new();
    for _ in 0..120 {
        sim.step(1);
        all.extend(sim.take_events());
    }
    let names: Vec<&str> = all.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["fall", "splash"], "{all:?}");
    let EventKind::Splash {
        projectile,
        who,
        target,
        point,
        speed_mps,
    } = &all[1].kind
    else {
        panic!("{all:?}")
    };
    assert_eq!(*who, id);
    assert_eq!(*projectile, None);
    assert!(
        sim.world()
            .entity(*target)
            .is_some_and(|e| e.water().is_some())
    );
    assert!(
        (point[0] - 7.0).abs() < 0.01 && (point[1] - 1.0).abs() < 1e-9,
        "{point:?}"
    );
    assert!(*speed_mps > 7.0 && *speed_mps < 7.8, "{speed_mps}");

    // Stepping on the spot on dry land lands nothing and splashes nothing.
    let mut w = pond(1.0);
    let id = add_character(&mut w, [-5.0, 0.0, 0.0]);
    let mut sim = Sim::new(w).unwrap();
    sim.step(30);
    let _ = pos(&sim, id);
    assert!(sim.take_events().iter().all(|e| e.kind.name() != "splash"));
}

/// A box 2 x 1 x 2 m standing on the ground at (7, 0), with health: a target. Its top lies
/// 1 m up: 2 m under the surface of a pond 3 m deep.
fn add_target(w: &mut World) -> EntityId {
    w.add_entity(EntityDraft {
        name: "target".into(),
        position: [7.0, 0.5, 0.0],
        components: vec![
            Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [2.0, 1.0, 2.0],
                color: [0.5, 0.5, 0.5],
                solid: true,
                ..Shape::default()
            }),
            Component::Health(Health::default()),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The health of `target` now.
fn health(sim: &Sim, target: EntityId) -> Option<f64> {
    sim.world()
        .entity(target)
        .and_then(|e| e.health())
        .map(|h| h.current)
}

/// Where the event `value` happened.
fn point_of(value: &serde_json::Value) -> [f64; 3] {
    let point = value["point"].as_array().unwrap();
    [
        point[0].as_f64().unwrap(),
        point[1].as_f64().unwrap(),
        point[2].as_f64().unwrap(),
    ]
}

#[test]
fn a_round_fired_straight_down_is_spent_before_the_bottom_of_three_metres_of_water() {
    // 3 m of water over the pond. The gun 10 m up above the pond's centre, its muzzle at
    // 11.5: the round comes down at 922 m/s and meets the surface without an angle to skip.
    let mut w = pond(3.0);
    let gun = add_gun(&mut w, [7.0, 10.0, 0.0]);
    let (sim, events) = shoot(w, gun, 0.0, -90.0);
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["splash", "spent"], "{events:?}");
    let spent = named(&events, "spent").unwrap();
    let [x, y, z] = point_of(&spent);
    assert!((x - 7.0).abs() < 0.01 && z.abs() < 0.01, "{spent}");
    // About a metre under the surface (a rifle round is stopped within about a metre of
    // water), well above the bed: no hit, and nothing is left in flight.
    let depth = 3.0 - y;
    assert!(depth > 0.7 && depth < 1.4, "depth {depth}: {spent}");
    assert!(spent["speed_mps"].as_f64().unwrap() < 30.0, "{spent}");
    assert_eq!(spent["medium"], json!("water"));
    assert_eq!(spent["shooter"], json!(gun));
    assert!(sim.projectiles().is_empty());
}

#[test]
fn a_target_two_metres_under_the_surface_is_not_hit_and_on_dry_ground_it_is() {
    // The round is spent about a metre under the surface: the target's top, 2 m down, is
    // beyond its reach, and nothing is hit.
    let mut w = pond(3.0);
    let target = add_target(&mut w);
    let gun = add_gun(&mut w, [7.0, 10.0, 0.0]);
    let (sim, events) = shoot(w, gun, 0.0, -90.0);
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["splash", "spent"], "{events:?}");
    assert_eq!(health(&sim, target), Some(100.0));
    // The same target on dry ground, the same shot: a hit, and it hurts.
    let mut w = flat_world(0.0);
    let target = add_target(&mut w);
    let gun = add_gun(&mut w, [7.0, 10.0, 0.0]);
    let (sim, events) = shoot(w, gun, 0.0, -90.0);
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["hit"], "{events:?}");
    assert!(health(&sim, target).is_some_and(|h| h < 100.0 && h > 0.0));
}

#[test]
fn a_grazing_shot_skips_off_the_surface_and_a_steeper_one_goes_in() {
    // 1 m of water from x = 2. The gun at the origin, its muzzle 1.5 m up, five degrees down:
    // the round meets the surface 5.7 m along its way, under the critical angle of 7 degrees.
    let mut w = pond(1.0);
    let water = the_water(&w);
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(-90.0), Some(-5.0)).unwrap();
    sim.step(1);
    let events = sim.take_events();
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["splash", "ricochet"], "{events:?}");
    let ricochet = named(&events, "ricochet").unwrap();
    let [x, y, z] = point_of(&ricochet);
    assert!(
        (x - 5.7).abs() < 0.05 && (y - 1.0).abs() < 1e-6 && z.abs() < 1e-3,
        "{ricochet}"
    );
    assert_eq!(ricochet["target"], json!(water));
    assert_eq!(ricochet["shooter"], json!(gun));
    assert!(ricochet.get("material").is_none(), "water is no material");
    // It keeps nearly all of its speed and goes up: off at a steeper angle than it came.
    let direction: Vec<f64> = ricochet["direction"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_f64().unwrap())
        .collect();
    assert!(direction[1] > direction[0] * 0.12, "{ricochet}");
    let (out, in_) = (
        ricochet["speed_mps"].as_f64().unwrap(),
        ricochet["entry_speed_mps"].as_f64().unwrap(),
    );
    assert!(out > 0.97 * in_ && out <= in_, "{ricochet}");
    assert!(in_ > 900.0 && in_ < 922.0, "{ricochet}");
    // The surface turned it: the round lost its stability, as after any bounce, and flies on
    // over the water.
    let round = &sim.projectiles()[0];
    assert_eq!(round.turns, 1);
    assert!((round.ballistic_coefficient - 54.0).abs() < 1e-9);
    assert!(round.position[1] > 1.0, "{:?}", round.position);
    // Ten degrees is over the critical angle: the round goes in.
    let mut w = pond(1.0);
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let (_sim, events) = shoot(w, gun, -90.0, -10.0);
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["splash", "spent"], "{events:?}");
}

#[test]
fn a_round_fired_under_water_is_spent_within_its_distance() {
    // The gun 2 m under the surface of a pond 3 m deep (its muzzle at 2.5), firing level:
    // no surface is met, and the round is spent about a metre along its way. Nothing is hit.
    let mut w = pond(3.0);
    let water = the_water(&w);
    let gun = add_gun(&mut w, [7.0, 1.0, 0.0]);
    let (sim, events) = shoot(w, gun, -90.0, 0.0);
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["spent"], "{events:?}");
    let spent = named(&events, "spent").unwrap();
    let [x, y, z] = point_of(&spent);
    assert!(x > 7.5 && x < 8.5, "{spent}");
    assert!((y - 2.5).abs() < 0.01 && z.abs() < 0.01, "{spent}");
    assert_eq!(spent["target"], json!(water));
    assert!(sim.projectiles().is_empty());
}

#[test]
fn water_over_everything_never_panics_and_a_round_in_it_is_spent() {
    // The sea 1000 m up: the whole world is under water. A round fired there is spent at
    // once, at a finite place.
    let mut w = flat_world(0.0);
    w.add_entity(EntityDraft {
        name: "Sky".into(),
        position: [0.0, 1000.0, 0.0],
        components: vec![Component::Water(Water::default())],
        ..EntityDraft::default()
    })
    .unwrap();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let (sim, events) = shoot(w, gun, -90.0, 0.0);
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["spent"], "{events:?}");
    let [x, y, z] = point_of(&named(&events, "spent").unwrap());
    assert!(x.is_finite() && y.is_finite() && z.is_finite() && x > 0.0 && x < 3.0);
    assert!(sim.projectiles().is_empty());
}

#[test]
fn the_same_shot_into_water_twice_ends_on_the_same_hash() {
    fn run(ticks: u32) -> (u64, Vec<&'static str>) {
        let mut w = pond(3.0);
        let gun = add_gun(&mut w, [0.0, 10.0, 0.0]);
        let mut sim = Sim::new(w).unwrap();
        sim.fire(gun, Some(-90.0), Some(-70.0)).unwrap();
        let mut names = Vec::new();
        for _ in 0..ticks {
            sim.step(1);
            names.extend(sim.take_events().iter().map(|e| e.kind.name()));
        }
        (sim.state_hash(), names)
    }
    let (a, names) = run(30);
    let (b, again) = run(30);
    assert_eq!(names, ["splash", "spent"]);
    assert_eq!(names, again);
    assert_eq!(a, b);
}

#[test]
fn a_shot_that_meets_no_water_is_the_same_shot_to_the_bit() {
    // A shot north from the origin, level, in a dry world and in one with a pond east of
    // its way: every round in flight and every event are the same, tick by tick, to the bit
    // (the state hash is a world's own: it is not compared between two worlds).
    let mut dry = flat_world(0.0);
    let gun = add_gun(&mut dry, [0.0, 0.0, 0.0]);
    let mut wet = dry.clone();
    wet.add_entity(EntityDraft {
        name: "Pond".into(),
        position: [7.0, 1.0, 0.0],
        components: vec![Component::Water(Water::new(
            0.0,
            vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]],
        ))],
        ..EntityDraft::default()
    })
    .unwrap();
    let mut sims = [Sim::new(dry).unwrap(), Sim::new(wet).unwrap()];
    for sim in &mut sims {
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    }
    for _ in 0..40 {
        for sim in &mut sims {
            sim.step(1);
        }
        assert_eq!(sims[0].projectiles(), sims[1].projectiles());
        assert_eq!(sims[0].take_events(), sims[1].take_events());
    }
    assert!(sims[0].projectiles().is_empty());
}

/// What a listener heard of the kind `splash`, with its level, who caused it and the surface
/// it names; `who` is the listener (`None`: the host's ear).
fn splash_heard(
    events: &[Event],
    who: Option<EntityId>,
) -> Option<(f64, EntityId, Option<String>)> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::Heard {
            who: listener,
            kind: Some(kind),
            level_db: Some(level_db),
            target,
            surface,
            ..
        } if *listener == who && kind.name() == "splash" => {
            Some((*level_db, *target, surface.clone()))
        }
        _ => None,
    })
}

#[test]
fn a_splash_is_a_sound_by_what_went_in_and_how_fast() {
    use gamecraft_math::Portable;
    use gamecraft_sim::sound::level_db_at;

    // The defaults without the air's absorption, so the levels are exact.
    let settings = Sound {
        air_db_per_km: 0.0,
        ..Sound::default()
    };
    let ear = [2.84, 1.65, -25.0];
    // A round into the pond, an ear 25 m north of where it met the surface.
    let mut w = pond(1.0);
    w.sound = Some(settings.clone());
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let listener = add_character(&mut w, [2.84, 0.0, -25.0]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.take_events();
    sim.listen(Some(ear)).unwrap();
    sim.fire(gun, Some(-90.0), Some(-10.0)).unwrap();
    let mut events = Vec::new();
    for _ in 0..10 {
        sim.step(1);
        events.extend(sim.take_events());
    }
    let (speed, point) = events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Splash {
                speed_mps, point, ..
            } => Some((*speed_mps, *point)),
            _ => None,
        })
        .expect("the round splashes");
    assert!(speed > 900.0, "{speed}");
    // A round's splash: 75 dB at 1 m for one of 300 m/s, 20 dB more per tenfold speed.
    let round_db = 75.0 + 20.0 * (speed / 300.0).plog10();
    assert!(round_db > 84.0 && round_db < 85.0, "{round_db}");
    let (level, source, surface) = splash_heard(&events, Some(listener)).expect("heard");
    assert_eq!(source, gun, "the shooter caused it");
    assert!(surface.is_none(), "the pond names no material");
    let distance = (point[0] - ear[0])
        .phypot(point[1] - ear[1])
        .phypot(point[2] - ear[2]);
    assert!(
        (level - level_db_at(round_db, distance, 0, &settings)).abs() < 1e-9,
        "{level} against {}",
        level_db_at(round_db, distance, 0, &settings)
    );
    // The host's ear hears the same, and `sound.audible` lists it.
    let (level, ..) = splash_heard(&events, None).expect("the host's ear hears it");
    assert!((level - level_db_at(round_db, distance, 0, &settings)).abs() < 1e-9);
    let audible = sim.audible(ear, None);
    let listed = audible
        .iter()
        .find(|a| a.kind.name() == "splash")
        .expect("the splash is listed");
    assert_eq!(listed.source, gun);
    assert!(
        (listed.distance_m - distance).abs() < 0.01,
        "{}",
        listed.distance_m
    );
    // The gun is a post, not a character: nobody there hears it as its own.

    // A character dropped 3 m into the pond, the ear 25 m away again: the one who landed
    // hears its own splash, and it is louder than a round's: 95 dB at 1 m for a landing of
    // 5 m/s, 20 dB more per tenfold speed.
    let mut w = pond(1.0);
    w.sound = Some(settings.clone());
    let ear = [7.0, 1.65, -25.0];
    let diver = w
        .add_entity(EntityDraft {
            name: "diver".into(),
            position: [7.0, 3.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    sim.listen(Some(ear)).unwrap();
    let mut events = Vec::new();
    for _ in 0..60 {
        sim.step(1);
        events.extend(sim.take_events());
    }
    let (speed, point) = events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Splash {
                speed_mps, point, ..
            } => Some((*speed_mps, *point)),
            _ => None,
        })
        .expect("the landing splashes");
    let landing_db = 95.0 + 20.0 * (speed / 5.0).plog10();
    assert!(landing_db > round_db + 10.0, "{landing_db} over {round_db}");
    let (_, source, _) = splash_heard(&events, Some(diver)).expect("the diver hears its own");
    assert_eq!(source, diver, "the one who landed caused it");
    let distance = (point[0] - ear[0])
        .phypot(point[1] - ear[1])
        .phypot(point[2] - ear[2]);
    let at_ear = level_db_at(landing_db, distance, 0, &settings);
    let (level, ..) = splash_heard(&events, None).expect("the host's ear hears it");
    assert!((level - at_ear).abs() < 1e-9, "{level} against {at_ear}");
    let audible = sim.audible(ear, None);
    let listed = audible
        .iter()
        .find(|a| a.kind.name() == "splash")
        .expect("the splash is listed");
    assert_eq!(listed.source, diver);

    // The water area's material is the surface the splash names.
    let mut w = pond(1.0);
    w.sound = Some(settings.clone());
    w.materials.insert(
        "lake".into(),
        serde_json::from_str(
            "{\"resistance_mpa\": 1.0, \"hard\": false, \"ricochet_deg\": 0.0, \
             \"deflect_mrad_per_m\": 0.0}",
        )
        .unwrap(),
    );
    let water = w
        .entities()
        .find(|e| e.water().is_some())
        .map(|e| e.id)
        .unwrap();
    w.entity_mut(water)
        .unwrap()
        .set_component(Component::Material(MadeOf {
            material: "lake".into(),
        }));
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let listener = add_character(&mut w, [2.84, 0.0, -25.0]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.take_events();
    sim.fire(gun, Some(-90.0), Some(-10.0)).unwrap();
    let mut events = Vec::new();
    for _ in 0..10 {
        sim.step(1);
        events.extend(sim.take_events());
    }
    let (_, _, surface) = splash_heard(&events, Some(listener)).expect("heard");
    assert_eq!(surface.as_deref(), Some("lake"));

    // Without `sound` settings nothing of it sounds, as for an impact.
    let mut w = pond(1.0);
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let listener = add_character(&mut w, [2.84, 0.0, -25.0]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.take_events();
    sim.listen(Some([2.84, 1.65, -25.0])).unwrap();
    sim.fire(gun, Some(-90.0), Some(-10.0)).unwrap();
    let mut events = Vec::new();
    for _ in 0..10 {
        sim.step(1);
        events.extend(sim.take_events());
    }
    assert!(
        events.iter().any(|e| e.kind.name() == "splash"),
        "the splash is said"
    );
    assert!(splash_heard(&events, Some(listener)).is_none());
    assert!(splash_heard(&events, None).is_none());
}
