//! Bodies at rest cost nothing (AGENTS.md rule 18, `docs/design/physics.md`, *Bodies that
//! rest*). A quarry's machines are boxes on bodies and joints, on wheels: left alone they
//! settle, sleep, and from then on no pose is written, no wheel is cast, no actuator is told
//! anything and nothing of their state changes, to the bit. Every cause the engine has to
//! move one wakes it: an input, an actuator's axis or target, a push, a touch, a change to
//! its entity, the ground moved under a wheel, the surfaces of the document, and rain. A
//! vehicle that rolls off down a slope with no brake never sleeps; one held on the slope by
//! its handbrake does, and rolls off when the brake is let go. The measurement that found
//! what kept the machines awake is kept, ignored.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use crate::common::flat_world;
use gamecraft_math::Portable;
use gamecraft_sim::physics::{Pose, Rigid, VEHICLE_REST_TICKS, VehicleState};
use gamecraft_sim::{ActuatorRead, Sim, VehicleInput};
use gamecraft_world::sculpt::TerrainEdit;
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, GridHeights, Shape, ShapeKind, Surface, Terrain,
    TerrainSource, Vehicle, Wheel, World,
};
use serde_json::{Value, json};

/// A quarry with four machines on bodies, joints and wheels, as Spoilbank's were when this
/// was measured (2026-12-22): its ground, its soils and its machines, without the plants, the
/// scripts and what else stands there. A copy, so that the game may change its machines.
const SITE: &str = include_str!("../fixtures/four_machines.gamecraft");

/// The entities of `world` with a `body`, in id order, with their names.
fn bodies(world: &World) -> Vec<(EntityId, String)> {
    world
        .entities()
        .filter(|entity| entity.body().is_some())
        .map(|entity| (entity.id, entity.name.clone()))
        .collect()
}

fn poses(sim: &Sim, ids: &[(EntityId, String)]) -> Vec<Pose> {
    ids.iter()
        .map(|(id, _)| sim.physics().pose(*id).unwrap())
        .collect()
}

fn distance(a: &Pose, b: &Pose) -> f64 {
    let d: f64 = a
        .position
        .iter()
        .zip(&b.position)
        .map(|(a, b)| (a - b) * (a - b))
        .sum();
    d.sqrt()
}

/// The site's heavy dumper and its tipping body, the machine the wake tests use: the
/// chassis on four wheels, and the body on a hinge with an actuator.
const DUMPER: EntityId = EntityId(675);
const DUMPER_BODY: EntityId = EntityId(678);
/// The ids of the heavy dumper's entities, its children with it.
const DUMPER_PARTS: std::ops::RangeInclusive<u64> = 675..=681;
/// Within how many ticks a machine left alone sleeps: ten seconds. Measured: the
/// site's four, starting from where its generator puts them, at tick 240.
const ASLEEP_WITHIN: u32 = 600;

/// A yard: the site's document with its ground made level and bare (no sculpting, no loose
/// soil, no scripts), holding only the entities of `keep`, and `more` entities beside them.
fn yard(keep: std::ops::RangeInclusive<u64>, more: Vec<Value>) -> World {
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
    entities.retain(|entity| keep.contains(&entity["id"].as_u64().unwrap()));
    entities.extend(more);
    World::from_json(&doc.to_string()).unwrap()
}

/// Steps until every body sleeps and no pose was written in the tick; how many ticks that
/// took. Fails when it takes more than [`ASLEEP_WITHIN`].
fn sleep(sim: &mut Sim) -> u32 {
    for tick in 1..=ASLEEP_WITHIN {
        sim.step(1);
        let work = sim.tick_work();
        if work.physics.awake_bodies == 0 && work.poses_written == 0 {
            return tick;
        }
    }
    let vehicles: Vec<_> = bodies(sim.world())
        .iter()
        .filter_map(|(id, name)| {
            let state = sim.vehicle(*id).ok()?;
            Some((
                name.clone(),
                sim.physics().vehicle_rest_ticks(*id),
                sim.physics().rigid(*id).ok()?.velocity,
                state.wheels,
            ))
        })
        .collect();
    panic!(
        "still awake after {ASLEEP_WITHIN} ticks: {:?}\n{vehicles:#?}\n{:#?}",
        sim.tick_work(),
        sim.actuators().collect::<Vec<_>>()
    );
}

