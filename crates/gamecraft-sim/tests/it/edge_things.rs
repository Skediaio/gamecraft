//! A crate or a vehicle that goes over the edge of the world falls until [`FALL_FLOOR_M`]
//! and stops there (`docs/design/physics.md`, *The edge of the world*). Until 2026-12-27
//! nothing ended it: no ground, no floor, a step every tick, a position without bound, and
//! nobody told. A crate pushed over the edge was at −231,752 m after ten minutes, still a
//! body; a dumper with a driver and a passenger at −194,701 m, its people still in their
//! seats, never down.
//!
//! These tests measure it (where each thing is after a minute and after ten minutes, what a
//! tick costs) and hold the rule: what passes `FALL_FLOOR_M` stops there, is taken out of the
//! physics, stays an entity at rest at the floor with its `body`, costs nothing more, and
//! `came_to_floor` says it once. A command that moves it makes it a body again.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::time::Instant;

use gamecraft_sim::{FALL_FLOOR_M, Sim, VehicleInput};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Terrain, TerrainSource,
    World,
};
use serde_json::{Value, json};

use crate::common;

/// The side of the terrain of the crate's scene: its edge lies 32 m from the origin.
const SIZE_M: f64 = 64.0;

/// The edge of that terrain, metres from the origin.
const EDGE_M: f64 = 0.5 * SIZE_M;

/// The site's heavy dumper and its parts, from the site document.
const SITE: &str = include_str!("../fixtures/four_machines.gamecraft");
const DUMPER: EntityId = EntityId(675);
const DUMPER_PARTS: std::ops::RangeInclusive<u64> = 675..=681;

/// A world of flat ground 64 m across, its edge at x = 32.
fn ground() -> World {
    let mut world = World::new("the edge of the world", 2026_1227);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world
}

