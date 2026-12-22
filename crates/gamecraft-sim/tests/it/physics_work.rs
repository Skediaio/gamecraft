//! The work of a tick, counted (AGENTS.md rule 18, `docs/design/physics.md`, *Performance and
//! limits*): the physics' step of a tick reports the bodies it left awake and asleep, the
//! contact pairs it holds and those that touch, the joints it solved and the wheel casts it
//! made; the counts are the same in two runs that agree, as the hash is; the awake are the
//! bodies that do not sleep; a world holds at most so many bodies, joints and vehicles, and
//! one more is refused naming the entity and the limit; and the budget of 1,000 awake boxes is
//! printed by every run (a number for the report) and held to the count, while wall-clock is
//! asserted only by a release build (`--ignored`), since a debug build of the solver is
//! several times slower and a shared build server's clock is nobody's.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::flat_world;
use gamecraft_sim::physics::Work;
use gamecraft_sim::{Sim, TICK_HZ, TickWork, VehicleInput};
use gamecraft_world::joint::{Joint, JointKind, Revolute};
use gamecraft_world::limits::{MAX_PHYSICS_JOINTS, MAX_RIGID_BODIES, MAX_VEHICLES};
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Shape, ShapeKind, Vehicle, Wheel, World,
};
use std::time::Instant;

const GROUND: f64 = 0.0;
/// The budget's pile: 1,000 boxes, ten by ten by ten.
const PILE: usize = 1_000;
const SIDE: usize = 10;
/// A box of the pile: 0.6 m, so the lattice of 1 m leaves 0.4 m between two.
const BOX: [f64; 3] = [0.6; 3];
/// The pile is played for ten seconds: long enough to land, settle and sleep.
const PILE_TICKS: u64 = 10 * TICK_HZ as u64;
/// Most contact pairs a tick of the pile holds: a box touches its six neighbours in the
/// lattice and the ground, so three a box, with room for the jostle of the landing. The walk
/// over every pair of the pile would hold half a million.
const MAX_PAIRS: u64 = 4_000;
/// The budget (`docs/design/physics.md`, step 9): 1,000 awake boxes at 60 ticks a second, so
/// a tick of them has 16.7 ms.
const BUDGET_MS_PER_TICK: f64 = 1_000.0 / TICK_HZ as f64;

/// A box with a `body` component, its base at `position`: its mass is its volume's at the
/// default density (108 kg for the pile's).
fn box_body(world: &mut World, name: &str, size: [f64; 3], position: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size,
                    ..Shape::default()
                }),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The pile: 1,000 boxes in a lattice of ten by ten by ten, a metre apart, the lowest layer
/// half a metre over flat ground, on the world's seed nothing depends on.
fn pile_world() -> World {
    let mut world = flat_world(GROUND);
    let mut n = 0;
    for layer in 0..SIDE {
        for row in 0..SIDE {
            for col in 0..SIDE {
                let x = col as f64 - (SIDE as f64 - 1.0) * 0.5;
                let z = row as f64 - (SIDE as f64 - 1.0) * 0.5;
                let y = GROUND + 0.5 + layer as f64;
                box_body(&mut world, &format!("Box {n}"), BOX, [x, y, z]);
                n += 1;
            }
        }
    }
    world.validate().unwrap();
    world
}

/// The bodies of the simulation that do not sleep, and those that do, by a walk over every
/// dynamic body: what the counts of the step are checked against.
fn sleeping_by_a_walk(sim: &Sim) -> (u64, u64) {
    let (mut awake, mut asleep) = (0u64, 0u64);
    for id in sim.physics().dynamic_ids() {
        if sim.physics().is_sleeping(id).unwrap() {
            asleep += 1;
        } else {
            awake += 1;
        }
    }
    (awake, asleep)
}

/// The pile played once, its work written down tick by tick and timed: what two runs compare.
fn play_pile(sim: &mut Sim) -> Vec<TickWork> {
    let mut work = Vec::with_capacity(PILE_TICKS as usize);
    let mut start = Instant::now();
    for tick in 1..=PILE_TICKS {
        sim.step(1);
        work.push(sim.tick_work());
        if tick % u64::from(TICK_HZ) == 0 {
            let now = Instant::now();
            let (awake, asleep) = sleeping_by_a_walk(sim);
            let last = work.last().copied().unwrap();
            println!(
                "pile, tick {tick}: {} awake, {} asleep, {} contact pairs ({} touching); \
                 {:.3} ms a tick over the last second (a walk says {awake} awake, {asleep} \
                 asleep)",
                last.physics.awake_bodies,
                last.physics.sleeping_bodies,
                last.physics.contact_pairs,
                last.physics.touching_pairs,
                now.duration_since(start).as_secs_f64() * 1_000.0 / TICK_HZ as f64,
            );
            start = now;
        }
    }
    work
}

