//! The parking brake (`docs/design/vehicle-dynamics.md`, *The parking brake*): a vehicle
//! with a `brakes` block that nobody drives keeps its parking brake on. The last driver to
//! get out puts it on, and the vehicle stays where it was left: on a slope, under a
//! sideways push under its grip, and under the swing of a house on a ring over it, as the
//! reaction of an excavator's arm is. It goes when a driver gives throttle or works the
//! handbrake, by `set_parking_brake`, and is part of the state hash. The brake holds only
//! while its tyres can: over the slope their friction gives, on dry ground or on ice, the
//! vehicle slides as one on locked wheels, and is held again where it stops.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::{Orientation, Portable, deg_to_rad, rad_to_deg, wrap_deg_signed};
use gamecraft_sim::{DT, GRAVITY_MPS2, Input, Sim, SimError};
use gamecraft_world::limits::{
    TYRE_LOAD_SENSITIVITY_DEFAULT, TYRE_LONGITUDINAL_SHAPE_DEFAULT, TYRE_PEAK_FRICTION_DEFAULT,
    TYRE_REFERENCE_LOAD_DEFAULT_N, TYRE_SLIP_STIFFNESS_DEFAULT,
};
use gamecraft_world::{
    Body, Brakes, Component, EntityDraft, EntityId, MadeOf, Material, Seat, SeatPosture, Shape,
    ShapeKind, Surface, Vehicle, Wheel,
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
    car_facing(world, position, 0.0, pitch_deg, brakes)
}

/// [`car`], turned by `yaw_deg` about the up before it is pitched.
fn car_facing(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    yaw_deg: f64,
    pitch_deg: f64,
    brakes: Option<Brakes>,
) -> EntityId {
    car_on_body(
        world,
        position,
        yaw_deg,
        pitch_deg,
        Body::of_mass(MASS_KG),
        brakes,
    )
}

