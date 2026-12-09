//! A river along a line (`docs/design/water.md`, *Rivers*): the surface falls along the course
//! and the water runs along it, fastest in mid-stream and a quarter of it at the banks; a
//! swimmer dropped in is carried along the bend and stays in the water; a wader is pushed
//! along the course by a share of the current; a round meets the sloped surface where the
//! river's level is at that point; hostile courses never panic. The geometry itself is
//! `gamecraft-world`'s (`river.rs`); here the simulation reads it as it reads an area.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_character_with, flat_world, pos};
use gamecraft_sim::{Event, EventKind, Sim, WADE_FLOW_SHARE, WADE_MAX_DEPTH_M};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, River, Swim, Water, World, flow_profile,
    water_areas,
};

/// A flat world with a brook along `points` of its course (world `[x, z]`), the surface at the
/// world height `levels[i]` at point `i`, `width` metres wide, running at `speed` m/s in
/// mid-stream: as `water.add` makes it, its entity at the source.
fn brook(points: [[f64; 2]; 3], levels: [f64; 3], width: f64, speed: f64) -> World {
    let mut world = flat_world(0.0);
    let (source, level) = (points[0], levels[0]);
    let course: Vec<[f64; 2]> = points
        .iter()
        .map(|p| [p[0] - source[0], p[1] - source[1]])
        .collect();
    let heights: Vec<f64> = levels.iter().map(|l| l - level).collect();
    world
        .add_entity(EntityDraft {
            name: "Brook".into(),
            position: [source[0], level, source[1]],
            components: vec![Component::Water(Water::with_river(
                River::new(course, heights)
                    .with_width(width)
                    .with_speed(speed),
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// A brook 8 m wide that turns a right angle at the origin: east from (-30, 0) to (0, 0),
/// then south to (0, 30), `levels` high at the three points, running at `speed`.
fn elbow(levels: [f64; 3], speed: f64) -> World {
    brook([[-30.0, 0.0], [0.0, 0.0], [0.0, 30.0]], levels, 8.0, speed)
}

/// A swimmer with the block on (its defaults: 1 m/s, hanging 1.5 m under the surface) at
/// `position`.
fn swimmer(world: &mut World, position: [f64; 3]) -> EntityId {
    add_character_with(
        world,
        position,
        Character {
            swim: Some(Swim::on()),
            ..Character::default()
        },
    )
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

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9
}

#[test]
fn the_level_falls_along_the_course_and_the_water_runs_along_it_fastest_mid_stream() {
    // 2 m deep at the source, 1.9 m at the bend, 1.8 m at the mouth; 1 m/s in mid-stream.
    let mut world = elbow([2.0, 1.9, 1.8], 1.0);
    let mid = add_character(&mut world, [-15.0, 0.0, 0.0]);
    let bank = add_character(&mut world, [-15.0, 0.0, 3.9]);
    let shore = add_character(&mut world, [-15.0, 0.0, 4.1]);
    let after = add_character(&mut world, [0.0, 0.0, 15.0]);
    let corner = add_character(&mut world, [0.0, 0.0, 0.0]);
    let beyond = add_character(&mut world, [0.0, 0.0, -4.1]);
    let sim = Sim::new(world).unwrap();
    // Halfway along the first piece the surface is halfway down: 1.95 m over the bed, and the
    // water runs east at the whole of its speed.
    assert_eq!(sim.water_depth(mid), Some(1.95));
    assert_eq!(sim.water_flow(mid), Some([1.0, 0.0]));
    // Near the bank: the same level, a share of the speed that falls to a quarter at the bank.
    assert_eq!(sim.water_depth(bank), Some(1.95));
    let share = flow_profile(3.9, 4.0);
    assert!(close(share, 0.28703125), "{share}");
    let [fx, fz] = sim.water_flow(bank).unwrap();
    assert!(close(fx, share) && fz == 0.0, "{fx} {fz}");
    // On the shore: nothing.
    assert_eq!(
        (sim.water_depth(shore), sim.water_flow(shore)),
        (None, None)
    );
    assert_eq!(
        (sim.water_depth(beyond), sim.water_flow(beyond)),
        (None, None)
    );
    // Past the bend the course runs south, and has fallen: 1.85 m, running south.
    assert_eq!(sim.water_depth(after), Some(1.85));
    assert_eq!(sim.water_flow(after), Some([0.0, 1.0]));
    // On the corner itself the water downstream counts.
    assert_eq!(sim.water_depth(corner), Some(1.9));
    assert_eq!(sim.water_flow(corner), Some([0.0, 1.0]));
}

#[test]
fn a_swimmer_dropped_in_a_river_is_carried_along_the_bend_and_stays_in_the_water() {
    // A swimmer in mid-stream 12 m before the bend: the current takes it east, round the
    // corner and south, and it floats the while.
    let mut world = elbow([2.0, 1.9, 1.8], 1.0);
    let id = swimmer(&mut world, [-12.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    for second in 1..=30 {
        sim.step(60);
        let [x, y, z] = pos(&sim, id);
        assert!(
            x.is_finite() && y.is_finite() && z.is_finite(),
            "{second} s: {x} {y} {z}"
        );
        assert_eq!(
            sim.swimming(id),
            Some(true),
            "{second} s: it left the water"
        );
        assert!(
            sim.water_depth(id)
                .is_some_and(|d| d >= WADE_MAX_DEPTH_M - 1e-9),
            "{second} s: {} deep",
            sim.water_depth(id).unwrap_or(0.0)
        );
        // Its feet hang 1.5 m under a surface that falls along the course (within a tick's
        // travel down it: the surface is read where a tick starts).
        let areas = water_areas(sim.world());
        let level = areas[0].level_near(x, z);
        assert!(
            (y + 1.5 - level).abs() < 1e-3,
            "{second} s: feet at {y}, surface {level}"
        );
    }
    // 12 s to the corner, then 18 s south: 18 m past the bend, within one tick's travel of
    // mid-stream.
    let [x, y, z] = pos(&sim, id);
    assert!(x.abs() < 0.05, "x {x}");
    assert!((z - 18.0).abs() < 0.01, "z {z}");
    assert!(
        (y - 0.34).abs() < 1e-3,
        "y {y}: 1.84 m of water over its feet"
    );
    // The same brook, still: the swimmer stays where it was dropped, to the bit.
    let mut world = elbow([2.0, 1.9, 1.8], 0.0);
    let still = swimmer(&mut world, [-12.0, 0.0, 0.0]);
    let mut calm = Sim::new(world).unwrap();
    calm.step(1800);
    let [x, _, z] = pos(&calm, still);
    assert!(close(x, -12.0) && close(z, 0.0), "{x} {z}");
}

#[test]
fn a_wader_is_pushed_along_the_course_by_a_share_of_the_current() {
    // 1 m deep and 1.5 m/s: a character that holds still is pushed at the flow times the
    // share of its depth (a third: `WADE_FLOW_SHARE` in 1.5 m, in proportion): 0.5 m/s. In
    // 10 s, 5 m along the course: east before the bend, south after it.
    let mut world = elbow([1.0, 1.0, 1.0], 1.5);
    let before = add_character(&mut world, [-10.0, 0.0, 0.0]);
    let after = add_character(&mut world, [0.0, 0.0, 10.0]);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(
        sim.water_flow(before),
        Some([1.5, 0.0]),
        "the whole current is what the water does"
    );
    sim.step(600);
    let push = 1.5 * WADE_FLOW_SHARE * (1.0 / WADE_MAX_DEPTH_M) * 10.0;
    assert!(close(push, 5.0), "{push}");
    let [x, y, z] = pos(&sim, before);
    assert!(
        close(x, -5.0) && close(y, 0.0) && close(z, 0.0),
        "{x} {y} {z}"
    );
    let [x, y, z] = pos(&sim, after);
    assert!(
        close(x, 0.0) && close(y, 0.0) && close(z, 15.0),
        "{x} {y} {z}"
    );
    assert_eq!(sim.water_depth(before), Some(1.0));
}

#[test]
fn a_round_coming_down_meets_the_river_where_its_level_is_there() {
    // A river 40 m wide from x = 10 to x = 50 along the ground plane's x axis, its surface
    // falling 0.03 m a metre from 0.9 m: level 0.9 - 0.03 (x - 10). A round from the origin,
    // east and 3 degrees down, leaves the muzzle 1.5 m up and comes down through the sloped
    // surface some metres into the river: where it meets it, the splash lies on the surface.
    let mut w = brook(
        [[10.0, 0.0], [50.0, 0.0], [50.0, 20.0]],
        [0.9, -0.3, -0.3],
        40.0,
        1.0,
    );
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(-90.0), Some(-3.0)).unwrap();
    let mut splash: Option<Event> = None;
    for _ in 0..120 {
        sim.step(1);
        if let Some(e) = sim
            .take_events()
            .into_iter()
            .find(|e| e.kind.name() == "splash")
        {
            splash = Some(e);
            break;
        }
    }
    let Some(splash) = splash else {
        panic!("no splash: the round did not meet the river");
    };
    let EventKind::Splash { target, point, .. } = &splash.kind else {
        panic!("{splash:?}");
    };
    assert!(
        sim.world()
            .entity(*target)
            .is_some_and(|e| e.water().is_some_and(|w| w.river.is_some())),
        "the splash names the river"
    );
    assert!((point[2]).abs() < 1e-3, "{point:?}");
    assert!(point[0] > 10.5 && point[0] < 17.0, "{point:?}");
    // On the surface: the river's level at that point of its course, not the level anywhere
    // else.
    let areas = water_areas(sim.world());
    let course = areas[0].river.as_ref().unwrap();
    let level = course.place(point[0], point[2]).unwrap().level;
    assert!((point[1] - level).abs() < 1e-9, "{} vs {level}", point[1]);
    assert!(
        (point[1] - 0.9).abs() > 0.05,
        "not the level at the bank: {point:?}"
    );
}

#[test]
fn hostile_courses_never_panic_and_leave_a_world_that_steps() {
    // A hairpin, a course that crosses itself, one a hair wide, one that turns a right angle:
    // a character in each of them, and the simulation steps, twice alike.
    let cases: Vec<(Vec<[f64; 2]>, Vec<f64>, f64)> = vec![
        (
            vec![[0.0, 0.0], [10.0, 0.0], [0.0, 0.0]],
            vec![2.0, 1.0, 0.5],
            4.0,
        ),
        (
            vec![[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, -20.0]],
            vec![2.0, 1.5, 1.0, 0.5],
            6.0,
        ),
        (
            vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
            vec![1.0, 1.0, 1.0],
            0.1,
        ),
        (
            vec![[-40.0, 0.0], [0.0, 0.0], [0.0, 30.0]],
            vec![2.0, 1.9, 1.8],
            8.0,
        ),
    ];
    for (points, levels, width) in cases {
        let mut world = flat_world(0.0);
        let (source, level) = (points[0], levels[0]);
        let course: Vec<[f64; 2]> = points
            .iter()
            .map(|p| [p[0] - source[0], p[1] - source[1]])
            .collect();
        let heights: Vec<f64> = levels.iter().map(|l| l - level).collect();
        world
            .add_entity(EntityDraft {
                name: "Brook".into(),
                position: [source[0], level, source[1]],
                components: vec![Component::Water(Water::with_river(
                    River::new(course, heights).with_width(width),
                ))],
                ..EntityDraft::default()
            })
            .unwrap();
        // One at the source and one off to the side: both step, and nothing of the water is
        // not a number.
        for at in [
            [source[0], 0.0, source[1]],
            [source[0], 0.0, source[1] + width],
        ] {
            let mut w = world.clone();
            let hero = add_character(&mut w, at);
            let mut again = Sim::new(w.clone()).unwrap();
            let mut sim = Sim::new(w).unwrap();
            for _ in 0..120 {
                sim.step(1);
                again.step(1);
            }
            let [x, y, z] = pos(&sim, hero);
            assert!(
                x.is_finite() && y.is_finite() && z.is_finite(),
                "{x} {y} {z}"
            );
            assert!(sim.water_depth(hero).is_none_or(|d| d.is_finite()));
            assert!(
                sim.water_flow(hero)
                    .is_none_or(|f| f.iter().all(|v| v.is_finite()))
            );
            assert_eq!(sim.state_hash(), again.state_hash());
        }
    }
    // A river whose course lies beyond the coordinate limit is no water.
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "Nowhere".into(),
            position: [0.0, -1e6, 0.0],
            components: vec![Component::Water(Water::with_river(River::new(
                vec![[0.0, 0.0], [10.0, 0.0]],
                vec![-1.0, -1.0],
            )))],
            ..EntityDraft::default()
        })
        .unwrap();
    let sim = Sim::new(world).unwrap();
    assert!(!sim.has_water(), "a course beyond the limit is no water");
    assert_eq!(sim.water_depth(EntityId(1)), None);
}

/// A flat world with a river along the x axis that narrows: 8 m wide from x = -60 to x = -20,
/// narrowing in a straight line to 4 m at x = 20 and 4 m wide on to x = 60; its surface 2 m
/// over the ground all along, running at `speed` m/s in mid-stream where it is 8 m wide.
/// Without `narrows` the same river 8 m wide all along.
fn funnel(speed: f64, narrows: bool) -> World {
    let widths = if narrows {
        vec![None, None, Some(4.0), Some(4.0)]
    } else {
        Vec::new()
    };
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "Funnel".into(),
            position: [-60.0, 2.0, 0.0],
            components: vec![Component::Water(Water::with_river(
                River::new(
                    vec![[0.0, 0.0], [40.0, 0.0], [80.0, 0.0], [120.0, 0.0]],
                    vec![0.0; 4],
                )
                .with_width(8.0)
                .with_speed(speed)
                .with_widths(widths),
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

#[test]
fn where_a_river_is_half_as_wide_its_bank_is_nearer_and_its_water_twice_as_fast() {
    let mut world = funnel(1.0, true);
    // In the wide reach the bank is 4 m from the centre line, in the narrow one 2 m.
    let wide_wet = add_character(&mut world, [-40.0, 0.0, 3.9]);
    let wide_dry = add_character(&mut world, [-40.0, 0.0, 4.1]);
    let narrow_wet = add_character(&mut world, [40.0, 0.0, 1.9]);
    let narrow_dry = add_character(&mut world, [40.0, 0.0, 2.1]);
    // Halfway down the narrowing the river is 6 m wide.
    let between_wet = add_character(&mut world, [0.0, 0.0, -2.9]);
    let between_dry = add_character(&mut world, [0.0, 0.0, -3.1]);
    let wide_mid = add_character(&mut world, [-40.0, 0.0, 0.0]);
    let narrow_mid = add_character(&mut world, [40.0, 0.0, 0.0]);
    let between_mid = add_character(&mut world, [0.0, 0.0, 0.0]);
    let sim = Sim::new(world).unwrap();
    for wet in [wide_wet, narrow_wet, between_wet] {
        assert_eq!(sim.water_depth(wet), Some(2.0));
    }
    for dry in [wide_dry, narrow_dry, between_dry] {
        assert_eq!((sim.water_depth(dry), sim.water_flow(dry)), (None, None));
    }
    // The discharge is kept: 1 m/s where it is 8 m wide, 2 m/s where it is 4 m wide, and
    // 8 / 6 of a metre per second where it is 6 m wide.
    assert_eq!(sim.water_flow(wide_mid), Some([1.0, 0.0]));
    assert_eq!(sim.water_flow(narrow_mid), Some([2.0, 0.0]));
    let [fx, fz] = sim.water_flow(between_mid).unwrap();
    assert!(close(fx, 8.0 / 6.0) && fz == 0.0, "{fx} {fz}");
    // Near the narrow bank: the profile of the width there, of the speed there.
    let [fx, _] = sim.water_flow(narrow_wet).unwrap();
    assert!(close(fx, 2.0 * flow_profile(1.9, 2.0)), "{fx}");
}

#[test]
fn a_swimmer_is_carried_twice_as_fast_where_the_river_is_half_as_wide() {
    // Two swimmers in mid-stream, nobody swimming a stroke: one in the reach that is 8 m wide
    // and one in the reach that is 4 m wide. Once they float (2 s), 10 s of the current takes
    // the one 10 m and the other 20 m.
    let mut world = funnel(1.0, true);
    let wide = swimmer(&mut world, [-58.0, 0.0, 0.0]);
    let narrow = swimmer(&mut world, [22.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(120);
    let (wide_from, narrow_from) = (pos(&sim, wide)[0], pos(&sim, narrow)[0]);
    sim.step(600);
    assert_eq!(sim.swimming(wide), Some(true));
    assert_eq!(sim.swimming(narrow), Some(true));
    let wide_went = pos(&sim, wide)[0] - wide_from;
    let narrow_went = pos(&sim, narrow)[0] - narrow_from;
    assert!((wide_went - 10.0).abs() < 0.02, "{wide_went}");
    assert!((narrow_went - 20.0).abs() < 0.04, "{narrow_went}");
    assert!(
        (narrow_went / wide_went - 2.0).abs() < 0.01,
        "{narrow_went} {wide_went}"
    );
    // Neither left mid-stream, and both are in the river still.
    for id in [wide, narrow] {
        let [_, _, z] = pos(&sim, id);
        assert!(z.abs() < 1e-9, "{z}");
        assert!(sim.water_depth(id).is_some());
    }
    // A river of one width, as it was: the same two are carried alike, at its one speed.
    let mut world = funnel(1.0, false);
    let wide = swimmer(&mut world, [-58.0, 0.0, 0.0]);
    let narrow = swimmer(&mut world, [22.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(120);
    let (wide_from, narrow_from) = (pos(&sim, wide)[0], pos(&sim, narrow)[0]);
    sim.step(600);
    let wide_went = pos(&sim, wide)[0] - wide_from;
    let narrow_went = pos(&sim, narrow)[0] - narrow_from;
    assert!((wide_went - 10.0).abs() < 0.02, "{wide_went}");
    assert!((narrow_went - 10.0).abs() < 0.02, "{narrow_went}");
}
