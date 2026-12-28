//! Who falls beyond the edge of the world lies on the floor where they fell
//! (`docs/design/physics.md`, *The edge of the world*). Until 2026-12-28 a character that came
//! to the floor of the world under the terrain (the people of a vehicle that stopped there,
//! a character put beyond the edge or under the ground) was put on the ground a kilometre
//! over it: the step landed a body that was under the ground on the ground above it (`y <=
//! ground`), and the fall's swing read the terrain's height under the sole however far above
//! its reach it was. The body was then drawn and kept at the rim, y = 0.
//!
//! These tests measure it (where a walker, a character put beyond the edge and the people of
//! the dumper go, tick by tick) and hold the rule: what is put under the ground comes up, as it
//! ever did (`y = 0` on a hill, a raise over a jumper); what falls past the ground falls on: a
//! ground is a ground for it only within reach of it, the step height upwards, as for walking,
//! so it lands on the floor of the world and its body lies there, inside the square; what is at
//! the floor stays there, in no water; a body that falls inside the terrain stays inside it
//! (`edge_fall.rs`); a character that stands on the ground rises with it, as ever
//! (`terrain_cmds.rs`, the crater); a fast fall into deep water lands on the surface; and the
//! scenes where nobody leaves the terrain hash as they did.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::{Portable, deg_to_rad, rad_to_deg};
use gamecraft_sim::collapse::FallStage;
use gamecraft_sim::{EventKind, FALL_FLOOR_M, Input, STEP_HEIGHT_M, Sim, VehicleInput};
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

    // 6. A corpse dropped from a kilometre into a pond 2.5 m deep: it enters with 140 m/s,
    //    dies on the surface, and its body is the collapse's from there.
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
            position: [7.0, 1002.5, 0.0],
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
    let mut lowest = f64::INFINITY;
    println!("a swimmer dropped from a kilometre into a pond 2.5 m deep:");
    for n in 1..=60 * 30 {
        sim.step(1);
        let at = common::pos(&sim, swimmer);
        if lowest > at[1] || n % 300 == 0 {
            println!(
                "    tick {n}: at {at:?}, body {:?}",
                sim.fallen(swimmer).map(|f| f.stage)
            );
        }
        lowest = lowest.min(at[1]);
        sim.take_events();
    }
    println!("    lowest {lowest:.3} m");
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

    // Under the floor beyond the edge: it is at the floor of the world, and lands there.
    let mut world = ground_at(0.0);
    let put = a_man(&mut world, "put", [EDGE_M + 10.0, FALL_FLOOR_M - 2.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let now = common::pos(&sim, put);
    println!("put beyond the edge, under the floor: after one tick at {now:?}");
    assert!(
        (now[1] - FALL_FLOOR_M).abs() < 1e-9,
        "{now:?}: on the floor of the world, not on the ground over it"
    );
    assert!(now[0].abs() <= EDGE_M + 1e-9, "{now:?}: inside the square");
    assert!(sim.body(put).unwrap().grounded, "{now:?}: at rest");
    sim.step(60 * 20);
    assert!((common::pos(&sim, put)[1] - FALL_FLOOR_M).abs() < 1e-9);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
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
/// walks on it, a corpse lies on it, one put under it at rest comes up on it, as in main,
/// and one put beyond its edge comes to its rim. The floor under such a terrain is 1,000 m
/// under its ground (`floor_of_the_world`): a character put under that floor comes up to it.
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

    // A character put 2 m under that terrain at rest comes up on it, as in main (not to
    // −1,000 m, which is over it, and not to the floor under it).
    let mut world = ground_at(-1200.0);
    let put = a_man(&mut world, "put", [0.0, -1202.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let at = common::pos(&sim, put);
    println!("put 2 m under a terrain at −1,200 m: after one tick at {at:?}");
    assert!(
        (at[1] + 1200.0).abs() < 1e-9,
        "{at:?}: on the terrain, as in main"
    );
    assert!(!sim.world().entity(put).unwrap().is_down());

    // Put beyond its edge: at the level of the ground it is at its rim, on the terrain; put
    // 3 m up beyond the edge it falls onto the rim.
    for (what, at) in [
        ("at the level of the ground", [0.0, -1200.0, -EDGE_M - 10.0]),
        ("3 m up", [0.0, -1197.0, -EDGE_M - 10.0]),
    ] {
        let mut world = ground_at(-1200.0);
        let put = a_man(&mut world, "put", at);
        let mut sim = Sim::new(world).unwrap();
        sim.step(120);
        let now = common::pos(&sim, put);
        println!("put {what} beyond the edge of a terrain at −1,200 m: at {now:?}");
        assert!(
            (now[1] + 1200.0).abs() < 1e-3 && (now[2] + EDGE_M).abs() < 1e-6,
            "{now:?}"
        );
        assert!(!sim.world().entity(put).unwrap().is_down(), "a fall of 3 m");
    }

    // Put under the floor of the world beyond its edge, at rest: it comes up to that floor,
    // −2,200 m, not to −1,000 m.
    let mut world = ground_at(-1200.0);
    let put = a_man(&mut world, "put", [0.0, -2202.0, -EDGE_M - 10.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let at = common::pos(&sim, put);
    println!("put 2 m under the floor beyond the edge: after one tick at {at:?}");
    assert!(
        (at[1] + 2200.0).abs() < 1e-9,
        "{at:?}: on the floor under the terrain"
    );
    assert!((at[2] + EDGE_M).abs() < 1e-6, "{at:?}: at the rim");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// What is put under the ground at rest comes up on it, unhurt, as in main: 1 m, 5 m and
/// 200 m under, and a raise of 5 m over a character in a jump. The hashes are main's (read
/// on 624b5f4) and do not move.
#[test]
fn what_is_put_under_the_ground_at_rest_comes_up_as_before() {
    let mut hashes: Vec<u64> = Vec::new();
    for (what, at) in [
        ("1 m under the ground", [0.0, -1.0, 0.0]),
        ("5 m under the ground", [0.0, -5.0, 0.0]),
        ("200 m under the ground", [0.0, -200.0, 0.0]),
    ] {
        let mut world = ground_at(0.0);
        let put = a_man(&mut world, "put", at);
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        let now = common::pos(&sim, put);
        let health = sim.world().entity(put).unwrap().health().unwrap().current;
        println!("put {what}: after one tick at {now:?}, health {health}");
        assert!(now[1].abs() < 1e-9, "{now:?}: on the ground, as in main");
        assert!((health - 100.0).abs() < 1e-9, "unhurt");
        assert!(sim.body(put).unwrap().grounded, "{now:?}: at rest on it");
        sim.step(60);
        let hash = sim.state_hash();
        println!("    after one more second: hash {hash:016x}");
        hashes.push(hash);
    }

    // A raise of 5 m over a character in a jump: it comes up on the new ground.
    let mut world = common::flat_world(0.0);
    let jumper = a_man(&mut world, "jumper", [-3.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    sim.set_input(
        jumper,
        Input {
            forward: 1.0,
            yaw_deg: 270.0,
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    sim.set_input(jumper, common::walk(270.0)).unwrap();
    sim.step(14);
    let in_the_air = common::pos(&sim, jumper);
    assert!(in_the_air[1] > 0.5, "{in_the_air:?}: in the air");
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
    sim.step(1);
    let now = common::pos(&sim, jumper);
    let health = sim
        .world()
        .entity(jumper)
        .unwrap()
        .health()
        .unwrap()
        .current;
    println!("a raise over a jumper at {in_the_air:?}: after one tick at {now:?}, health {health}");
    assert!(
        (now[1] - 5.0).abs() < 1e-6,
        "{now:?}: on the new ground, as in main"
    );
    assert!((health - 100.0).abs() < 1e-9, "unhurt");
    sim.step(60);
    let hash = sim.state_hash();
    println!("    after one more second: hash {hash:016x}");
    hashes.push(hash);
    assert_eq!(
        hashes,
        [
            PUT_1_M_UNDER,
            PUT_5_M_UNDER,
            PUT_200_M_UNDER,
            RAISE_OVER_A_JUMPER
        ],
        "the scenes hash as in main"
    );
}

const PUT_1_M_UNDER: u64 = 0x9c73_1048_076f_d939;
const PUT_5_M_UNDER: u64 = 0x9c73_1048_076f_d939;
const PUT_200_M_UNDER: u64 = 0x9c73_1048_076f_d939;
const RAISE_OVER_A_JUMPER: u64 = 0xa4d7_8b66_aa9d_f072;

/// Someone who gets out of the falling dumper at 20, 100 and 500 m down: `vehicle.exit`
/// refuses (no free ground within its reach: the floor is hundreds of metres down), and one
/// whose seat is gone stands where it was and falls the rest: it falls past the ground, lands
/// on the floor of the world with the speed of the fall, goes down, and its body lies on the
/// floor. At 3 m down it is not yet falling past the ground: it comes up on the rim, alive.
#[test]
fn someone_out_of_the_falling_dumper_falls_on_or_comes_up_by_its_speed() {
    for depth in [3.0, 20.0, 100.0, 500.0] {
        let (mut sim, _driver, passenger) = dumper_driven_over_the_edge();
        let mut ticks = 0_u64;
        while common::pos(&sim, DUMPER)[1] > -depth && ticks < 60 * 60 {
            sim.step(1);
            ticks += 1;
            sim.take_events();
        }
        let dumper = common::pos(&sim, DUMPER);
        let speed = -sim.body(passenger).unwrap().velocity[1];
        let exit = sim.exit(passenger);
        println!(
            "at {depth} m down (tick {ticks}, the dumper at {dumper:?}, falling at {speed:.1} m/s): vehicle.exit -> {exit:?}"
        );
        assert!(
            exit.is_err(),
            "no free ground within reach of the exit point"
        );
        // The seat is gone under it: it stands where it was.
        let mut next = sim.world().clone();
        let mut vehicle = next.entity(DUMPER).unwrap().vehicle().unwrap().clone();
        vehicle.seats.truncate(1);
        next.entity_mut(DUMPER)
            .unwrap()
            .set_component(Component::Vehicle(vehicle));
        sim.replace_world(next).unwrap();
        let mut landed: Option<(f64, f64, [f64; 3])> = None;
        let mut ticks = 0_u64;
        while landed.is_none() && ticks < 60 * 60 {
            sim.step(1);
            ticks += 1;
            for event in sim.take_events() {
                if let EventKind::Fall {
                    who,
                    speed_mps,
                    damage,
                } = event.kind
                    && who == passenger
                {
                    landed = Some((speed_mps, damage, common::pos(&sim, passenger)));
                }
            }
        }
        let down = sim.world().entity(passenger).unwrap().is_down();
        let health = sim
            .world()
            .entity(passenger)
            .unwrap()
            .health()
            .unwrap()
            .current;
        let landed = landed.expect("it lands");
        println!(
            "    out of its seat: landed {ticks} ticks later at {:?} with {:.1} m/s (damage {}), down {down}, health {health}",
            landed.2, landed.0, landed.1
        );
        sim.step(60 * 10);
        let at = common::pos(&sim, passenger);
        println!(
            "    ten seconds later at {at:?}, body {:?}",
            sim.fallen(passenger).map(|f| (f.stage, f.rested))
        );
        if depth < 5.1 {
            // Not yet falling past the ground (under FELL_PAST_MPS): it comes up on the rim.
            assert!(!down, "alive");
            assert!(
                health >= 50.0,
                "hurt by its fall of 3 m and no more: {health}"
            );
            assert!(
                at[1].abs() < 1e-6 && (at[2] + 200.0).abs() < 1e-6,
                "{at:?}: on the rim"
            );
        } else {
            assert!(down, "the landing on the floor is deadly");
            assert!(landed.1 >= 100.0);
            assert!(
                landed.2[1] <= FALL_FLOOR_M + 0.01 && landed.2[1] >= FALL_FLOOR_M - 0.1,
                "{:?}: on the floor of the world",
                landed.2
            );
            assert!(
                at[1] <= FALL_FLOOR_M + 0.01 && at[1] >= FALL_FLOOR_M - 0.1,
                "{at:?}: its body lies on the floor"
            );
        }
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
}

/// A body that comes down more than a step under the bed in one tick is not taken for a body
/// under the ground (`beneath` is asked with the feet the body had and the feet it has): the
/// water it fell into is what it meets. A swimmer dropped from 2 km enters with 198 m/s, 3.3 m
/// a tick, 1.3 m under the bed at the end of the tick: it is taken at the surface, where the
/// entry kills it, and its body floats back to the surface; it is not taken at the bed. Such
/// an entry is always deadly (over 171 m/s is needed, and 30.5 m/s kills), and a corpse
/// floats back from wherever it was let go, so the bed is never where it ends. A swimmer with
/// health to spare, dropped from 45 m, enters with 29.8 m/s, half a metre a tick: hurt, alive,
/// and it floats as a living swimmer does, its feet 1.5 m under the surface, never lower.
/// Several heights, so that every phase of the fall is met.
#[test]
fn a_fast_fall_into_deep_water_lands_on_the_surface() {
    let pond = |drop: f64, health: f64| {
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
        let mut health_of = common::health(health);
        health_of.max = health;
        let swimmer = world
            .add_entity(EntityDraft {
                name: "swimmer".into(),
                position: [7.0, 2.5 + drop, 0.0],
                components: vec![
                    Component::Character(Character {
                        swim: Some(Swim::on()),
                        ..Character::falling()
                    }),
                    Component::Health(health_of),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        (Sim::new(world).unwrap(), swimmer)
    };
    // Every tick of half a minute: a swimmer over deep water is `swimming` from its first
    // tick in the air (the surface is its ground), so the flag ends nothing.
    for drop in [2000.0, 2000.5, 2001.0, 2001.5, 2002.0, 2002.5, 2003.0] {
        let (mut sim, swimmer) = pond(drop, 100.0);
        let mut entered = None;
        let mut lowest = f64::INFINITY;
        let mut rest_on_the_bed = false;
        for _ in 0..60 * 30 {
            sim.step(1);
            lowest = lowest.min(common::pos(&sim, swimmer)[1]);
            rest_on_the_bed |= sim.fallen(swimmer).is_some_and(|f| {
                f.stage == FallStage::Resting && common::pos(&sim, swimmer)[1] < 1.0
            });
            for event in sim.take_events() {
                if let EventKind::Fall {
                    who,
                    speed_mps,
                    damage,
                } = event.kind
                    && who == swimmer
                {
                    entered = Some((speed_mps, damage));
                }
            }
        }
        let at = common::pos(&sim, swimmer);
        let down = sim.world().entity(swimmer).unwrap().is_down();
        let body = sim.fallen(swimmer).map(|f| f.stage);
        let entered = entered.expect("it enters");
        println!(
            "  drop of {drop} m: enters with {:.1} m/s (damage {}), lowest {lowest:.3} m, after 30 s at {at:?}, down {down}, body {body:?}",
            entered.0, entered.1
        );
        assert!(down && entered.1 >= 100.0, "an entry at 198 m/s is deadly");
        assert_eq!(body, Some(FallStage::Floating));
        assert!(
            (at[1] - 2.2).abs() < 1e-6,
            "{at:?}: its body floats at the surface"
        );
        assert!(!rest_on_the_bed, "its body rested on the bed");
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
    for drop in [45.0, 45.1, 45.2, 45.3, 45.4, 45.5, 45.6] {
        let (mut sim, swimmer) = pond(drop, 1000.0);
        let mut lowest = f64::INFINITY;
        let mut entered = None;
        for _ in 0..60 * 30 {
            sim.step(1);
            lowest = lowest.min(common::pos(&sim, swimmer)[1]);
            for event in sim.take_events() {
                if let EventKind::Fall {
                    who,
                    speed_mps,
                    damage,
                } = event.kind
                    && who == swimmer
                {
                    entered = Some((speed_mps, damage));
                }
            }
        }
        let at = common::pos(&sim, swimmer);
        let down = sim.world().entity(swimmer).unwrap().is_down();
        let health = sim
            .world()
            .entity(swimmer)
            .unwrap()
            .health()
            .unwrap()
            .current;
        let swimming = sim.body(swimmer).unwrap().swimming;
        let entered = entered.expect("it enters");
        println!(
            "  drop of {drop} m with health to spare: enters with {:.1} m/s (damage {}), lowest {lowest:.3} m, after 30 s at {at:?}, down {down}, health {health}, swimming {swimming}",
            entered.0, entered.1
        );
        assert!(!down, "alive: the entry takes {:.0}", entered.1);
        assert!(swimming, "it swims");
        assert!(
            lowest >= 1.0 - 1e-6,
            "lowest {lowest:.3}: under the level it floats at"
        );
        assert!((at[1] - 1.0).abs() < 1e-6, "{at:?}: it floats, head out");
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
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

/// Land 256 m across, cells of 2 m, flat at 0 west of x = 0: to the east a plane at `deg`,
/// or a vertical step of 20 m (one cell: 84 degrees).
fn bank(deg: Option<f64>) -> World {
    let mut world = World::new("bank", 7);
    let nodes = 129_u32;
    let mut heights = Vec::with_capacity((nodes * nodes) as usize);
    for _ in 0..nodes {
        for c in 0..nodes {
            let x = -128.0 + 2.0 * c as f64;
            let h = match deg {
                Some(deg) => x.max(0.0) * deg_to_rad(deg).ptan(),
                None if x > 0.0 => 20.0,
                None => 0.0,
            };
            heights.push(h);
        }
    }
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Grid {
            cols: nodes,
            rows: nodes,
            heights: heights.into(),
        },
        ..Terrain::default()
    });
    world
}

/// A character thrown sideways at 20 m/s that falls into a steep bank lands on the surface
/// and takes the fall's damage there, as in main: it is not taken, at the bank, for a body
/// that fell past the ground (review 2: it fell through the hill). Whether it is beneath the
/// ground is asked once, at the start of the tick, where the body was. Falls at 12 and at
/// 40 m/s (73 and 245 ticks of fall) into planes of 50, 60 and 80 degrees and into a step of
/// 20 m, from every phase of the last 0.6 m above the bank (30 starts each): each lands on
/// the bank within the tick, on its surface (a standing body's circle rests on a slope with
/// its centre up to a body's width above the surface at that centre, as in main); the one at
/// 12 m/s lives (health to spare) and stands on the bank, the one at 40 m/s dies there, as
/// any fall of 16 m/s and more does, and its body settles on the bank (down a plane of 80
/// degrees it slides to the foot); the eight group hashes are main's. With the question
/// asked again after the move, the fast ones went into the hill and down to the floor.
#[test]
fn a_fast_fall_into_a_steep_bank_lands_on_the_surface_as_before() {
    const ARRIVAL_X: f64 = 1.0;
    let mut groups: Vec<u64> = Vec::new();
    for (fall_ticks, speed) in [(73_u64, "12 m/s"), (245, "40 m/s")] {
        let n = fall_ticks as f64;
        let (g, dt) = (9.81 / 60.0, 1.0 / 60.0);
        let dropped = g * dt * n * (n + 1.0) / 2.0;
        let travelled = 20.0 * dt * n;
        for deg in [Some(50.0), Some(60.0), Some(80.0), None] {
            let name = deg.map_or_else(|| "a step of 20 m".to_string(), |d| format!("{d} degrees"));
            let mut group = 0x1234_5678_9abc_def0_u64;
            for phase in 0..30 {
                let over = 0.02 * phase as f64;
                let mut world = bank(deg);
                let ground = world
                    .terrain
                    .as_ref()
                    .unwrap()
                    .build()
                    .unwrap()
                    .height_at(ARRIVAL_X, 0.0)
                    .unwrap();
                let mut health = common::health(1000.0);
                health.max = 1000.0;
                let who = world
                    .add_entity(EntityDraft {
                        name: "thrown".into(),
                        position: [ARRIVAL_X - travelled, ground + over + dropped, 0.0],
                        components: vec![
                            Component::Character(Character {
                                run_speed_mps: 20.0,
                                ..Character::falling()
                            }),
                            Component::Health(health),
                        ],
                        ..EntityDraft::default()
                    })
                    .unwrap();
                let mut sim = Sim::new(world).unwrap();
                sim.set_input(
                    who,
                    Input {
                        forward: 1.0,
                        yaw_deg: 270.0,
                        run: true,
                        ..Input::default()
                    },
                )
                .unwrap();
                let field = sim.world().terrain.as_ref().unwrap().build().unwrap();
                let mut landing = None;
                for tick in 1..=fall_ticks + 90 {
                    sim.step(1);
                    let at = common::pos(&sim, who);
                    if landing.is_none() {
                        for event in sim.take_events() {
                            if let EventKind::Fall {
                                who: w, speed_mps, ..
                            } = event.kind
                                && w == who
                            {
                                landing = Some((tick, speed_mps, at));
                            }
                        }
                    }
                }
                let at = common::pos(&sim, who);
                let alive = !sim.world().entity(who).unwrap().is_down();
                let grounded = sim.body(who).unwrap().grounded;
                let landed = landing.expect("it lands");
                let surface = field.height_at(landed.2[0], 0.0).unwrap();
                println!(
                    "  into {name} at {speed}, {over:.2} over the bank: lands at tick {} with \
                     {:.1} m/s at {:?}, 90 ticks later at {at:?}, alive {alive}, grounded {grounded}",
                    landed.0, landed.1, landed.2
                );
                assert!(
                    landed.2[0] > 0.0 && landed.2[0] < 3.0,
                    "{:?}: it lands on the bank",
                    landed.2
                );
                assert!(
                    landed.2[1] >= surface - 0.5 && landed.2[1] <= surface + 5.0,
                    "{:?}: on the bank's surface {surface}, within the tick",
                    landed.2
                );
                // 90 ticks on: on the surface where it is (a corpse slides down a plane of
                // 80 degrees to the foot of the bank, on main as here), never in the hill.
                let surface_now = field.height_at(at[0], at[2]).unwrap();
                assert!(
                    at[1] >= surface_now - 1.0 && at[1] <= surface_now + 5.0,
                    "{at:?}: on the surface, the ground {surface_now}"
                );
                if fall_ticks == 73 {
                    assert!(
                        alive && grounded,
                        "{at:?}: health to spare, it lives and stands"
                    );
                } else {
                    let body = sim.fallen(who).unwrap();
                    assert!(
                        !alive && matches!(body.stage, FallStage::Settling | FallStage::Resting),
                        "{at:?}: dead on the bank, its body settles there, {:?}",
                        body.stage
                    );
                }
                group = (group ^ sim.state_hash())
                    .rotate_left(17)
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15);
            }
            println!("  into {name} at {speed}: group hash {group:016x}");
            groups.push(group);
        }
    }
    assert_eq!(
        groups,
        [
            BANK_50_AT_12,
            BANK_60_AT_12,
            BANK_80_AT_12,
            STEP_AT_12,
            BANK_50_AT_40,
            BANK_60_AT_40,
            BANK_80_AT_40,
            STEP_AT_40
        ],
        "the eight groups hash as in main"
    );
}

const BANK_50_AT_12: u64 = 0xd915_0a91_0532_6455;
const BANK_60_AT_12: u64 = 0xfa25_8d0d_5aea_0b06;
const BANK_80_AT_12: u64 = 0xcbbc_2934_2895_85fe;
const STEP_AT_12: u64 = 0x8939_b78b_09ee_886e;
const BANK_50_AT_40: u64 = 0xfc9b_d583_38e0_0dc4;
const BANK_60_AT_40: u64 = 0x0b8c_7bd8_736d_2581;
const BANK_80_AT_40: u64 = 0xa414_004c_000b_857a;
const STEP_AT_40: u64 = 0x65a8_a458_4196_a934;

/// A small seeded generator for the sweep: the numbers only need to be the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }
}

/// Two thousand seeded falls over rough land: a speed aside (0 to 12 m/s), a way, a place
/// chosen for the slope of the ground there (up to 50 degrees and more), and a height (1 to
/// 60 m). None may end under the ground: in the hill, falling, or at the floor of the world
/// (a standing body on a steep slope has its centre under the surface there, as its circle
/// rests on the slope: three of the two thousand on main, grounded, half a metre under).
/// Each group of two hundred hashes as main does (the numbers were read on main, not its
/// code). Whether a body is beneath the ground is asked at the start of the tick only, so a
/// fall that comes down fast into a steep place lands on the surface as in main; with the
/// question asked again after the move, five more of the two thousand went into the hill.
#[test]
fn two_thousand_seeded_falls_over_rough_land_end_on_the_ground_and_hash_as_main() {
    let field = common::noise_world(2026_1228, 80.0, 30.0)
        .terrain
        .unwrap()
        .build()
        .unwrap();
    let slope_at = |x: f64, z: f64| -> f64 {
        let (dx, dz) = (
            (field.height_at(x + 2.0, z).unwrap() - field.height_at(x - 2.0, z).unwrap()) / 4.0,
            (field.height_at(x, z + 2.0).unwrap() - field.height_at(x, z - 2.0).unwrap()) / 4.0,
        );
        rad_to_deg((dx * dx + dz * dz).sqrt().patan())
    };
    let mut rng = Rng(0x5eed_1228);
    let mut groups = [0x8f3a_1c2d_4e5f_6071_u64; 10];
    let mut under: Vec<(usize, [f64; 3], f64, bool)> = Vec::new();
    let (mut steepest, mut fastest) = (0.0_f64, 0.0_f64);
    for fall in 0..2000 {
        let wanted = rng.between(0.0, 50.0);
        let (x, z, slope) = (0..60)
            .map(|_| {
                let x = rng.between(-90.0, 90.0);
                let z = rng.between(-90.0, 90.0);
                (x, z, slope_at(x, z))
            })
            .find(|(_, _, slope)| *slope >= wanted)
            .unwrap_or((0.0, 0.0, slope_at(0.0, 0.0)));
        steepest = steepest.max(slope);
        let (speed, yaw, height) = (
            rng.between(0.0, 12.0),
            rng.between(0.0, 360.0),
            rng.between(1.0, 60.0),
        );
        fastest = fastest.max(speed);
        let mut world = common::noise_world(2026_1228, 80.0, 30.0);
        let who = world
            .add_entity(EntityDraft {
                name: "faller".into(),
                position: [x, field.height_at(x, z).unwrap() + height, z],
                components: vec![
                    Component::Character(Character {
                        run_speed_mps: speed,
                        ..Character::falling()
                    }),
                    Component::Health(common::health(100.0)),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(
            who,
            Input {
                forward: 1.0,
                yaw_deg: yaw,
                run: true,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(240);
        let at = common::pos(&sim, who);
        let ground = field.height_at(at[0], at[2]).unwrap_or(f64::NAN);
        let grounded = sim.body(who).unwrap().grounded;
        let in_the_hill = at[1] < ground - STEP_HEIGHT_M - 1e-6 && !grounded;
        if in_the_hill || at[1] < ground - 5.0 || at[1] <= FALL_FLOOR_M + 0.01 {
            under.push((fall, at, ground, grounded));
        }
        groups[fall / 200] = (groups[fall / 200] ^ sim.state_hash())
            .rotate_left(17)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    println!(
        "  the steepest place fallen on {steepest:.1} degrees, the fastest aside {fastest:.1} m/s; \
         under the ground at the end: {} of 2,000",
        under.len()
    );
    for u in under.iter().take(10) {
        println!(
            "    fall {} at {:?}, the ground {}, grounded {}",
            u.0, u.1, u.2, u.3
        );
    }
    for (i, g) in groups.iter().enumerate() {
        println!("  group {}: {g:016x}", i + 1);
    }
    assert!(
        under.is_empty(),
        "{} falls ended under the ground",
        under.len()
    );
    assert_eq!(
        groups,
        [
            SWEEP_1, SWEEP_2, SWEEP_3, SWEEP_4, SWEEP_5, SWEEP_6, SWEEP_7, SWEEP_8, SWEEP_9,
            SWEEP_10
        ],
        "the ten groups hash as in main"
    );
}

const SWEEP_1: u64 = 0xa070_9425_5775_f84c;
const SWEEP_2: u64 = 0xa10e_e128_2764_39be;
const SWEEP_3: u64 = 0x67ee_831d_6e8f_3996;
const SWEEP_4: u64 = 0x989c_ad33_ec4a_ca6e;
const SWEEP_5: u64 = 0xeeda_5677_397c_b239;
const SWEEP_6: u64 = 0x61ed_cb41_7016_21d8;
const SWEEP_7: u64 = 0xaa31_401c_bef0_352b;
const SWEEP_8: u64 = 0x4b06_0279_7d39_b7e6;
const SWEEP_9: u64 = 0x2b45_aad3_0e9b_0370;
const SWEEP_10: u64 = 0x46f7_a69b_64af_3838;

/// A character that stands on a terrain within 5 m over the floor of the world (ground at
/// −996 m) rises with the ground when it is raised under it, as one anywhere else does: the
/// 5 m count for one in the air only (review 2). The scene hashes as in main.
#[test]
fn a_character_standing_within_5_m_over_the_floor_rises_with_the_ground_raised_under_it() {
    let mut world = ground_at(-996.0);
    let who = a_man(&mut world, "standing", [0.0, -996.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    assert!((common::pos(&sim, who)[1] + 996.0).abs() < 1e-9);
    let mut next = sim.world().clone();
    next.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: -986.0 },
        ..Terrain::default()
    });
    sim.replace_world(next).unwrap();
    sim.step(1);
    let at = common::pos(&sim, who);
    let health = sim.world().entity(who).unwrap().health().unwrap().current;
    println!(
        "  standing at −996, the ground raised to −986: after one tick at {at:?}, health {health}"
    );
    assert!(
        (at[1] + 986.0).abs() < 1e-9 && (health - 100.0).abs() < 1e-9,
        "{at:?}: it rose with the ground, unhurt"
    );
    assert!(sim.body(who).unwrap().grounded);
    sim.step(60);
    let hash = sim.state_hash();
    println!("  after one more second: hash {hash:016x}");
    assert_eq!(hash, RAISED_NEAR_THE_FLOOR, "the scene hashes as in main");
}

const RAISED_NEAR_THE_FLOOR: u64 = 0x5f6d_69ef_9b04_1db4;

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
