//! The parking brake (`docs/design/vehicle-dynamics.md`, *The parking brake*): a vehicle
//! with a `brakes` block that nobody drives keeps its parking brake on. The last driver to
//! get out puts it on, and the vehicle stays where it was left: on a slope, under a
//! sideways push under its grip, and under the swing of a house on a ring over it, as the
//! reaction of an excavator's arm is. It goes when a driver gives throttle or works the
//! handbrake, by `set_parking_brake`, and is part of the state hash.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::{Orientation, Portable, deg_to_rad, wrap_deg_signed};
use gamecraft_sim::{DT, GRAVITY_MPS2, Input, Sim, SimError};
use gamecraft_world::limits::TYRE_PEAK_FRICTION_DEFAULT;
use gamecraft_world::{
    Body, Brakes, Component, EntityDraft, EntityId, Seat, SeatPosture, Shape, ShapeKind, Vehicle,
    Wheel,
};

/// The spring of the tests' wheels: the defaults, a rest length of 0.3 m and a radius of
/// 0.35 m.
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const MASS_KG: f64 = 1200.0;
const WHEELBASE_M: f64 = 2.6;
/// The car's seats in its own frame: the driver's on the left in front, leaving to its side.
const DRIVER_SEAT: [f64; 3] = [-0.4, 0.0, -0.5];
const DRIVER_EXIT: [f64; 3] = [-1.6, 0.0, -0.5];
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
/// Where the flat scenes stand.
const FLAT_AT: [f64; 3] = [0.0, REST_M + RADIUS_M, 100.0];
/// The slope the car is left on, degrees.
const SLOPE_DEG: f64 = 10.0;
/// The hill of the slope: a box 4 m wide, 0.4 m thick and 60 m long, its centre here.
const HILL_CENTRE: [f64; 3] = [0.0, 0.0, 100.0];
const HILL: [f64; 3] = [4.0, 0.4, 60.0];
/// How long a vehicle must stay where it was left: ten seconds.
const PARKED_TICKS: u32 = 600;
/// It moves under this, metres.
const PARKED_MOVE_M: f64 = 0.02;
/// And turns under this, degrees.
const PARKED_TURN_DEG: f64 = 0.2;
/// The sideways push of the second test, newtons: a twelfth of the car's weight, and under a
/// tenth of its tyres' grip.
const PUSH_N: f64 = 1000.0;
/// The house of the third test: a box of 400 kg on a ring over the car, swung both ways by
/// an actuator.
const HOUSE_KG: f64 = 400.0;
const HOUSE: [f64; 3] = [1.2, 0.5, 1.4];
const RING: [f64; 3] = [0.0, 0.6, 0.0];
const SWING_DPS: f64 = 40.0;
const SWING_NM: f64 = 2000.0;

/// The brakes of the tests' car: 900 N·m at a front wheel, 0.6 of the whole to the front,
/// the handbrake on the rear wheels, and a parking brake.
fn brakes() -> Brakes {
    Brakes {
        bias: Some(0.6),
        front_wheels: vec![0, 1],
        handbrake_wheels: vec![2, 3],
        ..Brakes::default()
    }
}

/// A car with a driver's seat: the box with a body, the vehicle whose steering wheels are in
/// front (the entity's -z) and driven wheels behind, on tyres of 220 kPa, with `brakes` when
/// given, at `position` pitched by `pitch_deg`.
fn car(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    pitch_deg: f64,
    brakes: Option<Brakes>,
) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position,
            pitch_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)],
                    seats: vec![seat("driver", "driver", DRIVER_SEAT, DRIVER_EXIT)],
                    brakes,
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A seat of the tests' car, in its own frame at `position`, leaving to `exit`: one sits in
/// it and gets out of it, with nothing else about it.
fn seat(id: &str, role: &str, position: [f64; 3], exit: [f64; 3]) -> Seat {
    Seat {
        id: id.into(),
        role: role.into(),
        position,
        exit,
        yaw_deg: 0.0,
        camera: None,
        eye: None,
        door: true,
        weapons: true,
        posture: SeatPosture::Sit,
        cushion: None,
        feet: None,
        mount: None,
        controls: Vec::new(),
    }
}

