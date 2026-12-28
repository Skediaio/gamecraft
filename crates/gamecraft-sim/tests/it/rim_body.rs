//! Who falls beyond the edge of the world lies on the floor where they fell
//! (`docs/design/physics.md`, *The edge of the world*). Until 2026-12-28 a character that came
//! to the floor of the world under the terrain (the people of a vehicle that stopped there,
//! a character put beyond the edge or under the ground) was put on the ground a kilometre
//! over it: the step landed a body that was under the ground on the ground above it (`y <=
//! ground`), and the fall's swing read the terrain's height under the sole however far above
//! its reach it was. The body was then drawn and kept at the rim, y = 0.
//!
//! These tests measure it (where a walker, a character put beyond the edge and the people of
//! the dumper go, tick by tick) and hold the rule: a ground is a ground for a body in the air
//! only within reach of it, the step height upwards, as for walking; a fall beyond the edge
//! lies on the floor where it landed; what is at the floor stays there, in no water; a body
//! that falls inside the terrain stays inside it (`edge_fall.rs`); a character that stands on
//! the ground rises with it, as ever (`terrain_cmds.rs`, the crater); and the scenes where
//! nobody leaves the terrain hash as they did.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::collapse::FallStage;
use gamecraft_sim::{EventKind, FALL_FLOOR_M, Sim, VehicleInput};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Swim, Terrain,
    TerrainEdit, TerrainSource, Water, World,
};
use serde_json::{Value, json};

use crate::common;

/// The side of the terrain of the small scenes: its edge lies 32 m from the origin.
const SIZE_M: f64 = 64.0;

/// The edge of that terrain, metres from the origin.
const EDGE_M: f64 = 0.5 * SIZE_M;

/// The site's dumper and its parts, from the site document.
const SITE: &str = include_str!("../fixtures/four_machines.gamecraft");
const DUMPER: EntityId = EntityId(675);
const DUMPER_PARTS: std::ops::RangeInclusive<u64> = 675..=681;

/// A world of flat ground 64 m across at `height_m`, its edge at x = 32.
fn ground_at(height_m: f64) -> World {
    let mut world = World::new("the edge of the world", 2026_1228);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m },
        ..Terrain::default()
    });
    world
}

/// A world of 256 m with a hill: flat ground at 0 with a cone of `strength_m` over
/// `radius_m` at the origin (its slope is about `strength_m / radius_m`).
fn hill(strength_m: f64, radius_m: f64) -> World {
    let mut world = World::new("a hill", 2026_1228);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world
        .terrain
        .as_mut()
        .unwrap()
        .edits
        .push(TerrainEdit::Raise {
            center: [0.0, 0.0],
            radius_m,
            strength_m,
            falloff: 1.0,
        });
    world
}