/// [`car_facing`] with the car's body given.
fn car_on_body(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    yaw_deg: f64,
    pitch_deg: f64,
    body: Body,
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
            rotation_y_deg: yaw_deg,
            pitch_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(body),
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
        clip: None,
        hands: None,
        steering_wheel: None,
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

// ---- The slide: the brake holds only while its tyres can (2026-12-22) -------------------

/// How far the face of a ramp runs along the slope, metres, and how thick the ramp is.
const RAMP_LENGTH_M: f64 = 14.0;
const RAMP_THICKNESS_M: f64 = 0.4;
/// How deep the low end of a ramp's face is under the flat ground, metres: a vehicle that
/// slides down the ramp runs onto the ground there, not off an edge.
const RAMP_BURIED_M: f64 = 0.3;
/// Where the ramps stand.
const RAMP_AT_Z: f64 = 100.0;
/// How far a car is set below the top of a ramp, to the middle of its wheels, metres.
const RAMP_START_M: f64 = 3.0;
/// How far the mass of the ramp scenes' car sits below the middle of its box, metres: 0.48 m
/// above the ground, where a racing saloon's is. With its mass in the middle of the box, 0.87 m
/// up, a car tips over the axle downhill of it beyond `atan(1.3 m / 0.87 m)`, 56 degrees; the
/// slope over its tyres' grip is 61.
const RAMP_CAR_MASS_LOW_M: f64 = 0.4;
/// Of the angle whose tangent is the tyres' friction: under it a slope holds the car, over
/// it the car slides.
const HELD_SLOPE_SHARE: f64 = 0.6;
const SLIDING_SLOPE_SHARE: f64 = 1.3;
/// How long a slide is given before its speed is read: a second, from the tick the car stood
/// on its wheels.
const SLIDE_TICKS: u32 = 60;
/// How long a car set down on its wheels is given to settle on its springs before the slope
/// it holds is read: half a second. Its tyres carry almost nothing in the first ticks, and a
/// tyre holds what it carries: on a slope its tyres can hold it creeps a few centimetres
/// until the springs take its weight ([`SETTLE_CREEP_M`]), and from then stands still to the
/// bit.
const SETTLE_TICKS: u32 = 30;
/// How far the car may creep down a slope its tyres hold while its springs take its weight.
const SETTLE_CREEP_M: f64 = 0.1;
/// How far the slide's speed may be from the closed form, a share of it. The closed
/// form is a locked tyre's slide at full slip from a standstill; the real one starts from
/// tyres that wind up like springs over their first few millimetres, and under 1 m/s a
/// tyre's slip is measured against 1 m/s (`SLIP_SPEED_MIN_MPS`), so it gives more than the
/// slide's share: both make it a little slower than the form.
const SLIDE_TOLERANCE: f64 = 0.15;

/// The friction of the tests' car's tyres where each of its four wheels carries a quarter of
/// its weight on a slope of `slope_deg`, on a surface that leaves them `share` of their grip
/// (`GripModel::friction`): the peak at the reference load, more under it by the load
/// sensitivity.
fn friction_on(slope_deg: f64, share: f64) -> f64 {
    let load_n = MASS_KG * GRAVITY_MPS2 * deg_to_rad(slope_deg).pcos() / 4.0;
    let over = (load_n / TYRE_REFERENCE_LOAD_DEFAULT_N - 1.0).clamp(-1.0, 2.0);
    share * TYRE_PEAK_FRICTION_DEFAULT * (1.0 - TYRE_LOAD_SENSITIVITY_DEFAULT * over)
}

/// The slope, degrees, at `k` times the angle whose tangent is the friction of the tests'
/// car's tyres on a surface that leaves them `share` of their grip. The friction follows the
/// load and the load follows the slope, so it is stepped into place.
fn slope_at(k: f64, share: f64) -> f64 {
    let mut slope = rad_to_deg(k * (share * TYRE_PEAK_FRICTION_DEFAULT).patan());
    for _ in 0..8 {
        slope = rad_to_deg(k * friction_on(slope, share).patan());
    }
    slope
}

/// The share of its peak a locked tyre of the tests' car keeps in a full slide: its force
/// curve at a slip of -1, the Magic Formula with the default shape and no curvature, its
/// stiffness the slip stiffness over the shape times its friction (`ForceCurve::new`).
fn slide_share(friction: f64) -> f64 {
    let stiffness = TYRE_SLIP_STIFFNESS_DEFAULT / (TYRE_LONGITUDINAL_SHAPE_DEFAULT * friction);
    (TYRE_LONGITUDINAL_SHAPE_DEFAULT * (-stiffness).patan())
        .psin()
        .abs()
}

/// The speed a locked-wheel slide down a slope of `slope_deg` gains in a second, m/s, with
/// the tyres giving `keeps` of their friction: `g (sin t - keeps mu cos t)`.
fn slide_mps(slope_deg: f64, friction: f64, keeps: f64) -> f64 {
    let angle = deg_to_rad(slope_deg);
    GRAVITY_MPS2 * (angle.psin() - keeps * friction * angle.pcos()) * f64::from(SLIDE_TICKS) * DT
}

/// The scene of the slide oracles: a ramp, a box `length_m` along a slope of `slope_deg` (up
/// the slope is towards -z) whose face runs under the flat ground before its low end, made of
/// `material` when given; and the car set down on its wheels near the top, level with the
/// slope and its nose down it, so that it slides as a car brakes locked: nose first, which is
/// the stable way (tail first, a car with its rear wheels locked swings them round). The
/// simulation, not yet stepped; the car; and the way down the slope.
fn ramp_scene(slope_deg: f64, length_m: f64, material: Option<&str>) -> (Sim, EntityId, [f64; 3]) {
    let angle = deg_to_rad(slope_deg);
    let uphill = [0.0, angle.psin(), -angle.pcos()];
    let over = [0.0, angle.pcos(), angle.psin()];
    let through = [
        0.0,
        0.5 * length_m * angle.psin() - RAMP_BURIED_M,
        RAMP_AT_Z,
    ];
    let downhill = [-uphill[0], -uphill[1], -uphill[2]];
    let mut world = common::flat_world(0.0);
    let mut ramp = vec![Component::Shape(Shape {
        kind: ShapeKind::Box,
        size: [4.0, RAMP_THICKNESS_M, length_m],
        solid: true,
        ..Shape::default()
    })];
    if let Some(material) = material {
        ramp.push(Component::Material(MadeOf {
            material: material.to_owned(),
        }));
        world.materials.insert(
            material.to_owned(),
            Material {
                resistance_mpa: 5.0,
                hard: false,
                ricochet_deg: 0.0,
                deflect_mrad_per_m: 0.0,
                density_kg_m3: None,
                spall: None,
                wear: None,
                effect: None,
            },
        );
    }
    world
        .add_entity(EntityDraft {
            name: "Ramp".into(),
            // A box stands on its base: its top face is the box's thickness above it.
            position: [
                through[0] - RAMP_THICKNESS_M * over[0],
                through[1] - RAMP_THICKNESS_M * over[1],
                through[2] - RAMP_THICKNESS_M * over[2],
            ],
            pitch_deg: slope_deg,
            components: ramp,
            ..EntityDraft::default()
        })
        .unwrap();
    let height = REST_M + RADIUS_M;
    // Up the face from its middle: half the face less the distance below its top.
    let from_middle = 0.5 * length_m - RAMP_START_M;
    let at = [
        through[0] + uphill[0] * from_middle + over[0] * height,
        through[1] + uphill[1] * from_middle + over[1] * height,
        through[2] + uphill[2] * from_middle + over[2] * height,
    ];
    let body = Body {
        centre_of_mass_offset_m: [0.0, -RAMP_CAR_MASS_LOW_M, 0.0],
        ..Body::of_mass(MASS_KG)
    };
    let vehicle = car_on_body(&mut world, at, 180.0, -slope_deg, body, Some(brakes()));
    let turned = world.entity(vehicle).unwrap().orientation();
    let up = turned.turn([0.0, 1.0, 0.0]);
    let nose = turned.turn([0.0, 0.0, -1.0]);
    let square = up[0] * over[0] + up[1] * over[1] + up[2] * over[2];
    let facing = nose[0] * downhill[0] + nose[1] * downhill[1] + nose[2] * downhill[2];
    assert!(
        square > 1.0 - 1.0e-9 && facing > 1.0 - 1.0e-9,
        "the car stands square on the slope ({square}) with its nose down it ({facing})"
    );
    (Sim::new(world).unwrap(), vehicle, downhill)
}

/// How fast the vehicle moves along `way`, m/s: negative up it.
fn speed_along(sim: &Sim, vehicle: EntityId, way: [f64; 3]) -> f64 {
    let v = sim.rigid_body(vehicle).unwrap().velocity_mps;
    v[0] * way[0] + v[1] * way[1] + v[2] * way[2]
}

/// Whether every wheel of the vehicle stands on something.
fn on_all_wheels(sim: &Sim, vehicle: EntityId) -> bool {
    sim.vehicle(vehicle).unwrap().wheels[..]
        .iter()
        .all(|wheel| wheel.contact)
}

/// Steps until the vehicle stands on all its wheels, as a car set down does: how many ticks
/// it took.
fn land(sim: &mut Sim, vehicle: EntityId) -> u32 {
    let mut taken = 0;
    while !on_all_wheels(sim, vehicle) {
        sim.step(1);
        taken += 1;
        assert!(taken < 120, "the car never landed on its wheels");
    }
    taken
}

/// Sets the car on its parking brake from before the first tick and lets it land, a second
/// before anything is read of its slide: the pose it had once it stood on its wheels.
fn parked_on_the_ramp(
    slope_deg: f64,
    length_m: f64,
    material: Option<&str>,
) -> (Sim, EntityId, [f64; 3], ([f64; 3], Orientation)) {
    let (mut sim, vehicle, downhill) = ramp_scene(slope_deg, length_m, material);
    sim.set_parking_brake(vehicle, true).unwrap();
    assert!(sim.parking_brake(vehicle).unwrap());
    let taken = land(&mut sim, vehicle);
    eprintln!(
        "on a slope of {slope_deg} degrees, on its wheels after {taken} tick(s), at {:.3} m/s down it",
        speed_along(&sim, vehicle, downhill)
    );
    let stood = pose(&sim, vehicle);
    (sim, vehicle, downhill, stood)
}

/// Steps a second from where the vehicle stood, reading the slide every ten ticks, and hands
/// over its speed down the slope at the end of it, how far it went and how it turned.
fn slide_for_a_second(
    sim: &mut Sim,
    vehicle: EntityId,
    downhill: [f64; 3],
    stood: ([f64; 3], Orientation),
) -> (f64, f64, f64) {
    for _ in 0..SLIDE_TICKS / 10 {
        ticks(sim, 10);
        let now = pose(sim, vehicle);
        eprintln!(
            "  {speed:.3} m/s down the slope, {moved:.3} m from where it stood",
            speed = speed_along(sim, vehicle, downhill),
            moved = between(stood, now).0
        );
    }
    let (moved, turned) = between(stood, pose(sim, vehicle));
    (speed_along(sim, vehicle, downhill), moved, turned)
}

#[test]
fn a_parked_vehicle_stays_on_a_slope_its_tyres_can_hold() {
    let slope = slope_at(HELD_SLOPE_SHARE, 1.0);
    // The pull along the slope against what the tyres give, for each kilogram: about half
    // (0.5; the angle is 0.6 of the friction's, and a tangent does not shrink with its
    // angle: `tan(0.6 atan(mu)) / mu`).
    let angle = deg_to_rad(slope);
    let pull = GRAVITY_MPS2 * angle.psin();
    let hold = friction_on(slope, 1.0) * GRAVITY_MPS2 * angle.pcos();
    assert!(
        pull < 0.55 * hold && pull > 0.45 * hold,
        "a slope of {slope} degrees pulls {pull} against {hold}"
    );
    let (mut sim, vehicle, _, landed) = parked_on_the_ramp(slope, RAMP_LENGTH_M, None);
    // It landed as any car does, on springs that carry nothing yet: until they take its
    // weight it creeps, and no further than a car settling does.
    ticks(&mut sim, SETTLE_TICKS);
    let crept = between(landed, pose(&sim, vehicle)).0;
    eprintln!(
        "on a slope of {slope:.1} degrees it crept {crept} m while its springs took its weight"
    );
    assert!(
        crept < SETTLE_CREEP_M,
        "on a slope its tyres hold it crept {crept} m while its springs took its weight"
    );
    // From where it stands then it stays.
    let stood = pose(&sim, vehicle);
    stays_where_it_was_left(
        &mut sim,
        vehicle,
        stood,
        &format!("on a slope of {slope:.1} degrees, under its tyres' grip"),
    );
}

#[test]
fn a_parked_vehicle_slides_down_a_slope_over_its_tyres_grip() {
    let slope = slope_at(SLIDING_SLOPE_SHARE, 1.0);
    let friction = friction_on(slope, 1.0);
    let keeps = slide_share(friction);
    // The pull over what the tyres give, for each kilogram: well over (1.68: the angle is
    // 1.3 times the friction's, and its tangent grows faster than the angle:
    // `tan(1.3 atan(mu)) / mu`).
    let angle = deg_to_rad(slope);
    let pull = GRAVITY_MPS2 * angle.psin();
    let hold = friction * GRAVITY_MPS2 * angle.pcos();
    assert!(
        pull > 1.6 * hold && pull < 1.75 * hold,
        "a slope of {slope} degrees pulls {pull} against {hold}"
    );
    // The closed form: a locked tyre slides with the share of its peak its curve gives a slip
    // of -1 (0.64 of it), not with its peak: that is the locked slide of step 2.
    let closed = slide_mps(slope, friction, keeps);
    let at_peak = slide_mps(slope, friction, 1.0);
    assert!(keeps > 0.5 && keeps < 0.8, "{keeps}");
    let (mut sim, vehicle, downhill, stood) = parked_on_the_ramp(slope, RAMP_LENGTH_M, None);
    let (speed, moved, turned) = slide_for_a_second(&mut sim, vehicle, downhill, stood);
    eprintln!(
        "slope {slope:.2} degrees, friction {friction:.4}: {speed:.3} m/s a second after it \
stood on its wheels; the closed form {closed:.3} with a slide keeping {keeps:.3} of the peak, \
{at_peak:.3} at the peak"
    );
    assert!(
        moved > 1.0,
        "over its tyres' grip the parked car slid {moved} m in a second"
    );
    assert!(
        (speed - closed).abs() <= SLIDE_TOLERANCE * closed,
        "a parked car on a slope of {slope:.1} degrees went {speed:.3} m/s a second after it \
stood on its wheels; the locked-wheel slide of the closed form {closed:.3} (the peak's \
friction {at_peak:.3})"
    );
    // A locked-wheel slide: on its wheels, nose first along the slope, its brake still on.
    assert!(on_all_wheels(&sim, vehicle), "it slid on its wheels");
    let v = sim.rigid_body(vehicle).unwrap().velocity_mps;
    let across = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    assert!(
        speed > 0.98 * across,
        "it slid along the slope: {speed} of {across} m/s"
    );
    assert!(
        turned < 5.0,
        "nose first it slid straight: it turned {turned} degrees"
    );
    assert!(sim.parking_brake(vehicle).unwrap(), "the brake is still on");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_parked_vehicle_that_is_held_sleeps_and_one_past_its_grip_slides_and_never_does() {
    // Held on the slope by its parking brake, it rests and sleeps, and costs nothing more.
    let slope = slope_at(HELD_SLOPE_SHARE, 1.0);
    let (mut sim, vehicle, _, _) = parked_on_the_ramp(slope, RAMP_LENGTH_M, None);
    let mut taken = 0;
    while !sim.vehicle(vehicle).unwrap().sleeping {
        sim.step(1);
        taken += 1;
        assert!(
            taken <= PARKED_TICKS,
            "held by its brake, it does not sleep"
        );
    }
    let slept = pose(&sim, vehicle);
    for tick in 1..=PARKED_TICKS {
        sim.step(1);
        assert_eq!(sim.tick_work().physics.wheel_casts, 0, "tick {tick}");
        assert_eq!(pose(&sim, vehicle), slept, "tick {tick}: it moved asleep");
    }
    assert!(sim.parking_brake(vehicle).unwrap(), "the brake is still on");
    // Let go, it wakes and rolls off.
    sim.set_parking_brake(vehicle, false).unwrap();
    sim.step(1);
    assert!(!sim.vehicle(vehicle).unwrap().sleeping, "let go, it wakes");
    ticks(&mut sim, SLIDE_TICKS);
    assert!(between(slept, pose(&sim, vehicle)).0 > 0.1, "it rolls off");

    // Past its tyres' grip, a little and well over: awake for as long as it slides.
    for share in [1.05, SLIDING_SLOPE_SHARE] {
        let slope = slope_at(share, 1.0);
        let (mut sim, vehicle, _, stood) = parked_on_the_ramp(slope, RAMP_LENGTH_M, None);
        for tick in 1..=2 * SLIDE_TICKS {
            sim.step(1);
            assert!(
                !sim.vehicle(vehicle).unwrap().sleeping,
                "{share} of its grip, tick {tick}: it sleeps"
            );
        }
        let moved = between(stood, pose(&sim, vehicle)).0;
        assert!(moved > 0.1, "{share} of its grip: it slid {moved} m");
    }
}

/// The car of the ramp with a load of its own mass bolted to it by a joint, on a layer of
/// its own so that the two do not touch: what the wheels carry is twice the chassis.
fn laden_by_a_joint_on_the_ramp(slope_deg: f64) -> (Sim, EntityId, [f64; 3]) {
    use gamecraft_world::{Collision, DEFAULT_LAYER, Joint, JointKind, Layers};
    let (sim, vehicle, downhill) = ramp_scene(slope_deg, RAMP_LENGTH_M, None);
    let mut world = sim.world().clone();
    world.physics = Some(Layers {
        layers: vec!["machine".to_owned()],
        ..Layers::default()
    });
    let machine = Collision {
        layer: Some("machine".to_owned()),
        collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
    };
    let car = world.entity_mut(vehicle).unwrap();
    car.components.push(Component::Collision(machine.clone()));
    let at = car.position;
    world
        .add_entity(EntityDraft {
            name: "Load".into(),
            position: at,
            rotation_y_deg: 180.0,
            pitch_deg: -slope_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: HOUSE,
                    ..Shape::default()
                }),
                Component::Body(Body {
                    centre_of_mass_offset_m: [0.0, -RAMP_CAR_MASS_LOW_M, 0.0],
                    ..Body::of_mass(MASS_KG)
                }),
                Component::Collision(machine),
                Component::Joint(Joint {
                    anchor: [0.0; 3],
                    other_anchor: Some([0.0; 3]),
                    ..Joint::to_entity(JointKind::Fixed(gamecraft_world::joint::Fixed {}), vehicle)
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.set_parking_brake(vehicle, true).unwrap();
    land(&mut sim, vehicle);
    (sim, vehicle, downhill)
}

/// The slope pulls everything the wheels carry, not the chassis alone: with a load of the
/// car's own mass jointed to it, the pull and the grip both double, so the car slides where
/// it slides without the load and stands where it stands without it.
#[test]
fn a_parked_vehicle_with_a_jointed_load_slides_and_holds_as_one_without() {
    let slope = slope_at(SLIDING_SLOPE_SHARE, 1.0);
    let (mut sim, vehicle, downhill) = laden_by_a_joint_on_the_ramp(slope);
    let stood = pose(&sim, vehicle);
    let (speed, moved, _) = slide_for_a_second(&mut sim, vehicle, downhill, stood);
    assert!(
        moved > 1.0 && speed > 1.0,
        "over its tyres' grip the laden car slid {moved} m in a second, to {speed} m/s"
    );
    assert!(sim.parking_brake(vehicle).unwrap(), "the brake is still on");
    // Stopped halfway, its tyres loaded, nothing keeps it there: it is under a locked tyre's
    // creep now, where the brake holds what its tyres can hold.
    sim.set_body_velocity(vehicle, [0.0; 3], [0.0; 3]).unwrap();
    let load = EntityId(vehicle.0 + 1);
    sim.set_body_velocity(load, [0.0; 3], [0.0; 3]).unwrap();
    let stood = pose(&sim, vehicle);
    let (speed, moved, _) = slide_for_a_second(&mut sim, vehicle, downhill, stood);
    assert!(
        moved > 0.5 && speed > 1.0,
        "stopped over its tyres' grip, the laden car slid {moved} m in a second, to {speed} m/s"
    );

    let slope = slope_at(HELD_SLOPE_SHARE, 1.0);
    let (mut sim, vehicle, _) = laden_by_a_joint_on_the_ramp(slope);
    // Twice the weight on the same springs: twice the time to settle.
    ticks(&mut sim, 4 * SETTLE_TICKS);
    let stood = pose(&sim, vehicle);
    stays_where_it_was_left(
        &mut sim,
        vehicle,
        stood,
        &format!("laden, on a slope of {slope:.1} degrees, under its tyres' grip"),
    );
}

#[test]
fn a_parked_vehicle_slides_on_ice_at_a_slope_dry_ground_holds_and_is_held_where_it_stops() {
    // The slope of the first oracle, which dry ground holds.
    let slope = slope_at(HELD_SLOPE_SHARE, 1.0);
    let ice = Surface::named("ice").unwrap();
    let friction = friction_on(slope, ice.friction);
    let closed = slide_mps(slope, friction, slide_share(friction));
    let angle = deg_to_rad(slope);
    let pull = GRAVITY_MPS2 * angle.psin();
    let dry = friction_on(slope, 1.0) * GRAVITY_MPS2 * angle.pcos();
    let on_ice = friction * GRAVITY_MPS2 * angle.pcos();
    assert!(
        pull < 0.55 * dry && pull > 4.0 * on_ice && closed > 1.0,
        "ice at {slope} degrees: the pull {pull}, dry ground holds {dry}, ice {on_ice}; closed \
form {closed}"
    );
    // The same ramp as the other oracles, of ice: the car slides its second on it, then runs
    // off its foot onto the dry ground below.
    let (mut sim, vehicle, downhill, stood) = parked_on_the_ramp(slope, RAMP_LENGTH_M, Some("ice"));
    let (speed, moved, _) = slide_for_a_second(&mut sim, vehicle, downhill, stood);
    eprintln!(
        "ice, slope {slope:.2} degrees, friction {friction:.4}: {speed:.3} m/s a second after it \
stood on its wheels; the closed form {closed:.3}"
    );
    assert!(
        moved > 0.5,
        "on ice the parked car slid {moved} m in a second down a slope dry ground holds"
    );
    assert!(
        (speed - closed).abs() <= SLIDE_TOLERANCE * closed,
        "on ice, a slope of {slope:.1} degrees, the parked car went {speed:.3} m/s a second \
after it stood on its wheels; the locked-wheel slide of the closed form {closed:.3}"
    );
    // Onto the dry ground: its locked tyres stop it, and where it stops it is held again.
    let foot = pose(&sim, vehicle).0[1];
    let mut taken = 0;
    while speed_along(&sim, vehicle, downhill).abs() > 1.0e-3
        || !on_all_wheels(&sim, vehicle)
        || pose(&sim, vehicle).0[1] > FLAT_AT[1] + 0.02
    {
        sim.step(1);
        taken += 1;
        assert!(taken < 600, "the car did not stop on the flat ground");
    }
    let rested = pose(&sim, vehicle);
    eprintln!(
        "stopped on the flat ground {taken} ticks later, {:.3} m below where it stood on the ice",
        foot - rested.0[1]
    );
    assert!(
        sim.parking_brake(vehicle).unwrap(),
        "the brake is still on where it stopped"
    );
    stays_where_it_was_left(
        &mut sim,
        vehicle,
        rested,
        "on the dry ground at the foot of an icy slope",
    );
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