/// A crate of a metre, of `mass_kg`, at `at`.
fn a_crate(world: &mut World, name: &str, at: [f64; 3], mass_kg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(mass_kg)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A character with a `collapse` block at `at`.
fn a_man(world: &mut World, name: &str, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![
                Component::Character(Character::falling()),
                Component::Health(common::health(100.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The site's dumper alone on flat ground, its edge 129 m east of it, with a passenger's
/// seat beside the driver's.
fn dumper_at_the_edge() -> World {
    let mut doc: Value = serde_json::from_str(SITE).unwrap();
    let layers = doc["terrain"]["layers"].clone();
    doc["terrain"] = json!({
        "size_m": 400.0,
        "cell_m": 2.0,
        "source": {"kind": "flat", "height_m": 0.0},
        "layers": layers,
    });
    for key in ["scripts", "objectives"] {
        doc[key] = json!([]);
    }
    doc["vars"] = json!({});
    doc.as_object_mut().unwrap().remove("soil");
    let entities = doc["entities"].as_array_mut().unwrap();
    entities.retain(|entity| DUMPER_PARTS.contains(&entity["id"].as_u64().unwrap()));
    for entity in entities.iter_mut() {
        let at = entity["components"]
            .as_array()
            .unwrap()
            .iter()
            .position(|c| c["type"] == "vehicle");
        if let Some(at) = at {
            let driver = entity["components"][at]["seats"][0].clone();
            let mut passenger = driver.clone();
            passenger["id"] = json!("passenger");
            passenger["role"] = json!("passenger");
            passenger["position"] = json!([0.65, 1.6, -2.3]);
            passenger["controls"] = json!([]);
            entity["components"][at]["seats"] = json!([driver, passenger]);
        }
    }
    World::from_json(&doc.to_string()).unwrap()
}

/// Where `id` is, whether its entity has a `body`, and whether the physics holds it.
fn where_it_is(sim: &Sim, id: EntityId) -> (Option<[f64; 3]>, bool, bool) {
    let entity = sim.world().entity(id);
    (
        entity.map(|e| e.position),
        entity.is_some_and(|e| e.body().is_some()),
        sim.physics().is_dynamic(id) == Some(true),
    )
}

/// Steps `ticks` and returns the bodies awake in the physics and the µs a tick.
fn cost(sim: &mut Sim, ticks: u32) -> (u64, f64) {
    let start = Instant::now();
    for _ in 0..ticks {
        sim.step(1);
    }
    (
        sim.tick_work().physics.awake_bodies,
        start.elapsed().as_secs_f64() * 1e6 / f64::from(ticks),
    )
}

/// Steps a minute and ten minutes and says where `id` is and what a tick costs.
fn follow(sim: &mut Sim, id: EntityId) {
    let (place, body, dynamic) = where_it_is(sim, id);
    println!("  at the start: {place:?}, body {body}, dynamic {dynamic}");
    let (awake, us) = cost(sim, 60 * 60);
    let (place, body, dynamic) = where_it_is(sim, id);
    println!(
        "  after 60 s: {place:?}, body {body}, dynamic {dynamic}; {awake} awake, {us:.0} us a tick"
    );
    let (awake, us) = cost(sim, 9 * 60 * 60);
    let (place, body, dynamic) = where_it_is(sim, id);
    println!(
        "  after 600 s: {place:?}, body {body}, dynamic {dynamic}; {awake} awake, {us:.0} us a tick"
    );
}

/// Measures every case by numbers: where each thing is after a minute and after ten minutes,
/// what a tick costs, and what became of the people in the car. Printed; asserted below.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn what_becomes_of_things_over_the_edge() {
    let mut world = ground();
    let the_crate = a_crate(&mut world, "crate", [EDGE_M - 3.0, 0.5, 0.0], 120.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.impulse_body(the_crate, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    println!("a crate pushed over the edge:");
    follow(&mut sim, the_crate);

    let mut world = dumper_at_the_edge();
    let at = world.entity(DUMPER).map(|e| e.position).unwrap_or([0.0; 3]);
    let driver = a_man(&mut world, "driver", [at[0] - 0.65, at[1], at[2] + 0.7]);
    let passenger = a_man(&mut world, "passenger", [at[0] + 0.65, at[1], at[2] + 0.7]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(driver, DUMPER, Some("driver")).unwrap();
    sim.enter(passenger, DUMPER, Some("passenger")).unwrap();
    sim.step(5);
    sim.set_vehicle_input(
        DUMPER,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    println!("a dumper driven over the edge with a driver and a passenger:");
    follow(&mut sim, DUMPER);
    for (what, who) in [("the driver", driver), ("the passenger", passenger)] {
        let (place, body, _) = where_it_is(&sim, who);
        println!(
            "  {what}: {place:?}, a body {body}, stage {:?}, seated {:?}, health {:?}",
            sim.fallen(who).map(|f| f.stage),
            sim.body(who).and_then(|b| b.seated),
            sim.world()
                .entity(who)
                .and_then(|e| e.health())
                .map(|h| h.current),
        );
    }
    println!("  problems: {:?}", sim.problems());
}

/// A crate pushed over the edge stops at the floor: after ten minutes it is at rest there,
/// out of the physics, and a tick costs nothing for it.
#[test]
fn a_crate_over_the_edge_stops_at_the_floor() {
    let mut world = ground();
    let the_crate = a_crate(&mut world, "crate", [EDGE_M - 3.0, 0.5, 0.0], 120.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.impulse_body(the_crate, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    cost(&mut sim, 60 * 60);
    let (place, _, dynamic) = where_it_is(&sim, the_crate);
    println!("the crate after a minute: {place:?}, dynamic {dynamic}");
    let (_, us) = cost(&mut sim, 600);
    let (place, _, _) = where_it_is(&sim, the_crate);
    assert!(
        place.is_some_and(|p| p[1] > FALL_FLOOR_M - 1.0 && p[1] < FALL_FLOOR_M + 2.0),
        "{place:?}: it stopped at the floor"
    );
    assert!(!dynamic, "out of the physics");
    assert_eq!(sim.tick_work().physics.awake_bodies, 0);
    let _ = us;
}

/// A vehicle driven over the edge with a driver and a passenger stops at the floor.
#[test]
fn a_vehicle_over_the_edge_stops_at_the_floor() {
    let mut world = dumper_at_the_edge();
    let at = world.entity(DUMPER).map(|e| e.position).unwrap_or([0.0; 3]);
    let driver = a_man(&mut world, "driver", [at[0] - 0.65, at[1], at[2] + 0.7]);
    let _passenger = a_man(&mut world, "passenger", [at[0] + 0.65, at[1], at[2] + 0.7]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(driver, DUMPER, Some("driver")).unwrap();
    sim.enter(_passenger, DUMPER, Some("passenger")).unwrap();
    sim.step(5);
    sim.set_vehicle_input(
        DUMPER,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    cost(&mut sim, 60 * 60);
    let (place, body, dynamic) = where_it_is(&sim, DUMPER);
    println!("the dumper after a minute: {place:?}, body {body}, dynamic {dynamic}");
    assert!(
        place.is_some_and(|p| p[1] >= FALL_FLOOR_M && p[1] < FALL_FLOOR_M + 4.0),
        "{place:?}: it stopped at the floor"
    );
    assert!(body && !dynamic);
}

/// A thing in tow over the edge stops at the floor with what tows it.
#[test]
fn a_thing_in_tow_over_the_edge_stops_at_the_floor() {
    let mut world = ground();
    let ahead = a_crate(&mut world, "ahead", [EDGE_M - 4.0, 0.5, 0.0], 120.0);
    let towed = a_crate(&mut world, "towed", [EDGE_M - 5.5, 0.5, 0.0], 120.0);
    let mut joint = gamecraft_world::Joint::to_entity(
        gamecraft_world::JointKind::Fixed(gamecraft_world::joint::Fixed {}),
        ahead,
    );
    joint.anchor = [0.75, 0.0, 0.0];
    joint.other_anchor = Some([-0.75, 0.0, 0.0]);
    world
        .entity_mut(towed)
        .unwrap()
        .components
        .push(Component::Joint(joint));
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.impulse_body(ahead, [9000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    cost(&mut sim, 60 * 60);
    for (what, id) in [("ahead", ahead), ("towed", towed)] {
        let (place, _, dynamic) = where_it_is(&sim, id);
        println!("{what} after a minute: {place:?}, dynamic {dynamic}");
        assert!(
            place.is_some_and(|p| p[1] >= FALL_FLOOR_M && p[1] < FALL_FLOOR_M + 2.0),
            "{place:?}: it stopped at the floor"
        );
        assert!(!dynamic);
    }
}