#[test]
fn a_pile_of_a_thousand_boxes_is_counted_the_same_way_in_two_runs() {
    let mut first = Sim::new(pile_world()).unwrap();
    // Nothing stepped: no work.
    assert_eq!(first.tick_work(), TickWork::ZERO);
    assert_eq!(first.physics_work(), Work::ZERO);
    let work = play_pile(&mut first);
    // Reading the hash and the state changes no count.
    let summed_before = first.physics_work();
    let hash = first.state_hash();
    assert_eq!(first.physics_work(), summed_before);
    let mut summed = Work::ZERO;
    let mut most_pairs = 0;
    for (tick, tick_work) in work.iter().enumerate() {
        let physics = tick_work.physics;
        let tick = tick as u64 + 1;
        // Every box is one or the other, awake or asleep, whatever the tick.
        assert_eq!(
            physics.awake_bodies + physics.sleeping_bodies,
            PILE as u64,
            "tick {tick}"
        );
        // Nothing sleeps before half a second under the library's thresholds, and the pile
        // is in the air for the first ticks: every box is stepped awake.
        if tick <= 30 {
            assert_eq!(physics.awake_bodies, PILE as u64, "tick {tick}");
        }
        assert_eq!((physics.joints, physics.wheel_casts), (0, 0), "tick {tick}");
        assert!(
            physics.touching_pairs <= physics.contact_pairs,
            "tick {tick}"
        );
        assert!(
            physics.contact_pairs <= MAX_PAIRS,
            "tick {tick}: {} contact pairs",
            physics.contact_pairs
        );
        most_pairs = most_pairs.max(physics.contact_pairs);
        summed = summed.plus(physics);
    }
    // The run's work is the sum of its ticks'.
    assert_eq!(first.physics_work(), summed);
    assert_eq!(summed, summed_before);
    println!(
        "pile: {} contact pairs at most in a tick; over {} ticks {} awake body-steps and {} \
         asleep ({:.1} % of the pile awake on average)",
        most_pairs,
        PILE_TICKS,
        summed.awake_bodies,
        summed.sleeping_bodies,
        100.0 * summed.awake_bodies as f64 / (PILE_TICKS * PILE as u64) as f64
    );
    // The pile lands, settles and goes to sleep: by the end no box is awake, and it found
    // the ground (a pair a box at least, once it rests).
    let last = work.last().copied().unwrap().physics;
    assert_eq!(last.awake_bodies, 0, "the pile sleeps: {last:?}");
    assert_eq!(last.sleeping_bodies, PILE as u64);
    assert!(
        last.contact_pairs >= PILE as u64,
        "{} pairs at rest",
        last.contact_pairs
    );
    // A second run: the same work at every tick and the same hash at the end.
    let mut second = Sim::new(pile_world()).unwrap();
    let again = play_pile(&mut second);
    assert_eq!(work, again, "the work of every tick");
    assert_eq!(second.state_hash(), hash);
    assert_eq!(second.physics_work(), summed);
}