/// The dumper alone in the yard, asleep.
fn sleeping_dumper(more: Vec<Value>) -> Sim {
    let mut sim = Sim::new(yard(DUMPER_PARTS, more)).unwrap();
    sleep(&mut sim);
    assert!(asleep(&sim, DUMPER) && asleep(&sim, DUMPER_BODY));
    sim
}

fn asleep(sim: &Sim, id: EntityId) -> bool {
    sim.physics().is_sleeping(id).unwrap()
}

/// Everything the physics and the actuators keep of the bodies `ids`: what must not change,
/// to the bit, while they sleep.
#[derive(Debug, PartialEq)]
struct Kept {
    rigids: Vec<Rigid>,
    vehicles: Vec<VehicleState>,
    actuators: Vec<ActuatorRead>,
}

fn kept(sim: &Sim, ids: &[(EntityId, String)]) -> Kept {
    Kept {
        rigids: ids
            .iter()
            .map(|(id, _)| sim.physics().rigid(*id).unwrap())
            .collect(),
        vehicles: ids
            .iter()
            .filter_map(|(id, _)| sim.vehicle(*id).ok())
            .collect(),
        actuators: sim.actuators().collect(),
    }
}

#[test]
fn a_site_left_alone_sleeps_and_from_then_on_nothing_of_its_machines_changes_or_is_stepped() {
    // The site as it is: the excavator and a dumper in the pit, the heavy dumper and
    // the dozer in the yard. Eleven bodies, seven actuators, sixteen wheels.
    let world = World::from_json(SITE).unwrap();
    let ids = bodies(&world);
    assert_eq!(ids.len(), 11, "{ids:?}");
    let mut sim = Sim::new(world).unwrap();
    // Before they rest every one is stepped: a pose a body, a cast a wheel.
    sim.step(1);
    let first = sim.tick_work();
    assert_eq!(
        (
            first.poses_written,
            first.physics.wheel_casts,
            first.physics.awake_bodies
        ),
        (11, 16, 11),
        "{first:?}"
    );
    let slept_at = 1 + sleep(&mut sim);
    println!("the idle site sleeps at tick {slept_at}");
    assert!(
        slept_at > VEHICLE_REST_TICKS,
        "a vehicle rests for {VEHICLE_REST_TICKS} ticks before it sleeps, not {slept_at}"
    );
    let before = kept(&sim, &ids);
    for (rigid, (_, name)) in before.rigids.iter().zip(&ids) {
        assert!(rigid.sleeping, "{name} sleeps");
        assert_eq!(
            (rigid.velocity.linear, rigid.velocity.angular),
            ([0.0; 3], [0.0; 3]),
            "{name} sleeps still"
        );
    }
    for tick in 1..=600 {
        sim.step(1);
        let work = sim.tick_work();
        assert_eq!(work.poses_written, 0, "tick {tick}: a pose was written");
        assert_eq!(
            work.actuator_commands, 0,
            "tick {tick}: an actuator was told"
        );
        assert_eq!(
            (
                work.physics.awake_bodies,
                work.physics.sleeping_bodies,
                work.physics.wheel_casts
            ),
            (0, 11, 0),
            "tick {tick}: {work:?}"
        );
        assert_eq!(kept(&sim, &ids), before, "tick {tick}: something changed");
    }
}