/// The height of the slope of normal `up` over the point (`x`, `z`), where its surface passes
/// `through`.
fn on_slope(up: [f64; 3], through: [f64; 3], x: f64, z: f64) -> f64 {
    through[1] - (up[0] * (x - through[0]) + up[2] * (z - through[2])) / up[1]
}

/// The scene on the slope: the hill, the car on it with its wheels just touching, and a
/// character beside the driver's door, on the slope. The simulation, not yet stepped, the
/// car and the driver.
fn slope_scene(brakes: Option<Brakes>) -> (Sim, EntityId, EntityId) {
    let mut world = common::flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "Hill".into(),
            position: HILL_CENTRE,
            pitch_deg: SLOPE_DEG,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: HILL,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let hill = world
        .entities()
        .find(|entity| entity.name == "Hill")
        .map(|entity| entity.id)
        .unwrap();
    let turned = world.entity(hill).unwrap().orientation();
    // The hill's own up, through the middle of its top face: a box stands on its base, so
    // its top is the box's height above where the entity stands. (Until 2026-12-22 this took
    // half of it, and the car was set 0.2 m inside the hill: its wheels' first step threw it
    // out at 15 m/s, and the oracles held it wherever it came down.)
    let up = turned.turn([0.0, 1.0, 0.0]);
    let top = turned.turn([0.0, HILL[1], 0.0]);
    let through = [
        HILL_CENTRE[0] + top[0],
        HILL_CENTRE[1] + top[1],
        HILL_CENTRE[2] + top[2],
    ];
    let height = REST_M + RADIUS_M + 0.01;
    let at = [
        through[0] + up[0] * height,
        through[1] + up[1] * height,
        through[2] + up[2] * height,
    ];
    let vehicle = car(&mut world, at, SLOPE_DEG, brakes);
    let exit = world
        .entity(vehicle)
        .unwrap()
        .orientation()
        .turn(DRIVER_EXIT);
    let driver = common::add_character(
        &mut world,
        [
            at[0] + exit[0],
            on_slope(up, through, at[0] + exit[0], at[2] + exit[2]) + 0.05,
            at[2] + exit[2],
        ],
    );
    (Sim::new(world).unwrap(), vehicle, driver)
}

/// The scene on the flat: the car and a character beside the driver's door. The simulation,
/// stepped once so the car stands on its wheels, the car and the driver.
fn flat_scene(brakes: Option<Brakes>) -> (Sim, EntityId, EntityId) {
    flat_scene_with(brakes, false)
}

/// [`flat_scene`], with a passenger's seat beside the driver's when `passenger`.
fn flat_scene_with(brakes: Option<Brakes>, passenger: bool) -> (Sim, EntityId, EntityId) {
    let mut world = common::flat_world(0.0);
    let vehicle = car(&mut world, FLAT_AT, 0.0, brakes);
    if passenger {
        let entity = world.entity_mut(vehicle).unwrap();
        let Component::Vehicle(mut component) = entity.remove_component("vehicle").unwrap() else {
            panic!("a vehicle")
        };
        component.seats.push(seat(
            "passenger",
            "passenger",
            [0.4, 0.0, -0.5],
            [1.6, 0.0, -0.5],
        ));
        entity.set_component(Component::Vehicle(component));
    }
    let driver = common::add_character(
        &mut world,
        [
            FLAT_AT[0] + DRIVER_EXIT[0],
            0.0,
            FLAT_AT[2] + DRIVER_EXIT[2],
        ],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, vehicle, driver)
}

