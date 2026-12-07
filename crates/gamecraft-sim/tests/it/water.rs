//! Water in the simulation: a character wades, slower by the depth, at the documented numbers;
//! deep water is refused; a character in deep water gets out; a world without water is
//! unchanged; hostile outlines never panic; what meets the surface going down, a round or a
//! landing, is said once as a `splash` event, where it met it.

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
    Character, Component, EntityDraft, EntityId, Health, Launcher, Water, World,
};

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

#[test]
fn a_round_that_meets_the_surface_of_a_pond_is_said_to_splash_there_and_flies_on() {
    // The pond is 1 m deep from x = 2 to 12. A round from the origin, east and 10 degrees
    // down, leaves the muzzle 1.5 m up and crosses the level 2.84 m along its way.
    let mut w = pond(1.0);
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let (sim, events) = shoot(w, gun, -90.0, -10.0);
    let names: Vec<&str> = events.iter().map(|e| e.kind.name()).collect();
    assert_eq!(names, ["splash", "hit"], "{events:?}");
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
    // It flew on through the water and stopped in the bed under the pond.
    let EventKind::Hit { point: bed, .. } = &events[1].kind else {
        panic!("{events:?}")
    };
    assert!((bed[0] - 8.5).abs() < 0.1 && bed[1] < 0.01, "{bed:?}");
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