/// The ground of `world` at (`x`, `z`), from its terrain.
fn the_ground(world: &World, x: f64, z: f64) -> f64 {
    world
        .terrain
        .as_ref()
        .unwrap()
        .build()
        .unwrap()
        .height_at(x, z)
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

/// Downs `who` where it stands: its health at 0, through a take-over.
fn down(sim: &mut Sim, who: EntityId) {
    let mut next = sim.world().clone();
    next.entity_mut(who)
        .unwrap()
        .set_component(Component::Health(common::health(0.0)));
    sim.replace_world(next).unwrap();
}

/// The site's dumper alone on flat ground, its edge 129 m north of it, with a passenger's
/// seat beside the driver's (as `edge_things.rs` has it).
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

/// The dumper driven north over the edge of the world with a driver and a passenger: the
/// simulation, and who sits in it.
fn dumper_driven_over_the_edge() -> (Sim, EntityId, EntityId) {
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
    (sim, driver, passenger)
}

/// The tick the dumper came to the floor at (stepping until it does), taking every event.
fn until_the_dumper_stops(sim: &mut Sim) -> u64 {
    let mut tick = 0_u64;
    while tick < 60 * 60 {
        sim.step(1);
        tick += 1;
        if sim
            .take_events()
            .into_iter()
            .any(|e| matches!(e.kind, EventKind::CameToFloor { target, .. } if target == DUMPER))
        {
            return tick;
        }
    }
    panic!("the dumper does not come to the floor within a minute");
}

/// Where `id` is, whether it is down, and where its body is.
fn say(sim: &Sim, what: &str, id: EntityId) {
    let entity = sim.world().entity(id);
    let at = entity.map(|e| e.position);
    let health = entity.and_then(|e| e.health()).map(|h| h.current);
    let body = sim.body(id);
    println!(
        "    {what}: at {at:?}, health {health:?}, grounded {:?}, seated {:?}, down {:?}, \
         body {:?}",
        body.map(|b| b.grounded),
        body.and_then(|b| b.seated),
        entity.is_some_and(|e| e.is_down()),
        sim.fallen(id).map(|f| (f.stage, f.rested, f.feet())),
    );
}

/// Measures every case by numbers: where each one goes, tick by tick. Printed; asserted
/// below.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn what_becomes_of_a_body_beyond_the_edge() {
    // 1. A character walked over the edge: the clamp keeps its centre in?
    let mut world = ground_at(0.0);
    let walker = a_man(&mut world, "walker", [EDGE_M - 3.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    println!("a character walked east over the edge:");
    say(&sim, "at the start", walker);
    sim.set_input(walker, common::walk(270.0)).unwrap();
    for n in 1..=3 {
        sim.step(60);
        say(&sim, &format!("after {n} s"), walker);
    }

    // 2. A character put beyond the edge, and one put under the ground.
    for (what, at) in [
        (
            "beyond the edge, at the level of the ground",
            [EDGE_M + 10.0, 0.0, 0.0],
        ),
        ("beyond the edge, 2 m up", [EDGE_M + 10.0, 2.0, 0.0]),
        (
            "beyond the edge, under the floor",
            [EDGE_M + 10.0, FALL_FLOOR_M - 2.0, 0.0],
        ),
        (
            "inside the square, 1,000 m under the ground",
            [0.0, FALL_FLOOR_M + 1.0, 0.0],
        ),
        ("inside the square, 2 m under the ground", [0.0, -2.0, 0.0]),
    ] {
        let mut world = ground_at(0.0);
        let put = a_man(&mut world, "put", at);
        let mut sim = Sim::new(world).unwrap();
        println!("a character put {what}: {at:?}");
        for n in 1..=4 {
            sim.step(1);
            say(&sim, &format!("tick {n}"), put);
        }
        sim.step(56);
        say(&sim, "after 1 s", put);
        sim.step(60 * 19);
        say(&sim, "after 20 s", put);
        println!("    problems: {:?}", sim.problems());
    }

    // 3. The people of the dumper driven over the edge.
    let (mut sim, driver, passenger) = dumper_driven_over_the_edge();
    println!("the dumper driven north over the edge with a driver and a passenger:");
    let stopped = until_the_dumper_stops(&mut sim);
    println!(
        "  the dumper came to the floor at tick {stopped}, at {:?}",
        common::pos(&sim, DUMPER)
    );
    say(&sim, "the driver", driver);
    say(&sim, "the passenger", passenger);
    for n in 1..=30 {
        sim.step(1);
        let events: Vec<String> = sim
            .take_events()
            .into_iter()
            .map(|e| format!("{:?}", e.kind))
            .collect();
        if n <= 4 || n % 10 == 0 || !events.is_empty() {
            println!("  tick +{n}:");
            say(&sim, "the driver", driver);
            say(&sim, "the passenger", passenger);
            if !events.is_empty() {
                println!("    events: {events:?}");
            }
        }
    }
    sim.step(60 * 10);
    println!("  10 s later:");
    say(&sim, "the driver", driver);
    say(&sim, "the passenger", passenger);
    println!("  problems: {:?}", sim.problems());

    // 4. A body that dies at the floor 3 cm from the rim: does it stay inside?
    let mut world = ground_at(0.0);
    let near = a_man(
        &mut world,
        "near the rim",
        [0.0, FALL_FLOOR_M + 0.5, -EDGE_M + 0.03],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(120);
    println!("a character put under the ground 3 cm from the north rim, then downed:");
    say(&sim, "after 2 s", near);
    down(&mut sim, near);
    for n in 1..=12 {
        sim.step(1);
        if n <= 3 || n % 3 == 0 {
            say(&sim, &format!("    {n} ticks after it went down"), near);
        }
    }
    sim.step(600);
    say(&sim, "    10 s after it went down", near);
    println!("    problems: {:?}", sim.problems());

    // 5. A crate on the terrain at −1,200 m and a character put under that terrain.
    let mut world = ground_at(-1200.0);
    let put = a_man(&mut world, "put", [3.0, -1202.0, 0.0]);
    let the_crate = a_crate(&mut world, "crate", [0.0, -1199.5, 0.0], 120.0);
    let mut sim = Sim::new(world).unwrap();
    println!("on a terrain at −1,200 m:");
    for n in 1..=3 {
        sim.step(1);
        say(
            &sim,
            &format!("    the one put 2 m under it, tick {n}"),
            put,
        );
    }
    sim.step(60 * 18);
    say(&sim, "    the one put 2 m under it, after 18 s", put);
    say(&sim, "    the crate", the_crate);
    println!("    problems: {:?}", sim.problems());
}

/// A character walked over the edge stays on the terrain: its centre is kept inside the
/// square (rule 8 of `Sim`'s docs), so it never falls.
#[test]
fn a_character_that_walks_over_the_edge_stays_on_the_terrain() {
    let mut world = ground_at(0.0);
    let walker = a_man(&mut world, "walker", [EDGE_M - 3.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    sim.set_input(walker, common::walk(270.0)).unwrap();
    sim.step(60 * 6);
    let at = common::pos(&sim, walker);
    println!("after 6 s walking east at the edge: {at:?}");
    assert!(
        (at[0] - EDGE_M).abs() < 1e-6,
        "{at:?}: its centre at the rim"
    );
    assert!(
        at[1].abs() < 1e-6,
        "{at:?}: on the ground, at the level of the terrain"
    );
    assert!(!sim.world().entity(walker).unwrap().is_down());
    assert!(sim.body(walker).unwrap().grounded);
}

/// A character put beyond the edge comes to the rim (the clamp), and lands on what is within
/// reach of it: the terrain where it is at its level or over it, the floor of the world where
/// it is under the ground. It is never put on the ground a kilometre over it.
#[test]
fn a_character_put_beyond_the_edge_lands_within_reach_or_on_the_floor() {
    // At the level of the ground: it stands at the rim.
    let mut world = ground_at(0.0);
    let put = a_man(&mut world, "put", [EDGE_M + 10.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    let at = common::pos(&sim, put);
    println!("put beyond the edge at the level of the ground: after 1 s at {at:?}");
    assert!(
        (at[0] - EDGE_M).abs() < 1e-6 && at[1].abs() < 1e-6,
        "{at:?}"
    );

    // Two metres up beyond the edge: it falls onto the rim, unharmed.
    let mut world = ground_at(0.0);
    let put = a_man(&mut world, "put", [EDGE_M + 10.0, 2.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(120);
    let at = common::pos(&sim, put);
    println!("put 2 m up beyond the edge: after 2 s at {at:?}");
    assert!(
        (at[0] - EDGE_M).abs() < 1e-6 && at[1].abs() < 1e-3,
        "{at:?}"
    );
    assert!(!sim.world().entity(put).unwrap().is_down(), "a fall of 2 m");

    // Under the floor beyond the edge, and under the ground inside the square: it lands on
    // the floor and stays there.
    for (what, at) in [
        (
            "beyond the edge, under the floor",
            [EDGE_M + 10.0, FALL_FLOOR_M - 2.0, 0.0],
        ),
        ("inside the square, 1 m under the ground", [0.0, -1.0, 0.0]),
    ] {
        let mut world = ground_at(0.0);
        let put = a_man(&mut world, "put", at);
        let mut sim = Sim::new(world).unwrap();
        sim.step(60 * 20);
        let now = common::pos(&sim, put);
        let down = sim.world().entity(put).unwrap().is_down();
        println!("put {what} at {at:?}: after 20 s at {now:?}, down {down}");
        assert!(
            (now[1] - FALL_FLOOR_M).abs() < 0.5,
            "{now:?}: on the floor of the world, not on the ground over it"
        );
        assert!(now[0].abs() <= EDGE_M + 1e-9, "{now:?}: inside the square");
        assert!(sim.body(put).unwrap().grounded || down, "{now:?}: at rest");
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
}

/// The people of a vehicle that goes over the edge land on the floor with the speed of the
/// fall, go down, and their bodies lie on the floor where they landed: never a kilometre up,
/// at the rim, as they did until 2026-12-28.
#[test]
fn the_people_of_a_vehicle_over_the_edge_lie_on_the_floor_where_they_landed() {
    let (mut sim, driver, passenger) = dumper_driven_over_the_edge();
    let stopped = until_the_dumper_stops(&mut sim);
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
    println!("the dumper stopped at tick {stopped}; its people landed {ticks} ticks later");
    assert_eq!(
        gone.len(),
        2,
        "the landing of a fall from a kilometre is deadly"
    );
    for (who, what) in people {
        let (_, speed_mps, at_the_landing) = *landed
            .iter()
            .find(|(id, _, _)| *id == who)
            .unwrap_or_else(|| panic!("{what}: the landing is said, as a fall"));
        println!(
            "  {what}: landed at {at_the_landing:?} with {speed_mps:.1} m/s; the dumper at {:?}",
            common::pos(&sim, DUMPER)
        );
        assert!(speed_mps > 100.0, "a fall of a kilometre: {speed_mps} m/s");
        assert!(
            at_the_landing[1] <= FALL_FLOOR_M + 0.01 && at_the_landing[1] >= FALL_FLOOR_M - 0.5,
            "{at_the_landing:?}: it lands on the floor of the world"
        );
    }
    // The bodies lie where they landed, on the floor, and rest there.
    sim.step(60 * 10);
    for (who, what) in people {
        let at = common::pos(&sim, who);
        let body = sim.fallen(who).expect("down: its body is the collapse's");
        println!(
            "  {what}: lies at {at:?}, {:?}, rested {}",
            body.stage, body.rested
        );
        assert_eq!(body.stage, FallStage::Resting);
        assert!(body.rested);
        assert!(
            at[1] <= FALL_FLOOR_M + 0.01 && at[1] >= FALL_FLOOR_M - 0.1,
            "{at:?}: lies on the floor, a kilometre under the rim"
        );
        assert!(
            at[2].abs() <= 200.0 + 1e-9,
            "{at:?}: inside the terrain square"
        );
        assert!(at.iter().all(|v| v.is_finite()));
        // Where their seats left them when the vehicle stopped: at the rim, side by side,
        // within a metre of the dumper's line (the dumper itself went 250 m on beyond the
        // edge before it stopped; a seated character's centre is kept inside the square).
        assert!(
            (-200.0..=-199.0).contains(&at[2]) && (at[0] - 31.0).abs() < 2.0,
            "{at:?}: at the north rim, on the dumper's line"
        );
        assert!(sim.body(who).unwrap().seated.is_none());
    }
    for _ in 0..120 {
        sim.step(1);
    }
    assert_eq!(sim.tick_work().physics.awake_bodies, 0);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// A terrain below the floor of the world is ground as any other: a character stands and
/// walks on it, a corpse lies on it, and a body that is under it falls to the floor under
/// that terrain (1,000 m under its ground, `Sim::floor_under`), not to −1,000 m, which is a
/// kilometre over it.
#[test]
fn a_terrain_below_the_floor_of_the_world_is_ground_as_any_other() {
    // A character on a flat terrain at −1,200 m stands on it and walks.
    let mut world = ground_at(-1200.0);
    let walker = a_man(&mut world, "walker", [0.0, -1200.0, 0.0]);
    let dead = a_man(&mut world, "dead", [5.0, -1200.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    println!(
        "on a terrain at −1,200 m: the walker at {:?}, the other at {:?}",
        common::pos(&sim, walker),
        common::pos(&sim, dead)
    );
    assert!((common::pos(&sim, walker)[1] + 1200.0).abs() < 1e-6);
    assert!(sim.body(walker).unwrap().grounded);
    sim.set_input(walker, common::walk(270.0)).unwrap();
    sim.step(60);
    let at = common::pos(&sim, walker);
    assert!(
        at[0] > 1.0 && (at[1] + 1200.0).abs() < 1e-6,
        "{at:?}: it walks on it"
    );

    // A corpse on it lies on it.
    down(&mut sim, dead);
    sim.step(60 * 15);
    let at = common::pos(&sim, dead);
    let body = sim.fallen(dead).unwrap();
    println!("a body down on it: at {at:?}, {:?}", body.stage);
    assert_eq!(body.stage, FallStage::Resting);
    assert!(
        at[1] <= -1200.0 + 0.01 && at[1] >= -1200.0 - 0.5,
        "{at:?}: lies on the terrain"
    );

    // A character put 2 m under that terrain falls to the floor under it, −2,200 m, and
    // stays there: not to −1,000 m, which is over the terrain.
    let mut world = ground_at(-1200.0);
    let put = a_man(&mut world, "put", [0.0, -1202.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60 * 20);
    let at = common::pos(&sim, put);
    let down = sim.world().entity(put).unwrap().is_down();
    println!("put 2 m under a terrain at −1,200 m: after 20 s at {at:?}, down {down}");
    assert!(
        at[1] <= -2200.0 + 0.01 && at[1] >= -2200.0 - 0.5,
        "{at:?}: on the floor under the terrain"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// A body at the floor under a water area stays at the floor: the water lies over the ground
/// a kilometre over it and is nothing to it. It is not lifted to the pond's surface.
#[test]
fn a_body_at_the_floor_under_water_stays_at_the_floor() {
    // A pond 2 m deep over the last 10 m before the north edge and 10 m beyond it, where
    // the dumper leaves the world: its people end under it, at the floor.
    let mut world = dumper_at_the_edge();
    let at = world.entity(DUMPER).map(|e| e.position).unwrap_or([0.0; 3]);
    let driver = a_man(&mut world, "driver", [at[0] - 0.65, at[1], at[2] + 0.7]);
    let passenger = a_man(&mut world, "passenger", [at[0] + 0.65, at[1], at[2] + 0.7]);
    world
        .add_entity(EntityDraft {
            name: "pond".into(),
            position: [at[0], 0.0, -200.0],
            components: vec![Component::Water(Water::new(
                2.0,
                vec![[-20.0, -10.0], [20.0, -10.0], [20.0, 10.0], [-20.0, 10.0]],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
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
    let stopped = until_the_dumper_stops(&mut sim);
    let dumper = common::pos(&sim, DUMPER);
    println!("the dumper came to the floor at tick {stopped}, at {dumper:?}");
    sim.step(60 * 20);
    for (who, what) in [(driver, "the driver"), (passenger, "the passenger")] {
        let at = common::pos(&sim, who);
        let body = sim.body(who).unwrap();
        println!(
            "  {what}: at {at:?}, down {}, swimming {}, body {:?}",
            sim.world().entity(who).unwrap().is_down(),
            body.swimming,
            sim.fallen(who).map(|f| (f.stage, f.rested)),
        );
        assert!(
            at[1] <= FALL_FLOOR_M + 0.01 && at[1] >= FALL_FLOOR_M - 0.1,
            "{at:?}: at the floor, not lifted to the pond's surface"
        );
        assert!(!body.swimming, "{at:?}: in no water");
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// A body that goes down at the floor of the world 3 cm from the rim stays inside the terrain
/// square, as a body on the ground does (`edge_fall.rs`): the walls below the ground hold it,
/// and it lies on the floor, not sunk into it.
#[test]
fn a_body_at_the_floor_near_the_rim_stays_inside_and_lies_on_the_floor() {
    for (what, at) in [
        ("3 cm from the north rim", [0.0, -EDGE_M + 0.03]),
        ("on the north rim", [0.0, -EDGE_M]),
        ("in the north-east corner", [EDGE_M - 0.03, -EDGE_M + 0.03]),
    ] {
        let mut world = ground_at(0.0);
        let near = a_man(
            &mut world,
            "near the rim",
            [at[0], FALL_FLOOR_M + 0.5, at[1]],
        );
        let mut sim = Sim::new(world).unwrap();
        sim.step(120);
        assert!((common::pos(&sim, near)[1] - FALL_FLOOR_M).abs() < 1e-9);
        down(&mut sim, near);
        let mut most_out = 0.0_f64;
        for _ in 0..60 * 15 {
            sim.step(1);
            let at = common::pos(&sim, near);
            most_out = most_out.max(-EDGE_M - at[2]);
        }
        let at = common::pos(&sim, near);
        let body = sim.fallen(near).unwrap();
        println!(
            "{what}: lies at {at:?}, {:?}, {} cm beyond the rim at the most",
            body.stage,
            100.0 * most_out
        );
        assert_eq!(body.stage, FallStage::Resting);
        assert!(most_out <= 1e-9, "{most_out}: its place beyond the rim");
        assert!(
            at[1] <= FALL_FLOOR_M + 0.01 && at[1] >= FALL_FLOOR_M - 0.1,
            "{at:?}: lies on the floor"
        );
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
}

/// The scenes where nobody leaves the terrain, each run for its ticks: its hash. The numbers
/// were read before the rule (624b5f4) and must not move.
#[test]
fn scenes_where_nobody_leaves_the_terrain_hash_as_before() {
    // A walker up a slope of 34 degrees (20 m over 30 m), 300 ticks.
    let mut world = hill(20.0, 30.0);
    let at = [-20.0, the_ground(&world, -20.0, 0.0), 0.0];
    let walker = a_man(&mut world, "walker", at);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    sim.set_input(walker, common::walk(270.0)).unwrap();
    sim.step(300);
    let hash = sim.state_hash();
    println!(
        "a walker up a slope: at {:?}, hash {hash:016x}",
        common::pos(&sim, walker)
    );
    let walker_on_a_slope = hash;

    // A death on the slope, 300 ticks: the swing reads the ground its head comes to.
    let mut world = hill(20.0, 30.0);
    let at = [-20.0, the_ground(&world, -20.0, 0.0), 0.0];
    let walker = a_man(&mut world, "walker", at);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    sim.set_input(walker, common::walk(270.0)).unwrap();
    sim.step(150);
    let on_the_slope = common::pos(&sim, walker);
    down(&mut sim, walker);
    sim.step(300);
    let hash = sim.state_hash();
    println!(
        "a death on a slope: down at {on_the_slope:?}, lies at {:?}, hash {hash:016x}",
        common::pos(&sim, walker)
    );
    let death_on_a_slope = hash;

    // A swimmer in a pond 2.5 m deep, 300 ticks.
    let mut world = common::flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "pond".into(),
            position: [7.0, 2.5, 0.0],
            components: vec![Component::Water(Water::new(
                0.0,
                vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let swimmer = world
        .add_entity(EntityDraft {
            name: "swimmer".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character {
                    swim: Some(Swim::on()),
                    ..Character::falling()
                }),
                Component::Health(common::health(100.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    sim.set_input(swimmer, common::walk(270.0)).unwrap();
    sim.step(300);
    let hash = sim.state_hash();
    println!(
        "a swimmer in a pond: at {:?}, swimming {}, hash {hash:016x}",
        common::pos(&sim, swimmer),
        sim.body(swimmer).unwrap().swimming
    );
    assert!(sim.body(swimmer).unwrap().swimming);
    let swimmer_in_a_pond = hash;

    // A raise under a standing character, 60 ticks: it rises with the ground.
    let mut world = common::flat_world(0.0);
    let stander = a_man(&mut world, "stander", [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    let mut next = sim.world().clone();
    next.terrain
        .as_mut()
        .unwrap()
        .edits
        .push(TerrainEdit::Raise {
            center: [0.0, 0.0],
            radius_m: 8.0,
            strength_m: 5.0,
            falloff: 0.5,
        });
    sim.replace_world(next).unwrap();
    sim.step(60);
    let hash = sim.state_hash();
    let at = common::pos(&sim, stander);
    println!("a raise under a standing character: at {at:?}, hash {hash:016x}");
    assert!(
        (at[1] - 5.0).abs() < 1e-3,
        "{at:?}: it rose with the ground"
    );
    assert_eq!(
        [walker_on_a_slope, death_on_a_slope, swimmer_in_a_pond, hash,],
        [
            WALKER_ON_A_SLOPE,
            DEATH_ON_A_SLOPE,
            SWIMMER_IN_A_POND,
            RAISE_UNDER_A_CHARACTER,
        ],
        "a scene where nobody leaves the terrain hashes otherwise"
    );
}

const WALKER_ON_A_SLOPE: u64 = 0xe26c_a586_94fe_9d14;
const DEATH_ON_A_SLOPE: u64 = 0x6553_cc1b_6636_c1bd;
const SWIMMER_IN_A_POND: u64 = 0xf5c7_8a06_4993_196e;
const RAISE_UNDER_A_CHARACTER: u64 = 0x7fb4_1ce3_3957_e09d;