/// The driver gets in, holds the brake pedal, and the car settles on it: `ticks` of them.
fn parked_by_its_driver(sim: &mut Sim, vehicle: EntityId, driver: EntityId, ticks: u32) {
    sim.enter(driver, vehicle, Some("driver")).unwrap();
    sim.set_input(
        driver,
        Input {
            brake: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(ticks);
    assert!(
        sim.vehicle(vehicle).unwrap().wheels[..]
            .iter()
            .all(|wheel| wheel.contact),
        "the car stands on its wheels"
    );
}

/// Where the vehicle stands and how it is turned.
fn pose(sim: &Sim, id: EntityId) -> ([f64; 3], Orientation) {
    let entity = sim.world().entity(id).unwrap();
    (entity.position, entity.orientation())
}

/// How far the vehicle moved between two poses, metres, and how far it turned about its
/// own up, degrees.
fn between(before: ([f64; 3], Orientation), after: ([f64; 3], Orientation)) -> (f64, f64) {
    let (a, b) = (before.0, after.0);
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    let moved = (dx * dx + dy * dy + dz * dz).sqrt();
    let turned = wrap_deg_signed(after.1.yaw_deg - before.1.yaw_deg).abs();
    (moved, turned)
}

fn ticks(sim: &mut Sim, count: u32) {
    for _ in 0..count {
        sim.step(1);
    }
}

/// Steps `PARKED_TICKS` and wants the vehicle where `stood` has it.
fn stays_where_it_was_left(
    sim: &mut Sim,
    vehicle: EntityId,
    stood: ([f64; 3], Orientation),
    under: &str,
) {
    ticks(sim, PARKED_TICKS);
    let (moved, turned) = between(stood, pose(sim, vehicle));
    assert!(
        moved < PARKED_MOVE_M,
        "over {PARKED_TICKS} ticks {under} the car nobody drives moved {moved} m"
    );
    assert!(
        turned < PARKED_TURN_DEG,
        "over {PARKED_TICKS} ticks {under} the car nobody drives turned {turned} degrees"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_vehicle_left_on_a_slope_by_its_driver_stays_where_it_was_left() {
    let (mut sim, vehicle, driver) = slope_scene(Some(brakes()));
    // On the slope of ten degrees the car is pulled down by 2044 N, four times what its
    // rolling resistance holds.
    let pull = MASS_KG * GRAVITY_MPS2 * deg_to_rad(SLOPE_DEG).psin();
    assert!((pull - 2044.0).abs() < 1.0, "{pull}");
    parked_by_its_driver(&mut sim, vehicle, driver, 120);
    let stood = pose(&sim, vehicle);
    // Out: the driver lets go of the pedal and stands beside the car.
    sim.exit(driver).unwrap();
    assert!(sim.seated(driver).is_none());
    assert!(
        sim.parking_brake(vehicle).unwrap(),
        "the last driver out put it on"
    );
    stays_where_it_was_left(&mut sim, vehicle, stood, "on a slope of ten degrees");
}

#[test]
fn a_parked_vehicle_holds_under_a_sideways_push_under_its_grip() {
    // The push is under the tyres' grip: the peak friction times the weight, on four wheels.
    let grip = TYRE_PEAK_FRICTION_DEFAULT * MASS_KG * GRAVITY_MPS2;
    assert!(PUSH_N < 0.1 * grip, "{PUSH_N} against {grip}");
    let (mut sim, vehicle, driver) = flat_scene(Some(brakes()));
    parked_by_its_driver(&mut sim, vehicle, driver, 60);
    sim.exit(driver).unwrap();
    let stood = pose(&sim, vehicle);
    // A constant push sideways at the front of the car, as the reaction of an arm swinging
    // about the vehicle's middle: an impulse of PUSH_N over each tick, at a point of the car.
    let mut farthest = (0.0_f64, 0.0_f64);
    for _ in 0..PARKED_TICKS {
        let (at, turned) = pose(&sim, vehicle);
        let front = turned.turn([0.0, 0.3, -WHEELBASE_M / 2.0]);
        let point = [at[0] + front[0], at[1] + front[1], at[2] + front[2]];
        sim.impulse_body(vehicle, [PUSH_N * DT, 0.0, 0.0], [0.0; 3], Some(point))
            .unwrap();
        sim.step(1);
        let now = between(stood, pose(&sim, vehicle));
        farthest = (farthest.0.max(now.0), farthest.1.max(now.1));
    }
    let (moved, turned) = between(stood, pose(&sim, vehicle));
    eprintln!(
        "pushed {PUSH_N} N at the front for {PARKED_TICKS} ticks: moved {moved} m, turned {turned} deg; farthest {farthest:?}"
    );
    assert!(
        moved < PARKED_MOVE_M,
        "under a sideways push of {PUSH_N} N the car nobody drives moved {moved} m"
    );
    assert!(
        turned < PARKED_TURN_DEG,
        "under a sideways push of {PUSH_N} N the car nobody drives turned {turned} degrees"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_parked_vehicle_holds_under_the_swing_of_a_house_over_it() {
    use gamecraft_world::joint::{Revolute, RotaryActuator};
    use gamecraft_world::{Collision, DEFAULT_LAYER, Joint, JointKind, Layers};
    let mut world = common::flat_world(0.0);
    world.physics = Some(Layers {
        layers: vec!["machine".to_owned()],
        ..Layers::default()
    });
    let vehicle = car(&mut world, FLAT_AT, 0.0, Some(brakes()));
    let machine = Collision {
        layer: Some("machine".to_owned()),
        collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
    };
    world
        .entity_mut(vehicle)
        .unwrap()
        .components
        .push(Component::Collision(machine.clone()));
    // The house of a machine on a slewing ring: a body tied to the car by a revolute joint
    // about the up, with an actuator. The machine's parts do not collide with each other.
    world
        .add_entity(EntityDraft {
            name: "House".into(),
            position: [FLAT_AT[0], FLAT_AT[1] + RING[1], FLAT_AT[2]],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: HOUSE,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(HOUSE_KG)),
                Component::Collision(machine),
                Component::Joint(Joint {
                    anchor: [0.0, 0.0, 0.0],
                    other_anchor: Some(RING),
                    ..Joint::to_entity(
                        JointKind::Revolute(Revolute {
                            axis: [0.0, 1.0, 0.0],
                            limits_deg: Some([-180.0, 180.0]),
                            motor: None,
                            actuator: Some(RotaryActuator {
                                speed_dps: SWING_DPS,
                                max_torque_nm: SWING_NM,
                                accel_dps2: None,
                            }),
                        }),
                        vehicle,
                    )
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let house = world
        .entities()
        .find(|entity| entity.name == "House")
        .map(|entity| entity.id)
        .unwrap();
    let driver = common::add_character(
        &mut world,
        [
            FLAT_AT[0] + DRIVER_EXIT[0],
            0.0,
            FLAT_AT[2] + DRIVER_EXIT[2],
        ],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    parked_by_its_driver(&mut sim, vehicle, driver, 30);
    sim.exit(driver).unwrap();
    assert!(sim.parking_brake(vehicle).unwrap());
    let stood = pose(&sim, vehicle);
    // Six swings to and fro, as a driverless excavator's house that is still told to turn
    // (an agent, a script): each cycle a quarter turn, a stop, half back, a stop, a quarter.
    let mut swung = 0.0_f64;
    let mut last = sim.actuator(house).unwrap().position;
    for _ in 0..6 {
        for (axis, count) in [(1.0, 90), (0.0, 30), (-1.0, 180), (0.0, 30), (1.0, 90)] {
            sim.set_actuator_axes(vehicle, std::collections::BTreeMap::from([(house, axis)]))
                .unwrap();
            ticks(&mut sim, count);
            let now = sim.actuator(house).unwrap().position;
            swung += (now - last).abs();
            last = now;
        }
    }
    assert!(swung > 300.0, "the house swung {swung} degrees in all");
    let (moved, turned) = between(stood, pose(&sim, vehicle));
    eprintln!("house swung {swung} deg: the car moved {moved} m, turned {turned} deg");
    assert!(
        moved < PARKED_MOVE_M,
        "under a house that swung {swung} degrees the car nobody drives moved {moved} m"
    );
    assert!(
        turned < PARKED_TURN_DEG,
        "under a house that swung {swung} degrees the car nobody drives turned {turned} degrees"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn the_parking_brake_comes_on_with_the_last_driver_and_goes_with_the_next_one_s_ask() {
    let (mut sim, vehicle, driver) = flat_scene(Some(brakes()));
    assert!(
        !sim.parking_brake(vehicle).unwrap(),
        "nothing comes on by itself"
    );
    assert!(matches!(
        sim.parking_brake(driver),
        Err(SimError::NoVehicle(_))
    ));
    parked_by_its_driver(&mut sim, vehicle, driver, 60);
    assert!(!sim.parking_brake(vehicle).unwrap(), "a driver sits in it");
    sim.exit(driver).unwrap();
    assert!(
        sim.parking_brake(vehicle).unwrap(),
        "the last driver out puts it on"
    );
    // A driver sits down and holds only the brake pedal: it stays on.
    sim.enter(driver, vehicle, Some("driver")).unwrap();
    sim.set_input(
        driver,
        Input {
            brake: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    ticks(&mut sim, 30);
    assert!(
        sim.parking_brake(vehicle).unwrap(),
        "the brake pedal alone leaves it on"
    );
    // The handbrake worked lets it go.
    sim.set_input(
        driver,
        Input {
            handbrake: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    assert!(sim.parking_brake(vehicle).unwrap(), "until the tick steps");
    ticks(&mut sim, 1);
    assert!(
        !sim.parking_brake(vehicle).unwrap(),
        "the handbrake worked lets it go"
    );
    // Out and in again: on with the exit, and throttle lets it go.
    sim.exit(driver).unwrap();
    assert!(sim.parking_brake(vehicle).unwrap());
    sim.enter(driver, vehicle, Some("driver")).unwrap();
    sim.set_input(
        driver,
        Input {
            throttle: 0.5,
            ..Input::default()
        },
    )
    .unwrap();
    ticks(&mut sim, 1);
    assert!(!sim.parking_brake(vehicle).unwrap(), "throttle lets it go");
    let from = pose(&sim, vehicle);
    ticks(&mut sim, 120);
    let (moved, _) = between(from, pose(&sim, vehicle));
    assert!(moved > 1.0, "released, the car drove {moved} m");
}

#[test]
fn the_last_driver_who_takes_another_seat_of_the_vehicle_puts_the_parking_brake_on() {
    let (mut sim, vehicle, driver) = flat_scene_with(Some(brakes()), true);
    parked_by_its_driver(&mut sim, vehicle, driver, 60);
    // Over to the passenger's seat: nobody drives.
    assert_eq!(sim.change_seat(driver, true).unwrap(), "passenger");
    assert!(
        sim.parking_brake(vehicle).unwrap(),
        "the last driver left the driver's seat"
    );
    // Back, and throttle lets it go.
    assert_eq!(sim.change_seat(driver, true).unwrap(), "driver");
    assert!(sim.parking_brake(vehicle).unwrap());
    sim.set_input(
        driver,
        Input {
            throttle: 0.5,
            ..Input::default()
        },
    )
    .unwrap();
    ticks(&mut sim, 1);
    assert!(!sim.parking_brake(vehicle).unwrap());
}

#[test]
fn a_driver_who_gets_out_at_speed_leaves_the_vehicle_rolling_as_it_did() {
    let (mut sim, vehicle, driver) = flat_scene(Some(brakes()));
    sim.enter(driver, vehicle, Some("driver")).unwrap();
    sim.set_input(
        driver,
        Input {
            throttle: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    ticks(&mut sim, 180);
    let from = pose(&sim, vehicle);
    // Out while it rolls: no parking brake comes on a vehicle that was not parked.
    sim.exit(driver).unwrap();
    assert!(
        !sim.parking_brake(vehicle).unwrap(),
        "a driver who gets out at speed leaves no parking brake on"
    );
    ticks(&mut sim, 120);
    let (moved, _) = between(from, pose(&sim, vehicle));
    assert!(moved > 1.0, "it went on rolling: {moved} m");
}

#[test]
fn a_vehicle_without_a_parking_brake_goes_as_it_did() {
    // The block says it has none.
    let (mut sim, vehicle, driver) = slope_scene(Some(Brakes {
        parking_brake: false,
        ..brakes()
    }));
    parked_by_its_driver(&mut sim, vehicle, driver, 120);
    let stood = pose(&sim, vehicle);
    sim.exit(driver).unwrap();
    assert!(!sim.parking_brake(vehicle).unwrap());
    ticks(&mut sim, PARKED_TICKS);
    let (moved, _) = between(stood, pose(&sim, vehicle));
    eprintln!(
        "with the flag off the car rolled {moved} m in ten seconds on the slope of ten degrees"
    );
    assert!(
        moved > PARKED_MOVE_M,
        "without a parking brake the car rolled {moved} m, as it did"
    );
    let told = sim
        .set_parking_brake(vehicle, true)
        .unwrap_err()
        .to_string();
    assert!(
        told.contains("parking_brake") && told.contains("false"),
        "{told}"
    );
    // No block at all.
    let (mut sim, vehicle, driver) = slope_scene(None);
    parked_by_its_driver(&mut sim, vehicle, driver, 120);
    let stood = pose(&sim, vehicle);
    sim.exit(driver).unwrap();
    assert!(!sim.parking_brake(vehicle).unwrap());
    ticks(&mut sim, PARKED_TICKS);
    let (moved, _) = between(stood, pose(&sim, vehicle));
    eprintln!(
        "without a `brakes` block the car rolled {moved} m in ten seconds on the slope of ten degrees"
    );
    assert!(
        moved > PARKED_MOVE_M,
        "without a `brakes` block the car rolled {moved} m, as it did"
    );
    let told = sim
        .set_parking_brake(vehicle, true)
        .unwrap_err()
        .to_string();
    assert!(told.contains("brakes"), "{told}");
}

#[test]
fn a_parking_brake_set_by_command_holds_a_vehicle_and_lets_it_go() {
    let (mut sim, vehicle, _) = slope_scene(Some(brakes()));
    // Nobody ever sat in it: the command puts it on before the first tick. The car is set
    // down a hair above the slope, and lands as any car does; from where it stands then it
    // stays.
    sim.set_parking_brake(vehicle, true).unwrap();
    assert!(sim.parking_brake(vehicle).unwrap());
    ticks(&mut sim, 120);
    let stood = pose(&sim, vehicle);
    stays_where_it_was_left(&mut sim, vehicle, stood, "with its parking brake set");
    // Let go: it rolls, as a car in neutral on a slope does.
    sim.set_parking_brake(vehicle, false).unwrap();
    assert!(!sim.parking_brake(vehicle).unwrap());
    let from = pose(&sim, vehicle);
    ticks(&mut sim, PARKED_TICKS);
    let (moved, _) = between(from, pose(&sim, vehicle));
    assert!(moved > PARKED_MOVE_M, "let go, the car rolled {moved} m");
}

/// The push of the test over the creep a parked tyre holds under, newtons: eight times the
/// car's weight, so that one tick of it gives the car more speed than a parked vehicle may
/// creep and still be held.
const SHOVE_N: f64 = 100_000.0;

#[test]
fn a_push_over_a_locked_tyres_creep_moves_a_parked_vehicle() {
    let (mut sim, vehicle, driver) = flat_scene(Some(brakes()));
    parked_by_its_driver(&mut sim, vehicle, driver, 60);
    sim.exit(driver).unwrap();
    let stood = pose(&sim, vehicle);
    let mut farthest = 0.0_f64;
    for _ in 0..60 {
        sim.impulse_body(vehicle, [SHOVE_N * DT, 0.0, 0.0], [0.0; 3], None)
            .unwrap();
        sim.step(1);
        let (moved, _) = between(stood, pose(&sim, vehicle));
        farthest = farthest.max(moved);
    }
    assert!(
        farthest > 10.0 * PARKED_MOVE_M,
        "a push of {SHOVE_N} N moved the parked car {farthest} m: over its creep it goes"
    );
}

#[test]
fn the_parking_brake_is_in_the_state_hash() {
    // On or off is the whole difference between two states that otherwise agree.
    let (mut sim, vehicle, driver) = flat_scene(Some(brakes()));
    parked_by_its_driver(&mut sim, vehicle, driver, 60);
    sim.exit(driver).unwrap();
    let on = sim.state_hash();
    sim.set_parking_brake(vehicle, false).unwrap();
    let off = sim.state_hash();
    assert_ne!(on, off, "the parking brake is in the hash");
    sim.set_parking_brake(vehicle, true).unwrap();
    assert_eq!(sim.state_hash(), on, "and nothing else changed");
    // Parked for a while, two runs alike end on one hash.
    let (mut again, vehicle_b, driver_b) = flat_scene(Some(brakes()));
    parked_by_its_driver(&mut again, vehicle_b, driver_b, 60);
    again.exit(driver_b).unwrap();
    assert_eq!(again.state_hash(), on);
    ticks(&mut sim, 120);
    ticks(&mut again, 120);
    assert_eq!(again.state_hash(), sim.state_hash());
}

#[test]
fn what_touches_a_parked_vehicle_pushes_it() {
    // A boulder of three times the car's mass, at rest a metre beside it.
    const BOULDER_KG: f64 = 3000.0;
    const BOULDER: [f64; 3] = [2.0, 2.0, 2.0];
    const SPEED_MPS: f64 = 4.0;
    let mut world = common::flat_world(0.0);
    let vehicle = car(&mut world, FLAT_AT, 0.0, Some(brakes()));
    let boulder = world
        .add_entity(EntityDraft {
            name: "Boulder".into(),
            position: [FLAT_AT[0] - 3.0, 1.0, FLAT_AT[2]],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: BOULDER,
                    solid: true,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(BOULDER_KG)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    // The driver away from the boulder's path.
    let driver = common::add_character(
        &mut world,
        [
            FLAT_AT[0] + DRIVER_EXIT[0],
            0.0,
            FLAT_AT[2] + DRIVER_EXIT[2] + 2.0,
        ],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    parked_by_its_driver(&mut sim, vehicle, driver, 30);
    sim.exit(driver).unwrap();
    assert!(sim.parking_brake(vehicle).unwrap());
    let stood = pose(&sim, vehicle);
    // The boulder is thrown at the car's side.
    sim.impulse_body(boulder, [BOULDER_KG * SPEED_MPS, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    let mut farthest = 0.0_f64;
    for _ in 0..240 {
        sim.step(1);
        let (moved, _) = between(stood, pose(&sim, vehicle));
        farthest = farthest.max(moved);
    }
    assert!(
        farthest > 10.0 * PARKED_MOVE_M,
        "the boulder pushed the parked car {farthest} m: the brake holds what stands alone, not against what touches it"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_driver_put_out_of_its_seat_puts_the_parking_brake_on() {
    // Its seat taken from under it by a change of the vehicle while it sits there.
    let (mut sim, vehicle, driver) = flat_scene(Some(brakes()));
    parked_by_its_driver(&mut sim, vehicle, driver, 30);
    let mut next = sim.world().clone();
    let entity = next.entity_mut(vehicle).unwrap();
    let Component::Vehicle(mut component) = entity.remove_component("vehicle").unwrap() else {
        panic!("a vehicle");
    };
    component.seats.clear();
    entity.set_component(Component::Vehicle(component));
    sim.replace_world(next).unwrap();
    assert_eq!(sim.seated(driver), None, "its seat is gone");
    assert!(
        sim.parking_brake(vehicle).unwrap(),
        "put out of the driver's seat, the brake came on as it does for one who gets out"
    );
    // The vehicle gone: nothing is left to be on the brake.
    let mut next = sim.world().clone();
    next.remove_entity(vehicle);
    sim.replace_world(next).unwrap();
    assert!(matches!(
        sim.parking_brake(vehicle),
        Err(SimError::NoVehicle(_))
    ));
}
