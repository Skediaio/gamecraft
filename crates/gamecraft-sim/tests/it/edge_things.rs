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

use gamecraft_sim::{EventKind, FALL_FLOOR_M, Sim, VehicleInput};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Terrain, TerrainEdit,
    TerrainSource, World,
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

/// Steps until `id` is said to have come to the floor (at most `most` ticks): the tick and
/// where it stopped. Every event of the ticks stepped is taken.
fn until_on_the_floor(sim: &mut Sim, id: EntityId, most: u64) -> Option<(u64, [f64; 3])> {
    let mut ticks = 0;
    while ticks < most {
        sim.step(1);
        ticks += 1;
        let found = sim
            .take_events()
            .into_iter()
            .find_map(|event| match event.kind {
                EventKind::CameToFloor { target, position } if target == id => {
                    Some((event.tick, position))
                }
                _ => None,
            });
        if found.is_some() {
            return found;
        }
    }
    None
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

/// A crate pushed over the edge stops at the floor: said once, with where it stopped; out of
/// the physics, at rest, its entity keeping its `body`; and it costs nothing more.
#[test]
fn a_crate_over_the_edge_stops_at_the_floor() {
    let mut world = ground();
    let the_crate = a_crate(&mut world, "crate", [EDGE_M - 3.0, 0.5, 0.0], 120.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.impulse_body(the_crate, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    let (tick, at) = until_on_the_floor(&mut sim, the_crate, 60 * 60)
        .expect("the crate is said to have come to the floor within a minute");
    let said = sim
        .take_events()
        .into_iter()
        .filter(|e| matches!(e.kind, EventKind::CameToFloor { target, .. } if target == the_crate))
        .count();
    let (place, body, dynamic) = where_it_is(&sim, the_crate);
    println!(
        "the crate came to the floor at tick {tick}, at {at:?}; its entity at {place:?}, body \\
         {body}, dynamic {dynamic}; said again {said} times"
    );
    assert!(
        at[1] <= FALL_FLOOR_M + 1.2 && at[1] >= FALL_FLOOR_M,
        "{at:?}"
    );
    assert_eq!(place, Some(at));
    assert!(
        body,
        "its entity keeps its `body`: a command may move it again"
    );
    assert!(!dynamic, "out of the physics");
    assert_eq!(said, 0, "said once");
    // At rest, and nothing more to pay: no body awake, no pose written.
    let (awake, us) = cost(&mut sim, 600);
    let after = where_it_is(&sim, the_crate).0;
    println!("  then: {awake} awake, {us:.0} us a tick, at {after:?}");
    assert_eq!(after, Some(at));
    assert_eq!(awake, 0);
    assert_eq!(sim.tick_work().poses_written, 0);
    assert!(sim.problems().is_empty(), "nothing went wrong: it stopped");
}

/// A vehicle driven over the edge with a driver and a passenger stops at the floor, said
/// once; its people are out of their seats, on the floor as a character that falls without
/// ground is today: at rest on it, with what a landing from that height does to them.
#[test]
fn a_vehicle_over_the_edge_stops_at_the_floor_and_its_people_meet_the_floor() {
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
    let (tick, at) = until_on_the_floor(&mut sim, DUMPER, 60 * 60)
        .expect("the dumper is said to have come to the floor within a minute");
    let (place, body, dynamic) = where_it_is(&sim, DUMPER);
    println!(
        "the dumper came to the floor at tick {tick}, at {at:?}; its entity at {place:?}, body \\
         {body}, dynamic {dynamic}"
    );
    assert!(
        at[1] >= FALL_FLOOR_M && at[1] <= FALL_FLOOR_M + 4.0,
        "{at:?}"
    );
    assert_eq!(place, Some(at));
    assert!(body);
    assert!(!dynamic);
    // Its people meet what a character that falls without ground meets today: out of their
    // seats when the vehicle stops, they land on the floor with the speed of the fall, the
    // landing is a `fall` of the whole of their health (1000 m at 134 m/s), and they go down.
    let people = [(driver, "the driver"), (passenger, "the passenger")];
    let mut landed: Vec<(EntityId, f64, [f64; 3])> = Vec::new();
    let mut gone: Vec<EntityId> = Vec::new();
    let mut ticks = 0;
    while ticks < 60 * 60 && (landed.len() < 2 || gone.len() < 2) {
        sim.step(1);
        ticks += 1;
        for event in sim.take_events() {
            match event.kind {
                EventKind::Fall { who, speed_mps, .. } => {
                    landed.push((who, speed_mps, common::pos(&sim, who)))
                }
                EventKind::Down { who, .. } => gone.push(who),
                _ => {}
            }
        }
    }
    for (who, what) in people {
        let (_, speed_mps, at_the_landing) = *landed
            .iter()
            .find(|(id, _, _)| *id == who)
            .unwrap_or_else(|| panic!("{what}: the landing is said, as a fall"));
        let down = gone.contains(&who);
        let seated = sim.body(who).and_then(|b| b.seated);
        let rests = sim.fallen(who).map(|f| (f.stage, f.rested));
        println!(
            "  {what}: landed {ticks} ticks after the dumper stopped, at {at_the_landing:?} \
             with {speed_mps:.1} m/s, down {down}, seated {seated:?}, its body {:?} at {:?}",
            rests,
            common::pos(&sim, who),
        );
        assert!(speed_mps > 100.0, "a fall of a kilometre: {speed_mps} m/s");
        assert!(
            at_the_landing.iter().all(|v| v.is_finite()),
            "{at_the_landing:?}"
        );
        assert!(
            down,
            "the landing of a fall from a kilometre is deadly, as any such landing"
        );
        assert!(seated.is_none());
    }
    // Nothing awake any more, nothing to pay.
    let (awake, _) = cost(&mut sim, 120);
    assert_eq!(awake, 0);
}

/// A thing in tow goes with what tows it: a crate jointed to another that is pushed over
/// the edge stops at the floor too, said once for each.
#[test]
fn a_thing_in_tow_over_the_edge_stops_at_the_floor() {
    let mut world = ground();
    let ahead = a_crate(&mut world, "ahead", [EDGE_M - 4.0, 0.5, 0.0], 120.0);
    let towed = a_crate(&mut world, "towed", [EDGE_M - 5.5, 0.5, 0.0], 120.0);
    // The joint of the towed one: fixed to the one ahead, 0.75 m along x either side.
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
    let (tick_ahead, at_ahead) =
        until_on_the_floor(&mut sim, ahead, 60 * 60).expect("the one ahead stops at the floor");
    let (tick_towed, at_towed) =
        until_on_the_floor(&mut sim, towed, 60 * 60).expect("the one in tow stops at the floor");
    println!("ahead: tick {tick_ahead} at {at_ahead:?}; towed: tick {tick_towed} at {at_towed:?}");
    // Jointed, they reach the floor one after the other: each is stopped in its own tick.
    assert!(
        tick_ahead.abs_diff(tick_towed) <= 3,
        "{tick_ahead} and {tick_towed}"
    );
    for at in [at_ahead, at_towed] {
        assert!(
            at[1] >= FALL_FLOOR_M && at[1] <= FALL_FLOOR_M + 1.2,
            "{at:?}"
        );
    }
    assert_ne!(sim.physics().is_dynamic(towed), Some(true));
}

/// A command that puts the thing back makes it move again as before: `entity.set` of its
/// place, and `body.teleport`: the body is built again where the world puts it, and is a
/// body like any other.
#[test]
fn a_command_that_puts_a_thing_back_makes_it_move_again() {
    let mut world = ground();
    let the_crate = a_crate(&mut world, "crate", [EDGE_M - 3.0, 0.5, 0.0], 120.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.impulse_body(the_crate, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    until_on_the_floor(&mut sim, the_crate, 60 * 60).expect("it stops at the floor");
    assert_ne!(sim.physics().is_dynamic(the_crate), Some(true));

    // entity.set of its position: back on the ground, well inside the map.
    let mut next = sim.world().clone();
    next.entity_mut(the_crate).unwrap().position = [0.0, 0.5, 0.0];
    sim.replace_world(next).unwrap();
    assert_eq!(
        sim.physics().is_dynamic(the_crate),
        Some(true),
        "a body again"
    );
    sim.step(60);
    let place = common::pos(&sim, the_crate);
    println!("after entity.set to the origin: at {place:?}");
    assert!(
        place[0].abs() < 3.0 && place[1] > 0.0 && place[1] < 2.0,
        "{place:?}: on the ground again"
    );

    // Over again, and back by body.teleport.
    sim.impulse_body(the_crate, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    until_on_the_floor(&mut sim, the_crate, 60 * 60).expect("it stops at the floor again");
    sim.teleport_body(the_crate, Some([0.0, 2.0, 0.0]), None)
        .unwrap();
    assert_eq!(sim.physics().is_dynamic(the_crate), Some(true));
    sim.step(60);
    let place = common::pos(&sim, the_crate);
    println!("after body.teleport above the origin: at {place:?}");
    assert!(
        place[1] > 0.0 && place[1] < 2.0,
        "{place:?}: it fell and lies on the ground"
    );
    // Said once for each time it stopped, and no more.
    sim.step(60);
    let said = sim
        .take_events()
        .into_iter()
        .filter(|e| matches!(e.kind, EventKind::CameToFloor { .. }))
        .count();
    assert_eq!(said, 0);
}

/// A flat terrain 64 m across at `height_m`, with the crate 3 m inside its east edge.
fn ground_at(height_m: f64) -> World {
    let mut world = World::new("the edge of the world", 2026_1227);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m },
        ..Terrain::default()
    });
    world
}

/// The crate pushed over the edge and stopped at the floor: the simulation, with every event
/// taken on the way.
fn crate_at_the_floor(height_m: f64) -> (Sim, EntityId) {
    // The floor: the ground (the flat terrain's height) at or under FALL_FLOOR_M, less
    // 1,000 m; above it, FALL_FLOOR_M.
    let floor = if height_m > FALL_FLOOR_M {
        FALL_FLOOR_M
    } else {
        height_m - 1000.0
    };
    let mut world = ground_at(height_m);
    let the_crate = a_crate(
        &mut world,
        "crate",
        [EDGE_M - 3.0, height_m + 0.5, 0.0],
        120.0,
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.impulse_body(the_crate, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    let (_, at) =
        until_on_the_floor(&mut sim, the_crate, 60 * 60).expect("the crate stops at the floor");
    assert!(
        at[1] >= floor && at[1] <= floor + 2.0,
        "{at:?} over {floor}"
    );
    (sim, the_crate)
}

/// How many times the crate was said to have come to the floor since the last look.
fn said_since(sim: &mut Sim, id: EntityId, ticks: u32) -> usize {
    let mut said = 0;
    for _ in 0..ticks {
        sim.step(1);
        said += sim
            .take_events()
            .into_iter()
            .filter(|e| matches!(e.kind, EventKind::CameToFloor { target, .. } if target == id))
            .count();
    }
    said
}

/// A whole take-over (another terrain, so no list of changes) that puts the crate elsewhere
/// makes it a body again there: it does not hang where the document puts it, out of the
/// physics. With only the terrain changed it stays at the floor, and is not said again.
#[test]
fn a_whole_take_over_that_moves_a_thing_at_the_floor_makes_it_fall_again() {
    let (mut sim, the_crate) = crate_at_the_floor(0.0);
    // Another terrain, and the crate in the air over the origin.
    let mut next = sim.world().clone();
    next.terrain.as_mut().unwrap().cell_m = 2.0;
    next.entity_mut(the_crate).unwrap().position = [0.0, 5.0, 0.0];
    sim.replace_world(next).unwrap();
    println!(
        "after the take-over: dynamic {:?}, at {:?}",
        sim.physics().is_dynamic(the_crate),
        common::pos(&sim, the_crate)
    );
    assert_eq!(
        sim.physics().is_dynamic(the_crate),
        Some(true),
        "a body again where the new world puts it"
    );
    sim.step(120);
    let at = common::pos(&sim, the_crate);
    println!("after the take-over: at {at:?}");
    assert!(
        at[1] > 0.0 && at[1] < 1.5,
        "{at:?}: it fell and rests on the ground"
    );

    // Only the terrain changed: the crate stays at the floor, said no more.
    let (mut sim, the_crate) = crate_at_the_floor(0.0);
    let mut next = sim.world().clone();
    next.terrain.as_mut().unwrap().cell_m = 2.0;
    sim.replace_world(next).unwrap();
    assert_ne!(sim.physics().is_dynamic(the_crate), Some(true));
    assert_eq!(said_since(&mut sim, the_crate, 10), 0, "no second event");
    assert_eq!(
        sim.at_the_floor().collect::<Vec<_>>(),
        vec![the_crate],
        "still at the floor"
    );
}

/// A thing that is gone, or whose body was taken off, while at the floor leaves the list (and
/// so the hash) at the next take-over; undo of the removal brings it back as it was.
#[test]
fn a_thing_that_is_gone_leaves_the_floor_list() {
    let (mut sim, the_crate) = crate_at_the_floor(0.0);
    assert_eq!(sim.at_the_floor().collect::<Vec<_>>(), vec![the_crate]);
    let at_the_floor = sim.state_hash();
    // Its body taken off: no longer a body at the floor.
    let mut next = sim.world().clone();
    next.entity_mut(the_crate).unwrap().remove_component("body");
    sim.replace_world(next).unwrap();
    let without_body = sim.state_hash();
    println!(
        "hash at the floor {at_the_floor:016x}, without its body {without_body:016x}; the list \
         now {:?}",
        sim.at_the_floor().collect::<Vec<_>>()
    );
    assert_eq!(sim.at_the_floor().count(), 0, "the list forgot it");
    // The mark is gone with the list: a simulation made from this world's document (the
    // crate where it lies, without a body) and stepped as far has the same hash. It differs
    // in nothing: the same world, the same ticks.
    let document = sim.world().clone();
    let mut plain = Sim::new(document).unwrap();
    for _ in 0..sim.tick() {
        plain.step(1);
        plain.take_events();
    }
    println!(
        "the run {:#018x}, one made from its document {:#018x}",
        sim.state_hash(),
        plain.state_hash()
    );
    assert_eq!(
        sim.state_hash(),
        plain.state_hash(),
        "nothing of the floor left in the state"
    );

    // Removed: out of the list too.
    let (mut sim, the_crate) = crate_at_the_floor(0.0);
    let mut next = sim.world().clone();
    next.remove_entity(the_crate);
    sim.replace_world(next).unwrap();
    sim.step(10);
    assert!(sim.world().entity(the_crate).is_none());
    assert_eq!(sim.at_the_floor().count(), 0, "the list forgot it");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// A terrain under the floor is ground: a crate dropped on a flat terrain at −1,200 m rests
/// on it and is not said to come to the floor (it did not). Pushed over that terrain's edge
/// it stops too, at the lower of the floor and a bound under the terrain's lowest point.
#[test]
fn a_terrain_under_the_floor_is_ground() {
    let mut world = ground_at(-1200.0);
    let the_crate = a_crate(&mut world, "crate", [0.0, -1199.5, 0.0], 120.0);
    let mut sim = Sim::new(world).unwrap();
    let said = said_since(&mut sim, the_crate, 120);
    let at = common::pos(&sim, the_crate);
    println!("on the terrain at −1,200 m: at {at:?}, said {said}");
    assert_eq!(said, 0, "it lies on the terrain, not at the floor");
    assert!(
        at[1] > -1200.1 && at[1] < -1199.9,
        "{at:?}: resting on the terrain"
    );
    assert_eq!(
        sim.physics().is_dynamic(the_crate),
        Some(true),
        "still a body"
    );

    // Over that terrain's edge.
    sim.impulse_body(the_crate, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    let (tick, at) = until_on_the_floor(&mut sim, the_crate, 60 * 60)
        .expect("over the edge of a terrain under the floor it stops too");
    println!("over its edge: stopped at tick {tick} at {at:?}");
    // The bound is the ground nearest to it, clamped into the square (−1,200 here), less
    // 1,000 m; its middle is above it by its box.
    assert!(
        at[1] <= -2200.0 + 1.2 && at[1] > -2201.0,
        "{at:?}: under the terrain, its underside on the bound"
    );
    assert_ne!(sim.physics().is_dynamic(the_crate), Some(true));
}

/// A save made after the stop, loaded, goes on with the same hashes and says the floor no
/// more. (`sim.stop {keep: true}` and `sim.start` again is the engine's; see its test.)
#[test]
fn a_thing_at_the_floor_stays_there_and_is_not_said_again() {
    let (mut sim, the_crate) = crate_at_the_floor(0.0);
    let hash = sim.state_hash();
    // A copy (a rollback's snapshot) hashes the same, and goes on the same.
    let mut copy = sim.clone();
    assert_eq!(copy.state_hash(), hash);
    assert_eq!(said_since(&mut sim, the_crate, 120), 0, "said no more");
    copy.step(120);
    assert_eq!(sim.state_hash(), copy.state_hash());
    let place = common::pos(&sim, the_crate);
    println!(
        "after 120 more ticks: hash {:016x}, at {place:?}",
        sim.state_hash()
    );
    assert!(
        place[1] >= FALL_FLOOR_M && place[1] <= FALL_FLOOR_M + 2.0,
        "{place:?}"
    );
}

/// A `body.teleport` of a thing at the floor that is refused says an error and leaves it at
/// the floor, in the list: the id leaves the list only once the body is built again (here
/// the place is not finite, which the command refuses before it touches the floor).
#[test]
fn a_teleport_that_is_refused_leaves_the_thing_at_the_floor() {
    let (mut sim, the_crate) = crate_at_the_floor(0.0);
    let place = common::pos(&sim, the_crate);
    let r = sim.teleport_body(the_crate, Some([f64::NAN, 0.0, 0.0]), None);
    println!(
        "teleport to a place that is not finite: {r:?}; the list {:?}",
        sim.at_the_floor().collect::<Vec<_>>()
    );
    assert!(r.is_err(), "the command says an error");
    assert_eq!(sim.at_the_floor().collect::<Vec<_>>(), vec![the_crate]);
    assert_eq!(common::pos(&sim, the_crate), place);
    assert_ne!(sim.physics().is_dynamic(the_crate), Some(true));
}

/// The floor is a function of the ground as it is now, read at one point when a middle is at
/// or under `FALL_FLOOR_M`: a flat terrain at 0 with a pit of 5 m has its floor at −1,000 m
/// (the ground nearest to the crate, clamped into the square, is above the floor), and a
/// terrain taken away leaves no trace of itself in it.
#[test]
fn the_floor_follows_the_ground_as_it_is_now() {
    // A pit of 5 m at the origin of a flat terrain at 0: the crate pushed over the east
    // edge stops at −1,000 m, not 5 m lower.
    let mut world = ground_at(0.0);
    world
        .terrain
        .as_mut()
        .unwrap()
        .edits
        .push(TerrainEdit::Lower {
            center: [0.0, 0.0],
            radius_m: 3.0,
            strength_m: 5.0,
            falloff: 0.5,
        });
    let the_crate = a_crate(&mut world, "crate", [EDGE_M - 3.0, 0.5, 0.0], 120.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.impulse_body(the_crate, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    let (tick, at) =
        until_on_the_floor(&mut sim, the_crate, 60 * 60).expect("the crate stops at the floor");
    println!("a terrain at 0 with a pit of 5 m: stopped at tick {tick} at {at:?}");
    assert!(
        at[1] >= FALL_FLOOR_M && at[1] <= FALL_FLOOR_M + 1.2,
        "{at:?}: at the floor of the world, not under the pit"
    );

    // A terrain taken away by a whole take-over: the ground goes with it, so the floor is
    // the world's own. (Until 2026-12-28 the simulation kept the ground it had: the rebuild
    // of a world without a terrain read as "keep the current ground", found here.)
    let (mut sim, the_crate) = crate_at_the_floor(-1200.0);
    let mut next = sim.world().clone();
    next.terrain = None;
    next.entity_mut(the_crate).unwrap().position = [0.0, -999.0, 0.0];
    sim.replace_world(next).unwrap();
    let kept = sim.heights().is_some();
    assert!(
        !kept,
        "a take-over to a world without a terrain takes the ground away"
    );
    let (tick, at) = until_on_the_floor(&mut sim, the_crate, 60 * 60)
        .expect("it falls and stops at the floor of the world");
    println!(
        "the terrain taken from the document: the simulation keeps its ground {kept}; the crate \
         stopped at tick {tick} at {at:?}; the floor of the world is {FALL_FLOOR_M}"
    );
    assert!(
        at[1] >= FALL_FLOOR_M && at[1] <= FALL_FLOOR_M + 2.0,
        "{at:?}: the world's floor, not a bound under a ground that is gone"
    );
}

/// A take-over to a world without a terrain takes the ground away with it, both ways
/// (`Sim::replace_world` and `Sim::replace_world_whole`): the document says none, so the
/// simulation has none. A character, a loose thing, a vehicle and a corpse on that ground
/// fall from the next tick and stop at the floor of the world; the ground is nowhere for a
/// ray; the water the document laid on it, the ruts and the fields that hung on the terrain
/// are gone. And back again: a terrain after none is ground again, as a start builds it,
/// and what fell stands where the take-over puts it.
#[test]
fn a_take_over_to_a_world_without_a_terrain_takes_the_ground_with_it() {
    use gamecraft_world::{Lies, LiesOn, Runoff, RunoffCell};

    fn scene() -> (Sim, [EntityId; 4]) {
        let mut world = dumper_at_the_edge();
        let at = world.entity(DUMPER).map_or([0.0; 3], |e| e.position);
        let man = a_man(&mut world, "man", [at[0] - 4.0, 0.0, at[2]]);
        // One that no fall kills: it has no health, so it lives at the floor of the world.
        world
            .add_entity(EntityDraft {
                name: "the hardy one".into(),
                position: [at[0] - 8.0, 0.0, at[2]],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        let the_crate = a_crate(&mut world, "crate", [at[0] + 4.0, 0.5, at[2]], 120.0);
        let lies = Lies {
            fall: None,
            on: LiesOn::Side,
            at: [at[0], 0.3, at[2] + 4.0],
            rotation: [
                0.0,
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
            ],
            size: [0.25, 1.8, 0.5],
        };
        let corpse = world
            .add_entity(EntityDraft {
                name: "corpse".into(),
                position: [at[0], 0.0, at[2] + 4.0],
                components: vec![
                    Component::Character(Character {
                        collapse: Some(Default::default()),
                        lies: Some(lies),
                        ..Character::falling()
                    }),
                    Component::Health(common::health(0.0)),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        // A metre of water in the cell at the origin.
        world.runoff = Some(Runoff {
            cells: vec![RunoffCell {
                cell: [0, 0],
                depth_m: 1.0,
                wetness: 0.5,
            }],
            ..Runoff::default()
        });
        let mut sim = Sim::new(world).unwrap();
        sim.step(60);
        (sim, [man, the_crate, DUMPER, corpse])
    }

    /// Where each of the four is, metres.
    fn places_of(sim: &Sim, ids: &[EntityId; 4]) -> Vec<[f64; 3]> {
        ids.iter()
            .map(|id| {
                sim.world()
                    .entity(*id)
                    .map_or([f64::NAN; 3], |e| e.position)
            })
            .collect()
    }

    fn heights_of(places: &[[f64; 3]]) -> Vec<f64> {
        places.iter().map(|at| at[1]).collect()
    }

    for whole in [false, true] {
        let (mut sim, ids) = scene();
        let places_before = places_of(&sim, &ids);
        let before = heights_of(&places_before);
        let hardy = sim
            .world()
            .entities()
            .find(|e| e.name == "the hardy one")
            .map(|e| e.id)
            .expect("the hardy one");
        let hardy_before = common::pos(&sim, hardy);
        println!("on the ground, whole {whole}: {before:?}");
        assert!(
            before.iter().all(|y| *y > -1.0 && *y < 3.0),
            "{before:?}: all four on the ground"
        );
        assert!(sim.ground().is_some());
        assert!(
            sim.physics()
                .ray_against_terrain([0.0, 50.0, 0.0], [0.0, -1.0, 0.0], 200.0)
                .is_some(),
            "the terrain is in the physics"
        );
        assert!(
            sim.runoff_depth_at(2.0, 2.0) > 0.0 || sim.runoff().depth_at(0.0, 0.0) > 0.0,
            "the water the document laid is on the ground"
        );

        // The terrain taken away. (The site's soils name its terrain's layers, which a world
        // without a terrain cannot have: they go with it, or the world is not valid.)
        let mut next = sim.world().clone();
        next.terrain = None;
        next.soils.clear();
        if whole {
            sim.replace_world_whole(next).unwrap();
        } else {
            sim.replace_world(next).unwrap();
        }
        assert!(
            sim.ground().is_none() && sim.heights().is_none(),
            "whole {whole}: no ground, as the document says"
        );
        assert!(
            sim.physics()
                .ray_against_terrain([0.0, 50.0, 0.0], [0.0, -1.0, 0.0], 200.0)
                .is_none(),
            "whole {whole}: the terrain is gone from the physics"
        );
        assert!(
            sim.ruts_view().is_none(),
            "whole {whole}: no ruts on a ground that is gone"
        );
        assert_eq!(
            sim.runoff_depth_at(2.0, 2.0),
            0.0,
            "whole {whole}: the water went with the ground"
        );
        // From the next tick they fall: the loose things, the vehicle and the corpse move
        // at once; a character leaves the ground it stood on in that tick and moves from
        // the one after, as it does walking off an edge (`motion.rs`).
        sim.step(1);
        let after_one = heights_of(&places_of(&sim, &ids));
        println!("one tick after, whole {whole}: {after_one:?}");
        for ((what, was), now) in ["the crate", "the dumper", "the corpse"]
            .into_iter()
            .zip(before.iter().skip(1))
            .zip(after_one.iter().skip(1))
        {
            assert!(
                *now < *was - 1e-6,
                "whole {whole}, {what}: {now} against {was}: it falls from the next tick"
            );
        }
        assert_eq!(after_one[0], before[0], "the man stands that one tick");
        sim.step(1);
        let man = sim
            .world()
            .entity(ids[0])
            .map_or(f64::NAN, |e| e.position[1]);
        println!("two ticks after, whole {whole}: the man at {man}");
        assert!(
            man < before[0] - 1e-6,
            "whole {whole}, the man: {man} against {}: it falls from the next tick",
            before[0]
        );
        // And they end at the floor of the world: the loose thing and the vehicle are said
        // to have come to it and leave the physics, and the character is put to rest where a
        // character falls to (`FALL_FLOOR_M`). A corpse falls too, and rests where its own
        // rule says: what is not at rest within `SETTLING_TICKS_MAX` ticks rests where it is,
        // a body beyond the edge of the world included (2026-12-27), so it does not reach
        // the floor.
        fn at_floor(sim: &Sim, id: EntityId) -> bool {
            sim.world()
                .entity(id)
                .is_some_and(|e| e.position[1] <= FALL_FLOOR_M + 4.0)
        }
        let mut said = Vec::new();
        let mut ticks = 0;
        loop {
            let done = at_floor(&sim, ids[0])
                && at_floor(&sim, hardy)
                && [ids[1], ids[2]]
                    .into_iter()
                    .all(|id| sim.physics().is_dynamic(id) != Some(true))
                && sim.fallen(ids[3]).is_some_and(|f| f.rested);
            if done || ticks >= 60 * 60 * 5 {
                break;
            }
            sim.step(1);
            ticks += 1;
            for event in sim.take_events() {
                if let EventKind::CameToFloor { target, .. } = event.kind {
                    said.push(target);
                }
            }
        }
        for (what, id) in ["the man", "the crate", "the dumper"].into_iter().zip(ids) {
            let at = sim.world().entity(id).map_or([f64::NAN; 3], |e| e.position);
            println!(
                "whole {whole}, {what}: at {at:?} after {ticks} ticks, dynamic {:?}, down {}",
                sim.physics().is_dynamic(id),
                sim.downed(id).is_some()
            );
            assert!(
                at[1] >= FALL_FLOOR_M - 4.0 && at[1] <= FALL_FLOOR_M + 4.0,
                "whole {whole}, {what}: {at:?}: it falls to the floor of the world"
            );
        }
        let corpse_at = sim
            .world()
            .entity(ids[3])
            .map_or([f64::NAN; 3], |e| e.position);
        println!(
            "whole {whole}, the corpse: at {corpse_at:?} after {ticks} ticks, rested {:?}",
            sim.fallen(ids[3]).map(|f| (f.stage, f.rested))
        );
        assert!(
            corpse_at[1] < before[3] - 100.0,
            "whole {whole}, the corpse: {corpse_at:?}: it falls"
        );
        assert!(
            sim.fallen(ids[3]).is_some_and(|f| f.rested),
            "whole {whole}, the corpse rests where its rule says"
        );
        // Said once each: the crate, the dumper and whatever part of it fell its own way; the
        // character and the corpse never, a character's fall is not said that way.
        let mut once = said.clone();
        once.sort();
        once.dedup();
        assert_eq!(
            once.len(),
            said.len(),
            "whole {whole}: every body said once: {said:?}"
        );
        assert!(said.contains(&ids[1]) && said.contains(&ids[2]), "{said:?}");
        assert!(
            !said.contains(&ids[0]) && !said.contains(&ids[3]),
            "{said:?}"
        );
        assert!(
            said.iter()
                .all(|id| sim.world().entity(*id).is_some_and(|e| e.body().is_some())),
            "whole {whole}: only bodies are said to have come to the floor: {said:?}"
        );
        assert_ne!(sim.physics().is_dynamic(ids[1]), Some(true));
        assert_ne!(sim.physics().is_dynamic(ids[2]), Some(true));

        // And back again: a terrain after none. The ground is there, as a start builds it;
        // the one that lives stands where the take-over puts it; the crate and the dumper lie
        // at the floor as the document has them and are said no more; a corpse lies where its
        // record has it over what the document says of its place (`edge_fall.rs`), let go
        // again by the change, and so does the man, whom the fall of a kilometre killed: he
        // lies at the floor of the world and is not lifted on the ground over him; a crate
        // placed on the new ground rests on it.
        assert!(
            sim.is_dead(ids[0]),
            "whole {whole}: the fall killed the man"
        );
        assert!(
            !sim.is_dead(hardy) && sim.fallen(hardy).is_none(),
            "whole {whole}: the hardy one lives and is on its feet"
        );
        let mut next = sim.world().clone();
        next.terrain = Some(Terrain {
            size_m: 400.0,
            cell_m: 2.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        next.entity_mut(ids[0]).unwrap().position = places_before[0];
        next.entity_mut(hardy).unwrap().position = hardy_before;
        next.entity_mut(ids[3]).unwrap().position = places_before[3];
        let corpse_was = common::pos(&sim, ids[3]);
        let fresh = a_crate(&mut next, "fresh", [0.0, 0.5, 0.0], 120.0);
        let at_the_floor = [common::pos(&sim, ids[1]), common::pos(&sim, ids[2])];
        sim.replace_world(next).unwrap();
        assert!(sim.ground().is_some(), "whole {whole}: ground again");
        assert!(
            sim.physics()
                .ray_against_terrain([0.0, 50.0, 0.0], [0.0, -1.0, 0.0], 200.0)
                .is_some(),
            "whole {whole}: the terrain is in the physics again"
        );
        for _ in 0..120 {
            sim.step(1);
            for event in sim.take_events() {
                assert!(
                    !matches!(event.kind, EventKind::CameToFloor { .. }),
                    "whole {whole}: nothing at the floor is said to come to it again: {:?}",
                    event.kind
                );
            }
        }
        for (what, id, was) in [
            ("the hardy one", hardy, hardy_before),
            ("the fresh crate", fresh, [0.0; 3]),
        ] {
            let at = common::pos(&sim, id);
            println!("whole {whole}, {what}, back on the ground: {at:?} (put at {was:?})");
            assert!(
                at[1] > -1.0 && at[1] < 3.0,
                "whole {whole}, {what}: {at:?}: it stands on the ground again"
            );
        }
        for (what, id, was) in [
            ("the crate", ids[1], at_the_floor[0]),
            ("the dumper", ids[2], at_the_floor[1]),
        ] {
            let at = common::pos(&sim, id);
            println!("whole {whole}, {what}, still at the floor: {at:?}");
            assert!(
                (at[1] - was[1]).abs() < 1.0,
                "whole {whole}, {what}: {at:?} against {was:?}"
            );
        }
        let man_at = common::pos(&sim, ids[0]);
        println!("whole {whole}, the man, dead at the floor: {man_at:?}");
        assert!(
            (man_at[1] - FALL_FLOOR_M).abs() < 1.0,
            "whole {whole}, the man: {man_at:?}: he lies at the floor of the world"
        );
        let corpse_at = common::pos(&sim, ids[3]);
        println!("whole {whole}, the corpse, still down: {corpse_at:?} (was {corpse_was:?})");
        assert!(
            corpse_at[1] < -400.0,
            "whole {whole}, the corpse: {corpse_at:?}: it lies where its record has it"
        );
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
}

/// A body under −1,000 m whose x or z is beyond the coordinate limit is the problem it
/// always was: it leaves the physics, a sentence says so, and it is not said to have come to
/// the floor, nor is that place written into the world.
#[test]
fn a_body_under_the_floor_and_beyond_the_world_leaves_it_as_before() {
    let edge = gamecraft_world::limits::MAX_COORDINATE_M;
    let mut world = ground_at(0.0);
    let the_crate = a_crate(&mut world, "crate", [0.0, 0.5, 0.0], 120.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    // Just inside the edge of the world, a metre over the floor, and flying out of it and
    // down at 280 m/s either way (396 m/s: 4.7 m in a tick, so past the edge and under the
    // floor in the same tick).
    sim.teleport_body(the_crate, Some([edge - 0.5, FALL_FLOOR_M + 1.0, 0.0]), None)
        .unwrap();
    sim.set_body_velocity(the_crate, [280.0, -280.0, 0.0], [0.0; 3])
        .unwrap();
    let mut said = 0;
    let mut problems = Vec::new();
    for _ in 0..3 {
        sim.step(1);
        said += sim
            .take_events()
            .into_iter()
            .filter(|e| matches!(e.kind, EventKind::CameToFloor { .. }))
            .count();
        problems = sim.problems().to_vec();
    }
    let place = sim.world().entity(the_crate).map(|e| e.position);
    let dynamic = sim.physics().is_dynamic(the_crate);
    println!(
        "said {said}; dynamic {dynamic:?}; problems {problems:?}; the entity at {place:?}; the \
         list {:?}",
        sim.at_the_floor().collect::<Vec<_>>()
    );
    assert_eq!(said, 0, "not said to have come to the floor");
    assert_eq!(sim.at_the_floor().count(), 0);
    assert_ne!(
        dynamic,
        Some(true),
        "out of the physics, as a body beyond the world always was"
    );
    assert!(!problems.is_empty(), "a sentence says it left the world");
    assert!(
        place.is_some_and(|p| p.iter().all(|v| v.is_finite() && v.abs() <= edge)),
        "{place:?}: nothing beyond the world written"
    );
}
