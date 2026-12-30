//! The dumper of the Spoilbank example (`examples/spoilbank/world.gamecraft`): its driver's
//! seat stands on the chassis's top, in the cab, so a driver sits with its feet on it
//! (`docs/design/seats.md`; 2026-12-29). Before, the seat's base was `chassis[1] / 2` over the
//! top (0.8 m on `Dumper HD`, 0.65 m on the dumper): the feet hung in the air. The world is
//! made by `examples/spoilbank/tools/generate.py`; the test compares the file with it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::Sim;
use gamecraft_world::{Component, EntityId, ShapeKind, World};

/// The Spoilbank example, as committed.
const WORLD: &str = include_str!("../../../../examples/spoilbank/world.gamecraft");

/// The chassis box of a machine: the solid box of its own components.
fn chassis(entity: &gamecraft_world::Entity) -> gamecraft_world::Shape {
    entity
        .components
        .iter()
        .find_map(|c| match c {
            Component::Shape(s) if s.kind == ShapeKind::Box && s.solid => Some(s.clone()),
            _ => None,
        })
        .expect("the chassis box")
}

fn named(world: &World, name: &str) -> EntityId {
    world
        .entities()
        .find(|e| e.name == name)
        .map(|e| e.id)
        .unwrap_or_else(|| panic!("no {name}"))
}

#[test]
fn the_drivers_of_both_dumpers_sit_on_their_chassis() {
    let world = World::from_json(WORLD).expect("the example loads");
    let player = named(&world, "Player");
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    for name in ["Dumper", "Dumper HD"] {
        let world = sim.world().clone();
        let dumper = named(&world, name);
        let chassis = chassis(world.entity(dumper).unwrap());
        let seat = world
            .entity(dumper)
            .unwrap()
            .vehicle()
            .unwrap()
            .seats
            .first()
            .cloned()
            .expect("a driver's seat");
        // The seat's base is in the machine's frame, where the chassis box stands on the
        // entity's base: the box goes from 0 to its height, so the top is its height.
        let top = chassis.size[1];
        let over = seat.position[1] - top;
        assert!(
            over.abs() < 0.02,
            "{name}: the seat's base {over} m over the chassis's top ({top}): the feet hang \
             in the air or sit in the steel"
        );
        // The eye is a seated body's over the seat: 1.2 to 1.5 m.
        let eye_over = seat.eye.map(|e| e[1] - seat.position[1]);
        assert!(
            eye_over.is_some_and(|h| (1.2..=1.5).contains(&h)),
            "{name}: the eye {eye_over:?} over the seat"
        );
        // And the player, put in the seat, sits there: its base is at the seat's base, in
        // the world.
        let _ = player;
    }
    // The player takes the big dumper's seat, once it stands beside it.
    let world = sim.world().clone();
    let dumper = named(&world, "Dumper HD");
    let at = world.entity(dumper).unwrap().position;
    let mut moved = world.clone();
    moved.entity_mut(player).unwrap().position = [at[0] + 2.0, at[1], at[2]];
    sim.replace_world(moved).unwrap();
    sim.enter(player, dumper, Some("driver")).unwrap();
    sim.step(5);
    let seated = sim.seated(player).expect("it sits");
    assert_eq!(seated.vehicle, dumper);
    let world = sim.world();
    let player_at = world.entity(player).unwrap().position;
    let dumper_at = world.entity(dumper).unwrap().position;
    let chassis = chassis(world.entity(dumper).unwrap());
    // The player's base is at the seat's base over the dumper's base: on the chassis's top.
    let over = player_at[1] - dumper_at[1];
    assert!(
        (over - chassis.size[1]).abs() < 0.05,
        "the player's base {over} m over the dumper's base, the chassis's top at {}: {player_at:?} {dumper_at:?}",
        chassis.size[1]
    );
}
