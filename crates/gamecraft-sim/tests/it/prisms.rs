//! Prisms: walls block where their outline is and let through where it is not, a roof is a
//! step or a floor, a courtyard holds a character and keeps one out, and the physics holds a
//! prism's surface as a fixed collider a body rests on.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_prism, flat_world, pos, prism_distance, walk, world_rings};
use gamecraft_sim::{Sim, physics::Kind};
use gamecraft_world::{Body, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, World};

const TOL: f64 = 1e-9;
/// A metre a second and a bit, ten seconds: how far a walk of 600 ticks goes.
const WALK_M: f64 = 16.0;

/// An L: 4 m along x from z = 0 to 2, 4 m along z from x = 0 to 2.
const ELL: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [4.0, 0.0],
    [4.0, 2.0],
    [2.0, 2.0],
    [2.0, 4.0],
    [0.0, 4.0],
];

fn radius() -> f64 {
    Character::default().radius_m
}

/// Walks a character along `yaw` from `start` for `ticks`, checking `check` after every tick.
fn walk_along(
    world: World,
    start: [f64; 3],
    yaw: f64,
    ticks: u32,
    mut check: impl FnMut(u32, [f64; 3], &Sim),
) -> [f64; 3] {
    let mut world = world;
    let id = add_character(&mut world, start);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(yaw)).unwrap();
    for tick in 0..ticks {
        sim.step(1);
        check(tick, pos(&sim, id), &sim);
    }
    pos(&sim, id)
}

/// The L of [`ELL`] `height_m` high, standing on `position`, turned by `rotation_y_deg`.
fn ell(world: &mut World, height_m: f64, position: [f64; 3], rotation_y_deg: f64) -> EntityId {
    add_prism(
        world,
        ELL.to_vec(),
        vec![],
        height_m,
        position,
        rotation_y_deg,
    )
}

#[test]
fn a_tall_prism_blocks_at_its_walls_and_not_beyond_them() {
    let mut world = flat_world(0.0);
    let prism = ell(&mut world, 3.0, [0.0; 3], 0.0);
    let rings = world_rings(world.entity(prism).unwrap());
    // North over the missing quadrant: the wall at z = 2 stops the walk.
    let start = world.clone();
    let end = walk_along(start, [3.0, 0.0, 5.0], 0.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d}");
    });
    assert!((end[2] - (2.0 + radius())).abs() < TOL, "{end:?}");
    assert!((end[0] - 3.0).abs() < TOL, "{end:?}");
    // North over the short arm: the wall at z = 4.
    let start = world.clone();
    let end = walk_along(start, [0.5, 0.0, 5.0], 0.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d}");
    });
    assert!((end[2] - (4.0 + radius())).abs() < TOL, "{end:?}");
    // East through the missing quadrant, inside the box around the prism: nothing stops it.
    let end = walk_along(world, [3.0, 0.0, 3.0], -90.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d}");
    });
    assert!((end[0] - (3.0 + WALK_M)).abs() < TOL, "{end:?}");
    assert_eq!(end[1], 0.0);
}

#[test]
fn a_prism_rounds_its_inner_corner() {
    let mut world = flat_world(0.0);
    let prism = ell(&mut world, 3.0, [0.0; 3], 0.0);
    let rings = world_rings(world.entity(prism).unwrap());
    // West along z = 2.1: off the wall at z = 2, then stopped by the wall at x = 2, a radius
    // from each.
    let end = walk_along(world, [3.5, 0.0, 2.1], 90.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d} at {p:?}");
    });
    assert!(
        (end[0] - (2.0 + radius())).abs() < TOL && (end[2] - (2.0 + radius())).abs() < TOL,
        "{end:?}"
    );
}