#[test]
fn a_joint_and_the_casts_of_a_vehicles_wheels_are_counted() {
    // A door on a hinge to the world and a car of four wheels, on flat ground.
    let mut world = flat_world(GROUND);
    let door = world
        .add_entity(EntityDraft {
            name: "Door".into(),
            position: [40.5, 0.02, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0, 2.0, 0.04],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(20.0)),
                Component::Joint(Joint {
                    anchor: [-0.5, 0.0, 0.0],
                    ..Joint::to_world(JointKind::Revolute(Revolute {
                        axis: [0.0, 1.0, 0.0],
                        limits_deg: None,
                        motor: None,
                        actuator: None,
                    }))
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..Wheel::at([x, 0.0, z])
    };
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1_200.0)),
                Component::Vehicle(Vehicle::on(vec![
                    wheel(-0.8, -1.3),
                    wheel(0.8, -1.3),
                    wheel(-0.8, 1.3),
                    wheel(0.8, 1.3),
                ])),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.tick_work(), TickWork::ZERO);
    sim.step(1);
    // Two bodies: the door, held by its hinge, and the car on its wheels. A joint and four
    // casts, one a wheel.
    let physics = sim.tick_work().physics;
    assert_eq!(physics.joints, 1, "{physics:?}");
    assert_eq!(physics.wheel_casts, 4, "{physics:?}");
    assert_eq!(
        physics.awake_bodies + physics.sleeping_bodies,
        2,
        "{physics:?}"
    );
    // A foot on the brake: a car that is asked something is kept awake on its wheels (one
    // left alone rests and sleeps, and casts nothing: `body_sleep`).
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(120);
    let physics = sim.tick_work().physics;
    assert_eq!((physics.joints, physics.wheel_casts), (1, 4), "{physics:?}");
    // The car is kept awake on its wheels; the door, hanging still from its hinge, went to
    // sleep: the step left it alone.
    assert_eq!(
        (physics.awake_bodies, physics.sleeping_bodies),
        (1, 1),
        "{physics:?}"
    );
    assert!(!sim.rigid_body(car).unwrap().sleeping);
    assert!(sim.rigid_body(door).unwrap().sleeping);
    assert_eq!(sim.physics_work().wheel_casts, 121 * 4);
    assert_eq!(sim.physics_work().joints, 121);
    assert!(sim.joint(door).is_ok() && sim.vehicle(car).is_ok());
}

