//! An item in a slot of a container has no place in the world: a ray, a line of sight, a walking
//! character and the spatial index all pass it by, though its `shape` still has a size and a
//! position. Taking it out of the slot puts it back where it was.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, flat_world, pos, walk};
use gamecraft_sim::{Sim, ray};
use gamecraft_world::{
    Component, Container, EntityDraft, EntityId, Item, Shape, ShapeKind, Slot, World,
};

/// A flat world with a wall (also an item) 3 m north of the origin and a crate, a container.
fn world_with_wall() -> (World, EntityId, EntityId) {
    let mut world = flat_world(0.0);
    let wall = world
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [0.0, 0.0, -3.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [4.0, 3.0, 1.0],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Item(Item::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let chest = world
        .add_entity(EntityDraft {
            name: "Chest".into(),
            position: [20.0, 0.0, 20.0],
            components: vec![Component::Container(Container {
                slots: vec![Slot::named("in")],
                ..Container::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, wall, chest)
}

fn shoot(sim: &Sim) -> Option<EntityId> {
    ray::cast_in(
        sim.world(),
        sim.heights(),
        Some(sim.index()),
        [0.0, 1.0, 0.0],
        [0.0, 0.0, -1.0],
        20.0,
        |_| false,
    )
    .and_then(|f| f.entity)
}

#[test]
fn a_stowed_item_is_met_by_no_ray_sight_or_walker() {
    let (mut world, wall, chest) = world_with_wall();
    // On the ground it blocks the ray, the line of sight and the walker.
    let sim = Sim::new(world.clone()).unwrap();
    assert_eq!(shoot(&sim), Some(wall));
    let sight = ray::line_of_sight_in(
        sim.world(),
        sim.heights(),
        Some(sim.index()),
        [0.0, 1.0, 0.0],
        [0.0, 1.0, -8.0],
        |_| false,
    )
    .unwrap();
    assert!(sight.blocked_by.is_some());
    // In the chest it does none of that.
    world.stow(wall, chest, "in").unwrap();
    let who = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(shoot(&sim), None);
    let sight = ray::line_of_sight_in(
        sim.world(),
        sim.heights(),
        Some(sim.index()),
        [0.0, 1.0, 0.0],
        [0.0, 1.0, -8.0],
        |_| false,
    )
    .unwrap();
    assert!(sight.blocked_by.is_none());
    assert!(
        sim.index()
            .near([0.0, -3.0], 1.0)
            .iter()
            .all(|id| *id != wall)
    );
    sim.set_input(who, walk(0.0)).unwrap();
    sim.step(600);
    assert!(pos(&sim, who)[2] < -3.5, "{:?}", pos(&sim, who));
}

#[test]
fn an_item_taken_out_of_its_slot_blocks_again() {
    let (mut world, wall, chest) = world_with_wall();
    world.stow(wall, chest, "in").unwrap();
    assert!(world.unstow(wall));
    let sim = Sim::new(world).unwrap();
    assert_eq!(shoot(&sim), Some(wall));
}