#[test]
fn a_low_prism_is_a_step_onto_its_roof() {
    let mut world = flat_world(0.0);
    ell(&mut world, 0.25, [0.0; 3], 0.0);
    let mut on_top = 0;
    let end = walk_along(world, [0.5, 0.0, 5.0], 0.0, 600, |tick, p, _| {
        if (0.5..=3.5).contains(&p[2]) {
            assert_eq!(p[1], 0.25, "tick {tick}: stands on the roof at z {}", p[2]);
            on_top += 1;
        }
        assert!(p[1] >= 0.0);
    });
    assert!(on_top > 0);
    // Stepped back down to the terrain on the far side.
    assert_eq!(end[1], 0.0);
    assert!((end[2] - (5.0 - WALK_M)).abs() < TOL, "{end:?}");
}

#[test]
fn a_prism_turned_by_yaw_blocks_where_its_walls_are() {
    let mut world = flat_world(0.0);
    // Turned a quarter (a local point (x, z) lands at (z, -x) from `at`): the long arm lies
    // along z from x = 10 to 12, z = -11 to -5; the wide end from x = 10 to 16, z = -7 to -5.
    let prism = ell(&mut world, 3.0, [10.0, 0.0, -5.0], 90.0);
    let rings = world_rings(world.entity(prism).unwrap());
    let start = world.clone();
    let end = walk_along(start, [13.0, 0.0, -2.0], 0.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d}");
    });
    assert!((end[2] - (-5.0 + radius())).abs() < TOL, "{end:?}");
    // And from the south onto the wide end's south wall at z = -7.
    let end = walk_along(world, [13.0, 0.0, -10.0], 180.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d}");
    });
    assert!((end[2] - (-7.0 - radius())).abs() < TOL, "{end:?}");
}

#[test]
fn a_courtyard_holds_a_character_and_keeps_one_out() {
    let mut world = flat_world(0.0);
    let square = vec![[0.0, 0.0], [6.0, 0.0], [6.0, 6.0], [0.0, 6.0]];
    let courtyard = vec![vec![[2.0, 2.0], [4.0, 2.0], [4.0, 4.0], [2.0, 4.0]]];
    let prism = add_prism(&mut world, square, courtyard, 3.0, [0.0; 3], 0.0);
    let rings = world_rings(world.entity(prism).unwrap());
    // From the north onto the outer wall at z = 6.
    let start = world.clone();
    let end = walk_along(start, [3.0, 0.0, 8.0], 0.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d}");
    });
    assert!((end[2] - (6.0 + radius())).abs() < TOL, "{end:?}");
    // From the courtyard north onto its own south wall at z = 2: the hole holds it.
    let end = walk_along(world.clone(), [3.0, 0.0, 3.0], 0.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d}");
    });
    assert!((end[2] - (2.0 + radius())).abs() < TOL, "{end:?}");
    // And south onto its north wall at z = 4.
    let end = walk_along(world, [3.0, 0.0, 3.0], 180.0, 600, |tick, p, _| {
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= radius() - TOL, "tick {tick}: distance {d}");
    });
    assert!((end[2] - (4.0 - radius())).abs() < TOL, "{end:?}");
}

#[test]
fn the_physics_holds_a_prism_as_a_fixed_surface_a_body_rests_on() {
    let mut world = flat_world(0.0);
    let prism = ell(&mut world, 3.0, [0.0; 3], 0.0);
    let on_roof = cube(&mut world, [1.0, 5.0, 1.0]);
    let beside = cube(&mut world, [3.5, 5.0, 3.5]);
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..600 {
        sim.step(1);
    }
    assert_eq!(sim.physics().kind(prism), Some(Kind::Fixed));
    assert_eq!(sim.physics().kind(on_roof), Some(Kind::Dynamic));
    // Rests on the roof of the long arm; falls to the terrain over the missing quadrant.
    let roof = pos(&sim, on_roof);
    assert!(
        (roof[1] - 3.0).abs() < 0.01 && (roof[2] - 1.0).abs() < 0.01,
        "{roof:?}"
    );
    let ground = pos(&sim, beside);
    assert!((ground[1] - 0.0).abs() < 0.01, "{ground:?}");
}

/// A cube of 1 m with a body of 1 kg, its base at `bottom`.
fn cube(world: &mut World, bottom: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "cube".to_string(),
            position: bottom,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}