/// A world with `bodies` bodies spread on a grid a metre apart, the first `jointed` of them
/// hinged to the world, and the first `wheeled` of them a vehicle of one wheel.
fn world_of(bodies: usize, jointed: usize, wheeled: usize) -> World {
    let mut world = flat_world(GROUND);
    for n in 0..bodies {
        let side = (bodies as f64).sqrt().ceil() as usize;
        let (x, z) = (n % side, n / side);
        let mut components = vec![
            Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [0.5; 3],
                ..Shape::default()
            }),
            Component::Body(Body::default()),
        ];
        if n < jointed {
            components.push(Component::Joint(Joint::to_world(JointKind::Fixed(
                gamecraft_world::joint::Fixed::default(),
            ))));
        }
        if n < wheeled {
            components.push(Component::Vehicle(Vehicle::on(vec![Wheel::at([
                0.0, 0.0, 0.0,
            ])])));
        }
        world
            .add_entity(EntityDraft {
                name: format!("Box {n}"),
                position: [x as f64, GROUND, z as f64],
                components,
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

#[test]
fn a_world_holds_at_most_so_many_bodies_joints_and_vehicles() {
    let limit = format!("at most {MAX_RIGID_BODIES}");
    // At the cap the world is valid; one body more is refused, naming the entity whose body
    // tipped it and the limit.
    let at_cap = world_of(MAX_RIGID_BODIES, 0, 0);
    at_cap.validate().unwrap();
    let mut over = at_cap.clone();
    let one = box_body(&mut over, "One more", [0.5; 3], [500.0, GROUND, 500.0]);
    // A whole validation names the count and the limit: it cannot know which body came last.
    let said = over.validate().unwrap_err().to_string();
    assert!(
        said.starts_with(&format!(
            "bodies is a count of {}; a world holds {limit}",
            MAX_RIGID_BODIES + 1
        )),
        "{said}"
    );
    // The same world read as a document.
    let json = over.to_json_unchecked().unwrap();
    let read = World::from_json(&json).unwrap_err().to_string();
    assert_eq!(read, said, "{read}");
    // A change of the valid world: the entity whose body tipped the count is named, with the
    // limit.
    let change = format!(
        "entity {one}: body is one more than the world may hold ({} with it); a world holds \
         at most {MAX_RIGID_BODIES} rigid bodies (entities with a `body` component); give at \
         most {MAX_RIGID_BODIES}",
        MAX_RIGID_BODIES + 1
    );
    assert_eq!(
        over.validate_change(&at_cap).unwrap_err().to_string(),
        change
    );
    // A change that adds no body, joint or vehicle is not refused for the count: taking one
    // off brings the world back under the cap.
    over.entity_mut(one).unwrap().remove_component("body");
    over.validate_change(&at_cap).unwrap();
    over.validate().unwrap();

    // Joints: each on a body of its own, hinged to the world.
    let at_cap = world_of(MAX_PHYSICS_JOINTS, MAX_PHYSICS_JOINTS, 0);
    at_cap.validate().unwrap();
    let mut over = at_cap.clone();
    let one = over
        .add_entity(EntityDraft {
            name: "Hinged".into(),
            position: [500.0, GROUND, 500.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.5; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::default()),
                Component::Joint(Joint::to_world(JointKind::Fixed(
                    gamecraft_world::joint::Fixed::default(),
                ))),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let said = over.validate_change(&at_cap).unwrap_err().to_string();
    assert!(
        said.starts_with(&format!(
            "entity {one}: joint is one more than the world may hold ({count} with it)",
            count = MAX_PHYSICS_JOINTS + 1
        )),
        "{said}"
    );
    assert!(
        said.contains(&format!("at most {MAX_PHYSICS_JOINTS}")),
        "{said}"
    );

    // Vehicles: each on a body of its own, with one wheel.
    let at_cap = world_of(MAX_VEHICLES, 0, MAX_VEHICLES);
    at_cap.validate().unwrap();
    let mut over = at_cap.clone();
    let one = over
        .add_entity(EntityDraft {
            name: "Cart".into(),
            position: [500.0, GROUND, 500.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.5; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::default()),
                Component::Vehicle(Vehicle::on(vec![Wheel::at([0.0, 0.0, 0.0])])),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let said = over.validate_change(&at_cap).unwrap_err().to_string();
    assert!(
        said.starts_with(&format!(
            "entity {one}: vehicle is one more than the world may hold ({count} with it)",
            count = MAX_VEHICLES + 1
        )),
        "{said}"
    );
    assert!(said.contains(&format!("at most {MAX_VEHICLES}")), "{said}");
}

/// The budget of `docs/design/physics.md`, *Performance and limits* (step 9): 1,000 awake
/// boxes step at 60 ticks a second headlessly on the build server, so a tick of the pile has
/// 16.7 ms while every box is awake. This prints what a release build does, with the
/// library's step of the same boxes beside it (what a tick of the engine adds to the
/// library's), and holds the pile's first second to ten times the budget, so a shared build
/// server cannot fail it. Ignored: it means something in a release build only (a debug build
/// of the solver is several times slower). `cargo test --release -p gamecraft-sim --test it
/// a_thousand_awake_boxes -- --ignored --nocapture`.
#[test]
#[ignore = "a wall-clock budget: ten times that of a release build (docs/design/physics.md, Performance and limits)"]
fn a_thousand_awake_boxes_step_within_the_budget_in_a_release_build() {
    let world = pile_world();
    let mut sim = Sim::new(world.clone()).unwrap();
    let start = Instant::now();
    sim.step(TICK_HZ);
    let awake_ms = start.elapsed().as_secs_f64() * 1_000.0 / TICK_HZ as f64;
    let physics = sim.tick_work().physics;
    println!(
        "the pile's first second, the simulation (release): {awake_ms:.3} ms a tick with {} \
         awake, {} asleep, {} contact pairs ({} touching); the budget is {:.3} ms a tick",
        physics.awake_bodies,
        physics.sleeping_bodies,
        physics.contact_pairs,
        physics.touching_pairs,
        BUDGET_MS_PER_TICK
    );
    assert_eq!(
        physics.awake_bodies, PILE as u64,
        "every box is awake over its first second"
    );
    assert!(
        awake_ms <= 10.0 * BUDGET_MS_PER_TICK,
        "{awake_ms:.3} ms a tick: ten times over the budget"
    );
    // The pile landed, awake and touching, creeping in place: every box moves a little each
    // tick, so every pose is written and every moving solid and index entry brought up to
    // date. This is the tick a game full of props pays.
    let start = Instant::now();
    sim.step(TICK_HZ);
    let landed_ms = start.elapsed().as_secs_f64() * 1_000.0 / TICK_HZ as f64;
    println!(
        "the pile landed and still awake, its second second (release): {landed_ms:.3} ms a \
         tick with {} awake, {} contact pairs ({} touching)",
        sim.tick_work().physics.awake_bodies,
        sim.tick_work().physics.contact_pairs,
        sim.tick_work().physics.touching_pairs
    );
    // The same boxes on the same ground in the library alone, where the lattice starts them:
    // what the simulation's tick adds to the library's step is the engine's own work.
    let mut library = gamecraft_sim::physics::Physics::new();
    library
        .set_terrain(&sim.world().build_ground().unwrap().unwrap().field)
        .unwrap();
    let mass_kg = 0.6 * 0.6 * 0.6 * gamecraft_world::DEFAULT_DENSITY_KG_M3;
    for entity in world.entities() {
        library
            .add_dynamic_cuboid(
                entity.id,
                gamecraft_sim::Pose {
                    position: entity.position,
                    rotation: [0.0, 0.0, 0.0, 1.0],
                },
                [0.3; 3],
                mass_kg,
                gamecraft_sim::Velocity::ZERO,
                gamecraft_sim::physics::Material {
                    friction: gamecraft_world::DEFAULT_FRICTION,
                    restitution: gamecraft_world::DEFAULT_RESTITUTION,
                },
            )
            .unwrap();
    }
    let start = Instant::now();
    for _ in 0..TICK_HZ {
        library.step();
    }
    let alone = start.elapsed().as_secs_f64() * 1_000.0 / TICK_HZ as f64;
    println!(
        "the pile's first second, the library alone (release): {alone:.3} ms a tick, {} \
         contact pairs; the simulation's tick adds {:.3} ms",
        library.last_work().contact_pairs,
        awake_ms - alone
    );
    // Asleep, the pile costs a tick the engine's bookkeeping and nothing of the solver: the
    // tenth second, with every box asleep.
    sim.step(8 * TICK_HZ);
    let start = Instant::now();
    sim.step(TICK_HZ);
    let asleep_ms = start.elapsed().as_secs_f64() * 1_000.0 / TICK_HZ as f64;
    println!(
        "the pile asleep, the simulation (release): {asleep_ms:.3} ms a tick with {} awake, \
         {} contact pairs",
        sim.tick_work().physics.awake_bodies,
        sim.tick_work().physics.contact_pairs
    );
    assert_eq!(sim.tick_work().physics.awake_bodies, 0, "the pile sleeps");

    // A world at the cap of bodies: 8,192 boxes apart on the flat ground, each on its own.
    // It is the most a world may hold, and it must still step within a tick.
    let at_cap = world_of(MAX_RIGID_BODIES, 0, 0);
    let start = Instant::now();
    let mut sim = Sim::new(at_cap).unwrap();
    println!(
        "a world at the cap of {MAX_RIGID_BODIES} bodies: sim.start took {:.0} ms (release)",
        start.elapsed().as_secs_f64() * 1_000.0
    );
    let start = Instant::now();
    sim.step(TICK_HZ);
    let cap_ms = start.elapsed().as_secs_f64() * 1_000.0 / TICK_HZ as f64;
    println!(
        "a world at the cap of {MAX_RIGID_BODIES} bodies, its first second (release): \
         {cap_ms:.3} ms a tick with {} awake, {} contact pairs",
        sim.tick_work().physics.awake_bodies,
        sim.tick_work().physics.contact_pairs
    );
    // The first second is the most a world can be asked: every body is awake until the
    // ground has it. It is no budget: the budget is 1,000 awake bodies.
    println!(
        "a world at the cap of {MAX_RIGID_BODIES} bodies, after its first second: {} awake, \
         {} asleep",
        sim.tick_work().physics.awake_bodies,
        sim.tick_work().physics.sleeping_bodies
    );
    // Asleep, it must cost a tick what the engine looks at, not what the library solves.
    sim.step(9 * TICK_HZ);
    let work = sim.tick_work().physics;
    assert_eq!(
        work.awake_bodies, 0,
        "every body at the cap sleeps: {work:?}"
    );
    assert_eq!(work.sleeping_bodies, MAX_RIGID_BODIES as u64, "{work:?}");
    let start = Instant::now();
    sim.step(TICK_HZ);
    let cap_asleep_ms = start.elapsed().as_secs_f64() * 1_000.0 / TICK_HZ as f64;
    println!(
        "a world at the cap of {MAX_RIGID_BODIES} bodies, asleep (release): \
         {cap_asleep_ms:.3} ms a tick with {} awake, {} contact pairs",
        sim.tick_work().physics.awake_bodies,
        sim.tick_work().physics.contact_pairs
    );
    assert!(
        cap_asleep_ms <= BUDGET_MS_PER_TICK,
        "{cap_asleep_ms:.3} ms a tick at the cap, asleep: over the budget"
    );
}
