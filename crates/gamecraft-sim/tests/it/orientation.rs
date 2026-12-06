//! Tilted shapes and models: a ray meets a pitched box where it is drawn, a character is
//! stopped by a rolled wall where it stands, a walker steps onto a low box and is blocked by
//! the same box on its edge, and the spatial index finds a tilted shape where it is.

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
use gamecraft_sim::{Sim, ray};
use gamecraft_world::{Component, EntityDraft, EntityId, Shape, ShapeKind, World};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn close3(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| close(*x, y))
}

/// A solid box of `size` standing on `position`, turned by `yaw`, `pitch` and `roll`.
fn box_entity(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    position: [f64; 3],
    yaw: f64,
    pitch: f64,
    roll: f64,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            rotation_y_deg: yaw,
            pitch_deg: pitch,
            roll_deg: roll,
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size,
                color: [0.5; 3],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn cast(sim: &Sim, origin: [f64; 3], direction: [f64; 3]) -> Option<ray::Found> {
    ray::cast_in(
        sim.world(),
        sim.heights(),
        Some(sim.index()),
        origin,
        direction,
        40.0,
        |_| false,
    )
}

/// `world` with the character at `at` walking along `yaw_deg` for `ticks`.
fn walked(world: World, at: [f64; 3], yaw_deg: f64, ticks: u32) -> (Sim, EntityId) {
    let mut world = world;
    let id = add_character(&mut world, at);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(id, walk(yaw_deg)).unwrap();
    sim.step(ticks);
    (sim, id)
}

#[test]
fn a_ray_meets_a_pitched_box_on_its_turned_faces_and_misses_where_the_upright_one_was() {
    // A slab 2 wide, 4 high and 1 deep on (0, 2, 0).
    let upright = {
        let mut world = flat_world(0.0);
        box_entity(
            &mut world,
            "Slab",
            [2.0, 4.0, 1.0],
            [0.0, 2.0, 0.0],
            0.0,
            0.0,
            0.0,
        );
        Sim::new(world).unwrap()
    };
    // Pitched 90 degrees about its base: it lies along +Z, 4 m long, 1 m thick.
    let mut world = flat_world(0.0);
    box_entity(
        &mut world,
        "Slab",
        [2.0, 4.0, 1.0],
        [0.0, 2.0, 0.0],
        0.0,
        90.0,
        0.0,
    );
    let pitched = Sim::new(world).unwrap();

    // Level with its middle, from the south: the upright slab's face is at z = 0.5.
    let level = [0.0, 2.0, 8.0];
    let h = cast(&upright, level, [0.0, 0.0, -1.0]).unwrap();
    assert!(
        close(h.hit.distance_m, 7.5) && close3(h.hit.normal, [0.0, 0.0, 1.0]),
        "{h:?}"
    );
    // The pitched one reaches out to z = 4 with its end face.
    let h = cast(&pitched, level, [0.0, 0.0, -1.0]).unwrap();
    assert!(close(h.hit.distance_m, 4.0), "{h:?}");
    assert!(close3(h.hit.normal, [0.0, 0.0, 1.0]), "{h:?}");
    assert_eq!(h.entity, Some(EntityId(1)));

    // Above the pitched slab (3.5 m) the upright one is still hit, the pitched one not.
    let high = [0.0, 3.5, 8.0];
    let h = cast(&upright, high, [0.0, 0.0, -1.0]).unwrap();
    assert!(close(h.hit.distance_m, 7.5), "{h:?}");
    assert!(cast(&pitched, high, [0.0, 0.0, -1.0]).is_none());
    // ... and from the north too, where the upright one stood: nothing there any more.
    let h = cast(&upright, [0.0, 3.5, -8.0], [0.0, 0.0, 1.0]).unwrap();
    assert!(
        close(h.hit.distance_m, 7.5) && close3(h.hit.normal, [0.0, 0.0, -1.0]),
        "{h:?}"
    );
    assert!(cast(&pitched, [0.0, 3.5, -8.0], [0.0, 0.0, 1.0]).is_none());

    // The turned top face: straight down onto the slab where it lies now, its old front.
    let h = cast(&pitched, [0.3, 12.0, 2.0], [0.0, -1.0, 0.0]).unwrap();
    assert!(close(h.hit.distance_m, 9.5), "{h:?}");
    assert!(close3(h.hit.normal, [0.0, 1.0, 0.0]), "{h:?}");
    // Its side, from the west: 2 m wide as it always was.
    let h = cast(&pitched, [-8.0, 2.0, 2.0], [1.0, 0.0, 0.0]).unwrap();
    assert!(
        close(h.hit.distance_m, 7.0) && close3(h.hit.normal, [-1.0, 0.0, 0.0]),
        "{h:?}"
    );
    // Its back face (the base it stood on), from the north; and past its end, a miss.
    let h = cast(&pitched, [0.0, 2.0, 8.0], [0.0, 0.0, -1.0]).unwrap();
    assert_eq!(h.hit.distance_m, 4.0);
    assert!(cast(&pitched, [0.0, 2.0, 6.0], [0.0, 0.0, 1.0]).is_none());

    // A pitch of 45 degrees: the slab leans back; its top edge is at
    // (0, 0.5 + 4 cos 45, 4 sin 45), and the ray from the south meets it before that.
    let mut world = flat_world(0.0);
    box_entity(
        &mut world,
        "Slab",
        [2.0, 4.0, 1.0],
        [0.0, 0.5, 0.0],
        0.0,
        45.0,
        0.0,
    );
    let leaning = Sim::new(world).unwrap();
    let h = cast(
        &leaning,
        [0.0, 0.5 + 4.0 * 0.5f64.sqrt(), 8.0],
        [0.0, 0.0, -1.0],
    )
    .unwrap();
    assert!(h.hit.distance_m < 8.0 && h.hit.distance_m > 4.0, "{h:?}");
    // Where the upright slab's top half was, the leaning one is not.
    assert!(cast(&leaning, [0.0, 3.5, 0.0], [0.0, 0.0, -1.0]).is_none());
}

#[test]
fn a_character_is_stopped_by_a_rolled_wall_where_it_stands() {
    // A slab 8 wide, 8 high and 0.4 deep on the origin, across the way north.
    let slab = [8.0, 8.0, 0.4];
    let upright = {
        let mut world = flat_world(0.0);
        box_entity(&mut world, "Slab", slab, [0.0, 0.0, 0.0], 0.0, 0.0, 0.0);
        world
    };
    // West of its middle and east of it, the walker is stopped at its south face.
    for x in [-3.0, 3.0] {
        let (sim, id) = walked(upright.clone(), [x, 0.0, 6.0], 0.0, 600);
        assert!(close(pos(&sim, id)[2], 0.5), "{x}: {:?}", pos(&sim, id));
    }
    // Rolled 90 degrees: the slab now stands from x = -8 to x = 0.
    let mut world = flat_world(0.0);
    box_entity(&mut world, "Slab", slab, [0.0, 0.0, 0.0], 0.0, 0.0, 90.0);
    let (sim, id) = walked(world.clone(), [-3.0, 0.0, 6.0], 0.0, 600);
    assert!(close(pos(&sim, id)[2], 0.5), "{:?}", pos(&sim, id));
    // East of it the way is free: where the unturned slab would have stopped the walker.
    let (sim, id) = walked(world, [3.0, 0.0, 6.0], 0.0, 600);
    assert!(close(pos(&sim, id)[2], -10.0), "{:?}", pos(&sim, id));
}

#[test]
fn a_walker_steps_onto_a_low_box_and_the_same_box_on_edge_stops_it() {
    // A crate 2 wide, 0.3 high and 4 deep: flat, it is a step (at most STEP_HEIGHT_M).
    let crate_ = [2.0, 0.3, 4.0];
    let mut world = flat_world(0.0);
    box_entity(&mut world, "Crate", crate_, [0.0, 0.0, 0.0], 0.0, 0.0, 0.0);
    let id = add_character(&mut world, [0.0, 0.0, 3.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(id, walk(0.0)).unwrap();
    sim.step(60);
    // One second: 1.6 m on, standing on it.
    let p = pos(&sim, id);
    assert!(close(p[1], 0.3) && (p[2] - 1.4).abs() < 0.05, "{p:?}");
    sim.step(900);
    let p = pos(&sim, id);
    assert!(close(p[1], 0.0) && p[2] < -12.0, "over it and off: {p:?}");

    // Pitched 90 degrees it stands on its edge: 2 m high, 0.3 deep along z, a wall.
    let mut world = flat_world(0.0);
    box_entity(&mut world, "Crate", crate_, [0.0, 0.0, 0.0], 0.0, 90.0, 0.0);
    let (sim, id) = walked(world, [6.0, 0.0, 0.15], 90.0, 600);
    assert!(close(pos(&sim, id)[0], 1.3), "{:?}", pos(&sim, id));
    // Rolled 90 degrees it stands on its end: 1 m high, 0.3 wide along x, a wall too.
    let mut world = flat_world(0.0);
    box_entity(&mut world, "Crate", crate_, [0.0, 0.0, 0.0], 0.0, 0.0, 90.0);
    let (sim, id) = walked(world, [6.0, 0.0, 0.0], 90.0, 600);
    assert!(close(pos(&sim, id)[0], 0.3), "{:?}", pos(&sim, id));
}

#[test]
fn the_index_finds_a_tilted_shape_where_it_is() {
    // A pole 0.4 wide and 8 high, rolled over to the west: it lies from x = -8 to 0.
    let mut world = flat_world(0.0);
    box_entity(
        &mut world,
        "Pole",
        [0.4, 8.0, 0.4],
        [0.0, 0.2, 0.0],
        0.0,
        0.0,
        90.0,
    );
    let sim = Sim::new(world).unwrap();
    // A ray through where it lies is found through the index, as without it.
    let from = [-12.0, 0.2, 0.0];
    let h = cast(&sim, from, [1.0, 0.0, 0.0]).unwrap();
    assert!(
        close(h.hit.distance_m, 4.0) && close3(h.hit.normal, [-1.0, 0.0, 0.0]),
        "{h:?}"
    );
    let all = ray::cast(
        sim.world(),
        sim.heights(),
        from,
        [1.0, 0.0, 0.0],
        40.0,
        |_| false,
    )
    .unwrap();
    assert_eq!(all.entity, h.entity);
    assert!(close(all.hit.distance_m, h.hit.distance_m));
    // Near where it lies the index lists it, and where it stood upright nothing is left.
    let near = sim.index().near([-4.0, 0.0], 2.0);
    assert!(near.contains(&EntityId(1)), "{near:?}");
    assert!(cast(&sim, [4.0, 5.0, 0.0], [-1.0, 0.0, 0.0]).is_none());
    assert!(!sim.index().near([0.0, 0.0], 2.0).is_empty());
}