#[test]
fn two_runs_of_machines_that_settle_and_sleep_agree_on_their_hashes() {
    let mut first = Sim::new(yard(675..=688, Vec::new())).unwrap();
    let mut second = Sim::new(yard(675..=688, Vec::new())).unwrap();
    for tick in 1..=360 {
        first.step(1);
        second.step(1);
        assert_eq!(first.state_hash(), second.state_hash(), "tick {tick}");
    }
    assert_eq!(first.tick_work().physics.awake_bodies, 0);
    // And a copy of a sleeping world goes on as its original: woken alike, moving alike.
    let mut copy = first.clone();
    for sim in [&mut first, &mut copy] {
        sim.set_vehicle_input(
            DUMPER,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
    }
    for tick in 1..=120 {
        first.step(1);
        copy.step(1);
        assert_eq!(first.state_hash(), copy.state_hash(), "tick {tick} after");
    }
}

/// The dumper woke: its chassis and its body are awake, its wheels are cast again and its
/// poses written. What wakes the vehicle in its own step wakes the chassis in that tick and
/// what is jointed to it in the library's next step, before anything has moved: two ticks.
fn assert_woke(sim: &Sim, why: &str) {
    assert!(!asleep(sim, DUMPER), "{why}: the chassis still sleeps");
    assert!(!asleep(sim, DUMPER_BODY), "{why}: the body still sleeps");
    let work = sim.tick_work();
    assert_eq!(work.physics.wheel_casts, 4, "{why}: {work:?}");
}

#[test]
fn a_throttle_wakes_a_sleeping_vehicle_and_it_drives_off() {
    let mut sim = sleeping_dumper(Vec::new());
    let at = sim.physics().pose(DUMPER).unwrap();
    sim.set_vehicle_input(
        DUMPER,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(2);
    assert_woke(&sim, "a throttle");
    sim.step(240);
    let moved = distance(&sim.physics().pose(DUMPER).unwrap(), &at);
    assert!(moved > 1.0, "it drove {moved} m in four seconds");
    // Let go, it coasts to a stop and sleeps again.
    sim.set_vehicle_input(DUMPER, VehicleInput::ZERO).unwrap();
    for _ in 0..4 {
        if sim.tick_work().physics.awake_bodies == 0 {
            break;
        }
        sim.step(600);
    }
    assert_eq!(sim.tick_work().physics.awake_bodies, 0, "it sleeps again");
}

#[test]
fn a_handbrake_wakes_a_sleeping_vehicle_which_sleeps_again_with_it_held_and_a_pedal_keeps_it_awake()
{
    let mut sim = sleeping_dumper(Vec::new());
    // The handbrake is another input than the one it fell asleep with: it wakes, holds, and
    // with the handbrake held sleeps again (a brake that holds is no reason to stay awake).
    sim.set_vehicle_input(
        DUMPER,
        VehicleInput {
            handbrake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(2);
    assert_woke(&sim, "a handbrake");
    sleep(&mut sim);
    // The pedal asks: awake for as long as it is pressed.
    sim.set_vehicle_input(
        DUMPER,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    for tick in 1..=120 {
        sim.step(1);
        assert!(!asleep(&sim, DUMPER), "tick {tick}: asleep under the pedal");
    }
}

#[test]
fn an_actuators_axis_and_its_target_wake_a_sleeping_machine_and_its_body_tips() {
    // The axis, held: the body tips at its actuator's speed.
    let mut sim = sleeping_dumper(Vec::new());
    sim.set_actuator_axes(DUMPER, BTreeMap::from([(DUMPER_BODY, 1.0)]))
        .unwrap();
    sim.step(1);
    assert_woke(&sim, "an axis");
    sim.step(120);
    let tipped = sim.actuator(DUMPER_BODY).unwrap().position;
    assert!(tipped > 15.0, "two seconds of the axis tipped it {tipped}");
    // Let go, it holds where it is and the machine sleeps again, tipped.
    sim.set_actuator_axes(DUMPER, BTreeMap::new()).unwrap();
    sleep(&mut sim);
    let held = sim.actuator(DUMPER_BODY).unwrap().position;
    assert!((held - tipped).abs() < 5.0, "it held at {held} of {tipped}");

    // A target: it goes there.
    let mut sim = sleeping_dumper(Vec::new());
    sim.set_actuator_targets(DUMPER, BTreeMap::from([(DUMPER_BODY, 30.0)]))
        .unwrap();
    sim.step(1);
    assert_woke(&sim, "a target");
    sim.step(240);
    let at = sim.actuator(DUMPER_BODY).unwrap().position;
    assert!((at - 30.0).abs() < 1.0, "sent to 30, it is at {at}");
    // And a target a hair away from where it rests, far inside what counts as arrived, is
    // still an order: it wakes.
    sleep(&mut sim);
    sim.set_actuator_targets(DUMPER, BTreeMap::from([(DUMPER_BODY, 30.01)]))
        .unwrap();
    sim.step(1);
    assert_woke(&sim, "a target a hundredth of a degree away");
}

#[test]
fn a_push_wakes_a_sleeping_machine() {
    let mut sim = sleeping_dumper(Vec::new());
    let at = sim.physics().pose(DUMPER).unwrap();
    // The tipping body's 2.5 t at half a metre a second sideways: the chassis wakes with it.
    sim.impulse_body(DUMPER_BODY, [2500.0 * 0.5, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    sim.step(1);
    assert_woke(&sim, "a push");
    sim.step(10);
    assert_ne!(sim.physics().pose(DUMPER).unwrap(), at, "the push moved it");
}

#[test]
fn a_crate_that_lands_on_a_sleeping_machine_wakes_it() {
    // A crate of half a tonne 150 m over the body: it falls for five and a half seconds, and
    // the machine sleeps long before it lands.
    let crate_id = EntityId(690);
    let mut sim = Sim::new(yard(
        DUMPER_PARTS,
        vec![json!({
            "id": 690, "name": "Crate", "position": [31.0, 150.0, 62.0],
            "components": [
                {"type": "shape", "kind": "box", "size": [1.0, 1.0, 1.0], "solid": true},
                {"type": "body", "mass_kg": 500.0},
            ],
        })],
    ))
    .unwrap();
    let mut resting = None;
    let mut woke = false;
    for tick in 1..=480 {
        sim.step(1);
        let falling = sim.physics().pose(crate_id).unwrap().position[1] > 6.0;
        let sleeps = asleep(&sim, DUMPER) && asleep(&sim, DUMPER_BODY);
        if falling && sleeps {
            let pose = sim.physics().pose(DUMPER).unwrap();
            assert_eq!(
                *resting.get_or_insert(pose),
                pose,
                "tick {tick}: it moved in its sleep"
            );
        }
        if resting.is_some() && !falling && !asleep(&sim, DUMPER) {
            woke = true;
            break;
        }
    }
    assert!(resting.is_some(), "the machine slept while the crate fell");
    assert!(woke, "the crate landed and woke it");
    assert!(!asleep(&sim, DUMPER_BODY), "and its body with it");
}

#[test]
fn a_change_to_its_entity_wakes_a_sleeping_machine_where_the_change_puts_it() {
    let mut sim = sleeping_dumper(Vec::new());
    // The game master moves the chassis's entity a metre to the east: its body is made
    // again where the world has it, awake.
    let mut world = sim.world().clone();
    world.entity_mut(DUMPER).unwrap().position[0] += 1.0;
    let x = world.entity(DUMPER).unwrap().position[0];
    sim.replace_world(world).unwrap();
    assert!(!asleep(&sim, DUMPER), "an edited body is awake");
    sim.step(1);
    assert_woke(&sim, "a change to its entity");
    let now = sim.physics().pose(DUMPER).unwrap().position[0];
    assert!((now - x).abs() < 0.05, "it is at x {now}, put at {x}");

    // A change to another entity leaves it asleep, to the bit: a crate set down far away.
    let mut sim = sleeping_dumper(Vec::new());
    let ids = bodies(sim.world());
    let before = kept(&sim, &ids);
    let mut world = sim.world().clone();
    world
        .add_entity(EntityDraft {
            name: "Far crate".into(),
            position: [-100.0, 0.0, -100.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.0; 3],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    sim.replace_world(world).unwrap();
    sim.step(30);
    assert_eq!(kept(&sim, &ids), before, "an edit elsewhere left it asleep");
}

/// The world of `sim` with the terrain lowered by `depth_m` in a disc of `radius_m` at
/// `center`.
fn dug(sim: &Sim, center: [f64; 2], radius_m: f64, depth_m: f64) -> World {
    let mut world = sim.world().clone();
    world
        .terrain
        .as_mut()
        .unwrap()
        .edits
        .push(TerrainEdit::Lower {
            center,
            radius_m,
            strength_m: depth_m,
            falloff: 0.5,
        });
    world
}

#[test]
fn the_ground_dug_from_under_a_wheel_wakes_a_sleeping_machine_and_a_dig_elsewhere_does_not() {
    let mut sim = sleeping_dumper(Vec::new());
    let ids = bodies(sim.world());
    let before = kept(&sim, &ids);
    let wheel = sim.vehicle(DUMPER).unwrap().wheels[0].point;

    // A hollow 60 m away: the terrain collider is made again, and the machine sleeps on.
    let far = dug(&sim, [wheel[0] - 60.0, wheel[2] - 60.0], 4.0, 0.5);
    sim.replace_world(far).unwrap();
    sim.step(30);
    assert_eq!(kept(&sim, &ids), before, "a dig 60 m away left it asleep");

    // Half a metre taken from under its first wheel: it wakes and sinks into it.
    let under = dug(&sim, [wheel[0], wheel[2]], 3.0, 0.5);
    sim.replace_world(under).unwrap();
    sim.step(2);
    assert_woke(&sim, "the ground dug from under a wheel");
    sim.step(120);
    let now = sim.vehicle(DUMPER).unwrap().wheels[0].point;
    assert!(
        now[1] < wheel[1] - 0.2,
        "the wheel stands at {} where the ground was {}",
        now[1],
        wheel[1]
    );
    // And at rest in the hollow it sleeps again, a wheel in the air or not.
    sleep(&mut sim);
}

#[test]
fn the_documents_surfaces_and_the_rain_wake_a_sleeping_vehicle() {
    // Another surface under the wheels: what the tyres grip is the document's.
    let mut sim = sleeping_dumper(Vec::new());
    let mut world = sim.world().clone();
    let ice: Surface = serde_json::from_value(json!({"friction": 0.1})).unwrap();
    world.surfaces.insert("gravel".into(), ice);
    sim.replace_world(world).unwrap();
    sim.step(2);
    assert_woke(&sim, "a surface of the document changed");
    sleep(&mut sim);

    // Rain: the ground wets tick by tick, and the vehicle is awake while it does.
    let mut world = sim.world().clone();
    world.environment.rain = 0.8;
    sim.replace_world(world).unwrap();
    sim.step(3);
    assert_woke(&sim, "it began to rain");
}

/// The slope of the hill tests, degrees: several times the angle a wheel's rolling
/// resistance holds (0.015 of the weight is under one degree).
const SLOPE_DEG: f64 = 6.0;

/// A car of 1200 kg on a hill that falls to the south (+z) at [`SLOPE_DEG`], facing up it,
/// with no drivetrain and no brakes block: what holds it is what it is asked.
fn car_on_a_hill() -> (Sim, EntityId) {
    let half = 128.0 * SLOPE_DEG.to_radians().ptan();
    let mut world = flat_world(0.0);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Grid {
            cols: 3,
            rows: 2,
            heights: GridHeights::from(vec![half, half, half, -half, -half, -half]),
        },
        ..Default::default()
    });
    let wheel = |x: f64, z: f64| Wheel::at([x, 0.0, z]);
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            // The ground is at 0 under z = 0: the wheels hang a rest length and a radius
            // below the box, a little over the slope.
            position: [0.0, 0.75, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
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
    (Sim::new(world).unwrap(), car)
}

#[test]
fn a_vehicle_that_rolls_down_a_slope_with_no_brake_never_falls_asleep() {
    let (mut sim, car) = car_on_a_hill();
    let start = sim.physics().pose(car).unwrap();
    let mut last = 0.0;
    for tick in 1..=600 {
        sim.step(1);
        assert!(!asleep(&sim, car), "tick {tick}: asleep on the slope");
        assert_eq!(sim.tick_work().physics.wheel_casts, 4, "tick {tick}");
        // Once it is on its springs it only ever goes further.
        let gone = distance(&sim.physics().pose(car).unwrap(), &start);
        if tick > 60 {
            assert!(gone > last, "tick {tick}: it stopped at {gone} m");
        }
        last = gone;
    }
    assert!(last > 10.0, "ten seconds down the hill took it {last} m");
    assert_eq!(sim.physics().vehicle_rest_ticks(car), Some(0));
}

#[test]
fn a_vehicle_held_on_a_slope_by_its_handbrake_sleeps_there_and_rolls_off_when_it_is_let_go() {
    let (mut sim, car) = car_on_a_hill();
    sim.set_vehicle_input(
        car,
        VehicleInput {
            handbrake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    let slept_at = sleep(&mut sim);
    let held = sim.physics().pose(car).unwrap();
    println!("the braked car sleeps on the slope at tick {slept_at}");
    for tick in 1..=600 {
        sim.step(1);
        assert_eq!(sim.tick_work().physics.wheel_casts, 0, "tick {tick}");
        assert_eq!(
            sim.physics().pose(car).unwrap(),
            held,
            "tick {tick}: it moved in its sleep"
        );
    }
    // Let go: awake at once, and it rolls.
    sim.set_vehicle_input(car, VehicleInput::ZERO).unwrap();
    sim.step(1);
    assert!(!asleep(&sim, car), "let go, it sleeps on");
    for tick in 1..=300 {
        sim.step(1);
        assert!(!asleep(&sim, car), "tick {tick}: asleep while it rolls");
    }
    let gone = distance(&sim.physics().pose(car).unwrap(), &held);
    assert!(
        gone > 2.0,
        "five seconds after the brake let go it went {gone} m"
    );
}

/// The site's document with `change` applied to each entity's components (the list of a
/// machine's parts; `None` takes the entity out).
fn variant(change: &dyn Fn(&mut Vec<Value>) -> bool) -> Option<World> {
    let mut doc: Value = serde_json::from_str(SITE).unwrap();
    let entities = doc["entities"].as_array_mut().unwrap();
    let mut gone: Vec<u64> = Vec::new();
    entities.retain_mut(|entity| {
        let id = entity["id"].as_u64().unwrap();
        if entity["parent"].as_u64().is_some_and(|p| gone.contains(&p)) {
            gone.push(id);
            return false;
        }
        let Some(components) = entity["components"].as_array_mut() else {
            return true;
        };
        let keep = change(components);
        if !keep {
            gone.push(id);
        }
        keep
    });
    World::from_json(&doc.to_string())
        .map_err(|why| println!("this variant is no world: {why}"))
        .ok()
}

fn kind_of(component: &Value) -> &str {
    component["type"].as_str().unwrap_or("")
}

/// Runs `world` idle for 600 ticks and prints, for each body, what it did over the last
/// 300: the ticks its pose changed in, its net drift, the path it went, its largest step,
/// and the ticks it slept; and the physics' work at the end.
fn measure(label: &str, world: Option<World>, trace: bool) {
    let Some(world) = world else {
        return;
    };
    let ids = bodies(&world);
    let mut sim = match Sim::new(world) {
        Ok(sim) => sim,
        Err(why) => {
            println!("{label}: no simulation: {why}");
            return;
        }
    };
    for tick in 1..=300u32 {
        sim.step(1);
        if tick % 30 == 0 {
            let work = sim.tick_work();
            let rest: Vec<u32> = ids
                .iter()
                .filter_map(|(id, _)| sim.physics().vehicle_rest_ticks(*id))
                .collect();
            println!(
                "  t{tick}: awake {} asleep {} casts {} poses {} commands {} rest {rest:?}",
                work.physics.awake_bodies,
                work.physics.sleeping_bodies,
                work.physics.wheel_casts,
                work.poses_written,
                work.actuator_commands
            );
        }
    }
    let start = poses(&sim, &ids);
    let mut before = start.clone();
    let mut changed = vec![0u32; ids.len()];
    let mut largest = vec![0f64; ids.len()];
    let mut path = vec![0f64; ids.len()];
    let mut asleep = vec![0u32; ids.len()];
    let mut written = 0;
    let mut commands = 0;
    for tick in 301..=600u32 {
        sim.step(1);
        written += sim.tick_work().poses_written;
        commands += sim.tick_work().actuator_commands;
        let now = poses(&sim, &ids);
        for (i, (id, name)) in ids.iter().enumerate() {
            if now[i] != before[i] {
                changed[i] += 1;
                let step = distance(&now[i], &before[i]);
                largest[i] = largest[i].max(step);
                path[i] += step;
            }
            if sim.physics().is_sleeping(*id).unwrap() {
                asleep[i] += 1;
            }
            if trace && tick > 588 {
                let rigid = sim.physics().rigid(*id).unwrap();
                println!(
                    "  t{tick} {name:<16} d=[{:+.2e} {:+.2e} {:+.2e}] v=[{:+.2e} {:+.2e} {:+.2e}] w=[{:+.2e} {:+.2e} {:+.2e}]",
                    now[i].position[0] - before[i].position[0],
                    now[i].position[1] - before[i].position[1],
                    now[i].position[2] - before[i].position[2],
                    rigid.velocity.linear[0],
                    rigid.velocity.linear[1],
                    rigid.velocity.linear[2],
                    rigid.velocity.angular[0],
                    rigid.velocity.angular[1],
                    rigid.velocity.angular[2],
                );
            }
        }
        if trace && tick > 588 {
            for a in sim.actuators() {
                println!(
                    "  t{tick} actuator {} at {:+.6} to {:+.6} load {:+.1} of {:.0} stalled {}",
                    a.entity.0, a.position, a.target, a.load, a.limit, a.stalled
                );
            }
        }
        before = now;
    }
    let work = sim.tick_work().physics;
    println!(
        "{label}: poses written over 300 ticks {written}, actuator commands {commands}; at the end awake {} asleep {} pairs {} touching {} joints {} casts {}",
        work.awake_bodies,
        work.sleeping_bodies,
        work.contact_pairs,
        work.touching_pairs,
        work.joints,
        work.wheel_casts
    );
    for (i, (id, name)) in ids.iter().enumerate() {
        println!(
            "  {:>4} {:<18} changed {:>3}/300 asleep {:>3} net {:.3e} m path {:.3e} m largest {:.3e} m",
            id.0,
            name,
            changed[i],
            asleep[i],
            distance(&before[i], &start[i]),
            path[i],
            largest[i],
        );
    }
    if trace {
        for (id, name) in &ids {
            if let Ok(vehicle) = sim.vehicle(*id) {
                println!("  vehicle {name}: {vehicle:?}");
            }
        }
        for tool in sim.tools() {
            println!("  tool: {tool:?}");
        }
    }
}

/// The measurement of the brief, printed: over 600 idle ticks of the site, which bodies
/// move, by how much a tick, and which sleep; and the same without the tools, with the
/// joints welded, and with the machines' bases alone, to see what keeps them awake.
#[test]
#[ignore = "a measurement: prints what each body of the idle site does over 600 ticks"]
fn measure_what_keeps_a_site_awake() {
    measure("as committed", World::from_json(SITE).ok(), true);
    measure(
        "without the tools",
        variant(&|components| {
            components.retain(|c| kind_of(c) != "tool");
            true
        }),
        false,
    );
    measure(
        "the joints without actuators' parts: the bases alone",
        variant(&|components| !components.iter().any(|c| kind_of(c) == "joint")),
        false,
    );
    measure(
        "the joints welded",
        variant(&|components| {
            components.retain(|c| kind_of(c) != "tool");
            for c in components.iter_mut() {
                if kind_of(c) == "joint" {
                    let other = c["other"].clone();
                    *c = json!({"type": "joint", "kind": "fixed", "other": other});
                }
            }
            true
        }),
        false,
    );
}
