//! Who goes down at the wheel lets go of it (`docs/design/physics.md`, *Seats*, *A driver's
//! input*; 2026-12-28): from the tick a driver is down, dead or down and alive, its seat asks
//! nothing of its vehicle, as an empty seat asks: no throttle, no steering, no brake, no
//! handbrake, no clutch and no button; no actuator through its seat's controls; no parking
//! brake. The engine's drag and the ground slow the vehicle, and nothing brakes it. What the
//! seat held is let go, so who comes round again drives by a new input only. An order that
//! drives ends with a reason among the simulation's problems, and is refused for a driver
//! that is down. A gunner that is down asks nothing of its mount.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use crate::common;
use gamecraft_sim::{EventKind, Input, Sim, Treat};
use gamecraft_world::joint::{Revolute, RotaryActuator};
use gamecraft_world::{
    Band, Body, Character, Component, Container, EntityDraft, EntityId, FireMode, Health,
    Incapacitation, Item, Joint, JointKind, Launcher, RingMount, Seat, SeatControl, Shape,
    ShapeKind, Slot, Terrain, TerrainSource, Tracks, Treatment, TreatmentKind, Vehicle, Wheel,
    World,
};

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position, so
/// its top is 1.25 m up and a round 1.7 m up passes over it.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
/// The spring of the car's wheels: the defaults, a rest length of 0.3 m and a radius of
/// 0.35 m.
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
/// Where the car starts: its wheels just touching the ground, so nothing drops.
const START_Y: f64 = GROUND + REST_M + RADIUS_M;
const MASS_KG: f64 = 1200.0;
const WHEELBASE_M: f64 = 2.6;
/// The car's seats in its own frame: left and right in front, each leaving to its own side.
const DRIVER_SEAT: [f64; 3] = [-0.4, 0.0, -0.5];
const PASSENGER_SEAT: [f64; 3] = [0.4, 0.0, -0.5];
const DRIVER_EXIT: [f64; 3] = [-1.6, 0.0, -0.5];
const PASSENGER_EXIT: [f64; 3] = [1.6, 0.0, -0.5];
/// Where the car stands: at the origin, facing north (-z), so it drives towards -z.
const CAR_AT: [f64; 3] = [0.0, START_Y, 0.0];
const DRIVER_AT: [f64; 3] = [-1.6, GROUND, 0.5];
const OTHER_AT: [f64; 3] = [1.6, GROUND, 0.5];
/// The gun: 10 m west of the road, firing east. Its round leaves 1.7 m up: over the car's
/// box and through the chest of the one in the driver's seat, whose body stands over the
/// seat from 0.65 m to 2.45 m up.
const GUN_X: f64 = -10.0;
const GUN_HEIGHT_M: f64 = 1.7;
/// How fast the car is when the round comes: metres per second.
const AT_SPEED_MPS: f64 = 15.0;
/// How far before the gun's line the car reaches that speed: it is still accelerating there,
/// by a whisker.
const LINE_BEFORE_M: f64 = 2.0;
/// The car's way in a tick at that speed: the round fired between two ticks is met where the
/// step of the tick puts the driver.
const WAY_PER_TICK_M: f64 = AT_SPEED_MPS / 60.0;

/// A big flat plain without wind, 2 km square: a run at speed stays on it.
fn plain() -> World {
    let mut world = World::new("the dead driver's road", 2026_1228);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: GROUND },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world
}

/// A seat of the car.
fn seat(id: &str, role: &str, at: [f64; 3], exit: [f64; 3]) -> Seat {
    Seat {
        id: id.into(),
        role: role.into(),
        position: at,
        exit,
        yaw_deg: 0.0,
        camera: None,
        eye: None,
        door: true,
        weapons: true,
        posture: gamecraft_world::SeatPosture::Sit,
        cushion: None,
        feet: None,
        clip: None,
        hands: None,
        steering_wheel: None,
        mount: None,
        controls: Vec::new(),
    }
}

/// A car with a driver's seat on the left and a passenger's on the right at `at`: the box
/// with a body, the vehicle whose steering wheels are in front (the entity's -z) and driven
/// wheels behind. Its component is the caller's to change.
fn car_at(world: &mut World, at: [f64; 3]) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: at,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)],
                    seats: vec![
                        seat("driver", "driver", DRIVER_SEAT, DRIVER_EXIT),
                        seat("passenger", "passenger", PASSENGER_SEAT, PASSENGER_EXIT),
                    ],
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The block that leaves a character at 0 health down and alive for a minute, and brings
/// it back with half its health.
fn block() -> Incapacitation {
    Incapacitation {
        enabled: true,
        bleed_out_s: 60.0,
        revive_health: 0.5,
        die_above_damage: None,
    }
}

/// A health of 100, down and alive at 0 where `alive` says so, dead at once where it does
/// not.
fn health(alive: bool) -> Health {
    Health {
        max: 100.0,
        current: 100.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: alive.then(block),
    }
}

/// A character at `at` with `health` and, where `kit` is not empty, a container whose slot
/// `kit` holds them.
fn person(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    health: Health,
    kit: &[EntityId],
) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(health),
    ];
    if !kit.is_empty() {
        components.push(Component::Container(Container {
            slots: vec![Slot::named("kit")],
            ..Container::default()
        }));
    }
    let id = world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    for item in kit {
        world.stow(*item, id, "kit").unwrap();
    }
    id
}

/// A gun on a post at `at` that fires east: a round without spread, 1710 J at the muzzle,
/// that uses up the health of a body of 100 at once and stops in the first body it meets.
fn gun(world: &mut World, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: at,
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                ballistic_coefficient: 135.0,
                dispersion_mrad: 0.0,
                rate_s: 0.1,
                magazine: 30,
                reload_s: 2.5,
                damage_per_joule: 0.1,
                muzzle_height_m: GUN_HEIGHT_M,
                max_flight_s: 10.0,
                sound_range_m: 0.0,
                diameter_mm: Some(5.7),
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The scene: the plain, the car at the origin, the driver beside its door (`alive`: its
/// health goes down and alive at 0), and, where `line` is given, a gun beside the road at
/// that z. Settled. The simulation, the car, the driver and the gun.
fn scene(line: Option<f64>, alive: bool) -> (Sim, EntityId, EntityId, Option<EntityId>) {
    let mut world = plain();
    let car = car_at(&mut world, CAR_AT);
    let driver = person(&mut world, "driver", DRIVER_AT, health(alive), &[]);
    let gun = line.map(|z| gun(&mut world, [GUN_X, GROUND, z]));
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car, driver, gun)
}

/// An item that brings a character down and alive back with its block's share of its
/// health, in 2 s.
fn reviver(world: &mut World) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Reviver".into(),
            position: [20.0, GROUND, 20.0],
            components: vec![
                Component::Item(Item::default()),
                Component::Treatment(Treatment {
                    kind: TreatmentKind::Revive,
                    applies_to: None,
                    duration_s: 2.0,
                    stop_share: None,
                    function_share: None,
                    health_per_s: None,
                    blood_ml_per_s: None,
                    up_to: None,
                    revive_health: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// [`scene`] with a medic beside the other door, carrying a reviver in its kit: the
/// simulation, the car, the driver, the medic and the gun.
fn scene_with_medic(line: Option<f64>) -> (Sim, EntityId, EntityId, EntityId, Option<EntityId>) {
    let mut world = plain();
    let car = car_at(&mut world, CAR_AT);
    let driver = person(&mut world, "driver", DRIVER_AT, health(true), &[]);
    let reviver = reviver(&mut world);
    let medic = person(&mut world, "medic", OTHER_AT, health(false), &[reviver]);
    let gun = line.map(|z| gun(&mut world, [GUN_X, GROUND, z]));
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car, driver, medic, gun)
}

/// A command between two ticks takes the character's health, as `entity.set_component`
/// does: dead at once where `with_block` is `None`, down and alive with it.
fn down_by_a_command(sim: &mut Sim, who: EntityId, with_block: Option<Incapacitation>) {
    let mut world = sim.world().clone();
    let health = world.entity_mut(who).unwrap().health_mut().unwrap();
    health.current = 0.0;
    health.incapacitation = with_block;
    sim.replace_world(world).unwrap();
}

fn throttle(value: f64) -> Input {
    Input {
        throttle: value,
        ..Input::default()
    }
}

fn speed(sim: &Sim, car: EntityId) -> f64 {
    sim.vehicle(car).unwrap().speed_mps
}

/// Where the driver's seat is when the car reaches [`AT_SPEED_MPS`]: the gun stands
/// [`LINE_BEFORE_M`] before it, further along the way. The same on every run.
fn line() -> f64 {
    let (mut sim, car, driver, _) = scene(None, false);
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.set_input(driver, throttle(1.0)).unwrap();
    while speed(&sim, car) < AT_SPEED_MPS {
        sim.step(1);
    }
    common::pos(&sim, driver)[2] - LINE_BEFORE_M
}

/// Steps the car, the driver's throttle held, until its seat is at the gun's line: a round
/// fired now is met where the step of the tick puts the driver, a quarter of a metre on.
/// How fast the car is then.
fn drive_to_the_line(sim: &mut Sim, car: EntityId, driver: EntityId, line: f64) -> f64 {
    let mut ticks = 0u32;
    while speed(sim, car) < AT_SPEED_MPS {
        sim.step(1);
        ticks += 1;
        assert!(ticks < 1200, "the car never reached {AT_SPEED_MPS} m/s");
    }
    while common::pos(sim, driver)[2] > line + WAY_PER_TICK_M {
        sim.step(1);
        ticks += 1;
        assert!(ticks < 2400, "the car never came to the gun's line");
    }
    speed(sim, car)
}

/// The speeds of the car over the next `ticks` ticks, one a tick.
fn speeds(sim: &mut Sim, car: EntityId, ticks: u32) -> Vec<f64> {
    (0..ticks)
        .map(|_| {
            sim.step(1);
            speed(sim, car)
        })
        .collect()
}

/// What the wheels of the car are asked: the most any is driven forwards, and the most any
/// is braked. A drive torque under 0 is the engine dragging through a drivetrain (a car in
/// gear with nobody on the throttle): the engine's own braking, not a seat's ask.
fn asked_of_the_wheels(sim: &Sim, car: EntityId) -> (f64, f64) {
    let state = sim.vehicle(car).unwrap();
    let driven = state
        .wheels
        .iter()
        .map(|wheel| wheel.drive_torque_nm.max(0.0))
        .fold(0.0, f64::max);
    let braked = state
        .wheels
        .iter()
        .map(|wheel| wheel.brake_torque_nm)
        .fold(0.0, f64::max);
    (driven, braked)
}

/// The record of the driver asks nothing: every control is off, as a player who presses
/// nothing asks.
fn asks_nothing(sim: &Sim, driver: EntityId) {
    let asked = sim.input(driver).unwrap();
    assert!(asked.is_idle(), "what the seat held is let go: {asked:?}");
    assert_eq!(
        (
            asked.throttle,
            asked.steer,
            asked.brake,
            asked.handbrake,
            asked.clutch
        ),
        (0.0, 0.0, 0.0, 0.0, 0.0),
        "{asked:?}"
    );
    assert_eq!(asked.buttons(), [false; 3], "{asked:?}");
    assert!(asked.actions.values().all(|on| *on == 0.0), "{asked:?}");
}

/// How much the speeds of a coasting car may wobble up in the tick after its driver let
/// go: the springs and the tyres had settled under the throttle, and settle again without
/// it. Metres per second.
const SETTLE_WOBBLE_MPS: f64 = 0.05;

/// Whether `speeds` is a coast: the car was still gaining speed under the throttle of the
/// tick before the down, so its first tick is the floor; every tick after it goes no faster
/// than the one before beyond the settling's wobble, and a second on it is well slower.
fn coasts(speeds: &[f64]) -> bool {
    coasts_by(speeds, 0.2)
}

/// [`coasts`] with the loss a second must show, metres per second.
fn coasts_by(speeds: &[f64], lost_in_a_second: f64) -> bool {
    speeds
        .windows(2)
        .all(|pair| pair[1] < pair[0] + SETTLE_WOBBLE_MPS)
        && speeds[59] < speeds[0] - lost_in_a_second
}

fn same_speeds(mine: &[f64], theirs: &[f64]) -> bool {
    mine.len() == theirs.len() && mine.iter().zip(theirs).all(|(a, b)| (a - b).abs() < 1e-9)
}

#[test]
fn a_driver_shot_dead_at_the_wheel_lets_the_throttle_go_and_the_car_coasts_as_with_an_empty_seat() {
    let line = line();
    // The same run with the record let go where the round comes: what an empty seat asks.
    let reference = {
        let (mut sim, car, driver, _) = scene(Some(line), false);
        sim.enter(driver, car, Some("driver")).unwrap();
        sim.set_input(driver, throttle(1.0)).unwrap();
        drive_to_the_line(&mut sim, car, driver, line);
        // The tick the round comes in stepped the car as its driver was up; the one after
        // is the first the dead driver's seat asks nothing in, so the record is let go
        // before it and not before the one after it.
        sim.step(1);
        sim.set_input(driver, Input::default()).unwrap();
        sim.step(1);
        speeds(&mut sim, car, 120)
    };
    let (mut sim, car, driver, gun) = scene(Some(line), false);
    let gun = gun.expect("the scene has its gun");
    sim.enter(driver, car, Some("driver")).unwrap();
    // The record that never changes.
    sim.set_input(driver, throttle(1.0)).unwrap();
    let at_shot = drive_to_the_line(&mut sim, car, driver, line);
    assert!(
        (AT_SPEED_MPS..AT_SPEED_MPS + 1.0).contains(&at_shot),
        "the car goes 15 m/s when the round comes: {at_shot}"
    );
    let (driven, _) = asked_of_the_wheels(&sim, car);
    assert!(driven > 0.0, "the throttle reaches the wheels: {driven}");
    // A round from beside the road meets the driver in its seat and kills it at once.
    sim.fire(gun, Some(270.0), Some(0.0)).unwrap();
    sim.step(1);
    let events = sim.take_events();
    assert!(
        events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Down { target, .. } if *target == driver
        )),
        "the driver went down: {events:?}"
    );
    assert!(sim.is_dead(driver));
    // The tick it went down in stepped its vehicle as it was up. From the next tick its
    // seat asks nothing: what it held is let go and no wheel is driven or braked.
    sim.step(1);
    asks_nothing(&sim, driver);
    let (driven, braked) = asked_of_the_wheels(&sim, car);
    assert_eq!(
        (driven, braked),
        (0.0, 0.0),
        "nothing is asked of the wheels"
    );
    // The engine's drag and the ground slow it: nothing speeds it up, nothing brakes it.
    let mine = speeds(&mut sim, car, 120);
    assert!(coasts(&mine), "it coasts: {mine:?}");
    let (driven, braked) = asked_of_the_wheels(&sim, car);
    assert_eq!((driven, braked), (0.0, 0.0), "still nothing is asked");
    asks_nothing(&sim, driver);
    // As with an empty seat: the same speed to the bit, tick for tick.
    assert!(
        same_speeds(&mine, &reference),
        "a dead driver's car coasts as one nobody drives: {mine:?} against {reference:?}"
    );
    // A driver that stays up keeps its record: nothing is let go of a seat whose occupant
    // is up.
    let (mut sim, car, driver, _) = scene(None, false);
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.set_input(driver, throttle(0.4)).unwrap();
    sim.step(120);
    assert_eq!(sim.input(driver).unwrap().throttle, 0.4);
    assert!(!sim.world().entity(driver).unwrap().is_down());
}

#[test]
fn a_driver_down_and_alive_holds_nothing_and_drives_again_by_a_new_input_once_it_is_up() {
    let line = line();
    let (mut sim, car, driver, medic, gun) = scene_with_medic(Some(line));
    let gun = gun.expect("the scene has its gun");
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.enter(medic, car, Some("passenger")).unwrap();
    sim.set_input(driver, throttle(1.0)).unwrap();
    let at_shot = drive_to_the_line(&mut sim, car, driver, line);
    assert!(
        (AT_SPEED_MPS..AT_SPEED_MPS + 1.0).contains(&at_shot),
        "the car goes 15 m/s when the round comes: {at_shot}"
    );
    sim.fire(gun, Some(270.0), Some(0.0)).unwrap();
    sim.step(1);
    let events = sim.take_events();
    assert!(
        events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Down { target, .. } if *target == driver
        )),
        "the driver went down: {events:?}"
    );
    assert!(sim.downed(driver).is_some(), "down and alive on its clock");
    assert!(!sim.is_dead(driver));
    // From the next tick its seat asks nothing.
    sim.step(1);
    asks_nothing(&sim, driver);
    assert_eq!(asked_of_the_wheels(&sim, car), (0.0, 0.0));
    // A record given while it is down is not acted on, and does not stay: nothing is held
    // by a seat whose occupant is down.
    sim.set_input(driver, throttle(1.0)).unwrap();
    let mine = speeds(&mut sim, car, 60);
    assert!(coasts(&mine), "it goes on coasting: {mine:?}");
    assert_eq!(asked_of_the_wheels(&sim, car), (0.0, 0.0));
    asks_nothing(&sim, driver);
    // The medic beside it brings it round.
    sim.treat(medic, Treat::with_item(driver, None, "Reviver"))
        .unwrap();
    let mut revived = false;
    for _ in 0..60 * 4 {
        sim.step(1);
        revived |= sim.take_events().iter().any(|event| {
            matches!(
                &event.kind,
                EventKind::Revived { target, .. } if *target == driver
            )
        });
    }
    assert!(revived, "the medic revived the driver");
    assert!(!sim.world().entity(driver).unwrap().is_down());
    assert!(sim.seated(driver).is_some(), "it is up again in its seat");
    // Up again, it holds nothing of what it held: the old record does not drive it.
    let up = speed(&sim, car);
    let mine = speeds(&mut sim, car, 60);
    assert!(coasts(&mine), "it still coasts from {up}: {mine:?}");
    assert_eq!(asked_of_the_wheels(&sim, car), (0.0, 0.0));
    // A new input holds the wheel again.
    sim.set_input(driver, throttle(1.0)).unwrap();
    let before = speed(&sim, car);
    sim.step(1);
    let (driven, _) = asked_of_the_wheels(&sim, car);
    assert!(driven > 0.0, "the new record reaches the wheels: {driven}");
    let mine = speeds(&mut sim, car, 120);
    assert!(mine[119] > before + 1.0, "it drives again: {mine:?}");
}

#[test]
fn an_order_that_drives_ends_when_its_driver_goes_down_brakes_nothing_and_is_refused_afterwards() {
    let (mut sim, car, driver, _) = scene(None, true);
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.set_drive(driver, Some([0.0, -300.0]), Some(10.0))
        .unwrap();
    let mut ticks = 0;
    while speed(&sim, car) < 4.0 {
        sim.step(1);
        ticks += 1;
        assert!(ticks < 600, "the order never got the car going");
    }
    // A driver that is up keeps its order, tick after tick.
    assert!(sim.drive(driver).is_some());
    assert!(
        !sim.problems()
            .iter()
            .any(|why| why.contains("order to drive"))
    );
    // A command between two ticks takes the driver's health: down and alive.
    down_by_a_command(&mut sim, driver, Some(block()));
    assert!(sim.downed(driver).is_some());
    let at_down = speed(&sim, car);
    sim.step(1);
    // The order ended, and says why.
    assert!(
        sim.drive(driver).is_none(),
        "the order of a driver that is down ended"
    );
    let problems: Vec<String> = sim.problems().to_vec();
    assert!(
        problems.iter().any(|why| why.contains(&format!("{driver}"))
            && why.contains("order to drive")
            && why.contains("down")),
        "the reason is among the problems: {problems:?}"
    );
    // Nothing brakes the car: not the order's brake, not a parking brake. It coasts.
    sim.step(1);
    assert_eq!(asked_of_the_wheels(&sim, car), (0.0, 0.0));
    assert_eq!(sim.parking_brake(car), Ok(false));
    asks_nothing(&sim, driver);
    let mine = speeds(&mut sim, car, 120);
    assert!(
        mine.windows(2)
            .all(|pair| pair[1] < pair[0] + SETTLE_WOBBLE_MPS)
            && mine[119] < at_down - 0.2,
        "it coasts from {at_down}: {mine:?}"
    );
    assert_eq!(asked_of_the_wheels(&sim, car), (0.0, 0.0));
    // A new order for a driver that is down is refused by name.
    let why = sim
        .set_drive(driver, Some([0.0, -100.0]), None)
        .unwrap_err()
        .to_string();
    assert!(why.contains("is down") && why.contains("revive"), "{why}");
    assert!(sim.drive(driver).is_none());
}

/// The tracked vehicle of the tracks tests, a 30 t machine on two bands of five road wheels,
/// with a driver's seat in its cab, and a driver beside it. Settled.
fn tracked_scene() -> (Sim, EntityId, EntityId) {
    const MASS_KG: f64 = 30_000.0;
    const GAUGE_M: f64 = 2.5;
    const LENGTH_M: f64 = 4.2;
    const STATIONS: usize = 5;
    let mut world = plain();
    let mut wheels = Vec::new();
    for x in [-GAUGE_M / 2.0, GAUGE_M / 2.0] {
        for index in 0..STATIONS {
            wheels.push(Wheel {
                drive: true,
                ..Wheel::at([
                    x,
                    0.0,
                    (index as f64 - (STATIONS as f64 - 1.0) / 2.0) * (LENGTH_M / STATIONS as f64),
                ])
            });
        }
    }
    let band = |first: usize| Band {
        wheels: (first..first + STATIONS).collect(),
        length_m: LENGTH_M,
        width_m: 0.5,
        sprocket_radius_m: 0.3,
        ..Band::default()
    };
    let mut vehicle = Vehicle {
        tracks: Some(Tracks {
            left: band(0),
            right: band(STATIONS),
        }),
        ..Vehicle::on(wheels)
    };
    vehicle.engine_force_n = 176_000.0;
    vehicle.brake_force_n = 0.8 * MASS_KG * 9.81;
    vehicle.seats = vec![seat(
        "driver",
        "driver",
        [0.0, 0.5, -1.5],
        [-2.5, 0.0, -1.5],
    )];
    let tracked = world
        .add_entity(EntityDraft {
            name: "Tracked".into(),
            position: [0.0, REST_M + 0.3, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [3.0, 1.0, 5.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let driver = person(
        &mut world,
        "driver",
        [-2.5, GROUND, -1.5],
        health(false),
        &[],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    (sim, tracked, driver)
}

#[test]
fn a_tracked_vehicle_whose_driver_goes_down_is_driven_by_nothing() {
    // The same run with the record let go where the driver goes down: what an empty seat
    // asks.
    let reference = {
        let (mut sim, tracked, driver) = tracked_scene();
        sim.enter(driver, tracked, Some("driver")).unwrap();
        sim.set_input(driver, throttle(1.0)).unwrap();
        while speed(&sim, tracked) < 4.0 {
            sim.step(1);
        }
        sim.set_input(driver, Input::default()).unwrap();
        sim.step(1);
        speeds(&mut sim, tracked, 120)
    };
    let (mut sim, tracked, driver) = tracked_scene();
    sim.enter(driver, tracked, Some("driver")).unwrap();
    sim.set_input(driver, throttle(1.0)).unwrap();
    while speed(&sim, tracked) < 4.0 {
        sim.step(1);
    }
    down_by_a_command(&mut sim, driver, None);
    assert!(sim.is_dead(driver));
    sim.step(1);
    asks_nothing(&sim, driver);
    assert_eq!(asked_of_the_wheels(&sim, tracked), (0.0, 0.0));
    let mine = speeds(&mut sim, tracked, 120);
    assert!(coasts_by(&mine, 0.05), "nothing drives it: {mine:?}");
    assert!(
        same_speeds(&mine, &reference),
        "{mine:?} against {reference:?}"
    );
}

/// A box with a body of `mass_kg`, its base at `position`, with `more` after the shape and
/// the body.
fn box_body(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    at: [f64; 3],
    mass_kg: f64,
    more: Vec<Component>,
) -> EntityId {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(mass_kg)),
    ];
    components.extend(more);
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The car with a light boom over its right side, hinged to it about z, driven by an
/// actuator the driver's seat controls through its occupant's action `boom_up` (the
/// actuators tests' seat controls). Settled.
fn boom_scene() -> (Sim, EntityId, EntityId, EntityId) {
    let mut world = plain();
    let car = car_at(&mut world, CAR_AT);
    // 1.3 m up, so it clears the car's top (0.65 m up and 0.6 m high).
    let boom = box_body(
        &mut world,
        "Boom",
        [3.0, 0.3, 0.3],
        [1.5, 1.3, 0.0],
        100.0,
        vec![Component::Joint(Joint {
            anchor: [-1.5, 0.15, 0.0],
            other_anchor: Some([0.0, 0.8, 0.0]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: Some([-10.0, 60.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 30.0,
                        max_torque_nm: 2500.0,
                        accel_dps2: None,
                    }),
                }),
                car,
            )
        })],
    );
    world.entity_mut(car).unwrap().vehicle_mut().unwrap().seats[0].controls = vec![SeatControl {
        axis: "boom_up".into(),
        actuator: boom,
    }];
    let driver = person(&mut world, "driver", DRIVER_AT, health(false), &[]);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.step(30);
    (sim, car, driver, boom)
}

#[test]
fn a_tool_s_operator_that_goes_down_moves_its_actuator_no_more() {
    let (mut sim, car, driver, boom) = boom_scene();
    sim.enter(driver, car, Some("driver")).unwrap();
    let on = Input {
        actions: BTreeMap::from([("boom_up".to_owned(), 1.0)]),
        ..Input::default()
    };
    sim.set_input(driver, on).unwrap();
    sim.step(30);
    let moving = sim.actuator(boom).unwrap();
    assert!(
        (moving.target - 15.0).abs() < 1e-9,
        "the action moves it: {moving:?}"
    );
    // The operator goes down by a command between two ticks.
    down_by_a_command(&mut sim, driver, None);
    sim.step(1);
    let held = sim.actuator(boom).unwrap();
    assert_eq!(
        held.axis, 0.0,
        "the seat asks nothing of the actuator: {held:?}"
    );
    asks_nothing(&sim, driver);
    // The target goes no further: the boom stops where its seat let it.
    sim.step(90);
    let still = sim.actuator(boom).unwrap();
    assert_eq!(still.target, held.target, "{still:?} against {held:?}");
    assert_eq!(still.axis, 0.0);
}

/// The ring mount of the gunner's seat, whose launcher has fire modes and zeroes (the
/// mounts tests' mount).
fn mount() -> RingMount {
    RingMount {
        ring: "ring".into(),
        cradle: "cradle".into(),
        trunnion: [0.0, 1.1, 0.2],
        muzzle: [0.0, 1.2, -0.8],
        ring_axis: None,
        launcher: Launcher {
            muzzle_velocity_mps: 800.0,
            mass_kg: 0.0109,
            ballistic_coefficient: 199.6,
            dispersion_mrad: 0.0,
            magazine: 100,
            fire_modes: Some(vec![FireMode::Semi, FireMode::Auto]),
            zeros_m: Some(vec![100.0, 200.0, 300.0]),
            ..Launcher::default()
        },
        traverse: None,
        elevation: [-10.0, 60.0],
        traverse_deg_s: 30.0,
        elevation_deg_s: 20.0,
    }
}

/// The car with a gunner's seat that has the mount, and a gunner beside it. Settled.
fn gunner_scene() -> (Sim, EntityId, EntityId) {
    const GUNNER_SEAT: [f64; 3] = [0.4, 0.0, 0.2];
    const GUNNER_EXIT: [f64; 3] = [1.6, 0.0, 0.2];
    let mut world = plain();
    let car = car_at(&mut world, CAR_AT);
    let vehicle = world.entity_mut(car).unwrap().vehicle_mut().unwrap();
    vehicle.seats[1] = Seat {
        mount: Some(mount()),
        ..seat("gunner", "gunner", GUNNER_SEAT, GUNNER_EXIT)
    };
    let gunner = person(&mut world, "gunner", [1.6, GROUND, 0.2], health(false), &[]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car, gunner)
}

#[test]
fn a_gunner_that_is_down_asks_nothing_of_its_mount() {
    let (mut sim, car, gunner) = gunner_scene();
    sim.enter(gunner, car, Some("gunner")).unwrap();
    // Up: a press of `fire_mode` is the mount's.
    sim.set_input(
        gunner,
        Input {
            fire_mode: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let up = sim.mount(car, 1).unwrap();
    assert!(up.settings.is_some(), "the press stepped the mount: {up:?}");
    assert_eq!(up.settings.unwrap().mode, 1, "{up:?}");
    // The gunner goes down by a command between two ticks.
    down_by_a_command(&mut sim, gunner, None);
    // Its presses, its look and its fire are not the mount's: the ring stands, the mode and
    // the zero stay, nothing reloads and nothing fires.
    sim.set_input(
        gunner,
        Input {
            yaw_deg: 90.0,
            fire: true,
            fire_mode: true,
            zero_adjust: 1,
            reload: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(30);
    let down = sim.mount(car, 1).unwrap();
    assert_eq!(down.settings, up.settings, "{down:?} against {up:?}");
    assert!(!down.magazine.reloading, "{down:?}");
    assert_eq!(down.magazine.left, up.magazine.left, "{down:?}");
    assert!(
        (down.bearing_deg - up.bearing_deg).abs() < 1e-9
            && (down.elevation_deg - up.elevation_deg).abs() < 1e-9,
        "the look of one that is down turns nothing: {down:?}"
    );
    asks_nothing(&sim, gunner);
}

/// The generic heavy 4x4 of the drive tests, with its five seats, on its asphalt: its
/// drivetrain, its brakes with a parking brake and its lockable transfer case are the
/// engine's own. Settled on its wheels. The simulation, the car and a driver beside its
/// door.
fn four_by_four() -> (Sim, EntityId, EntityId) {
    use crate::drive::{add_vehicle, define_material, seats};
    let mut world = World::new("test", 7);
    world.terrain = Some(Terrain {
        size_m: 8192.0,
        cell_m: 64.0,
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    define_material(&mut world, "asphalt");
    // The centre of mass 1.05 m up, the mounts 0.654 m below it, the strut's rest 0.3 m
    // and the tyre's radius 0.47 m (the drive tests' numbers).
    let on_wheels = 1.05 - 0.654 - 0.3 + 0.47;
    let car = add_vehicle(&mut world, [0.0, on_wheels, 0.0], 0.0);
    world.entity_mut(car).unwrap().vehicle_mut().unwrap().seats = seats();
    let driver = person(
        &mut world,
        "driver",
        [-2.2, GROUND, -0.9],
        health(false),
        &[],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(180);
    (sim, car, driver)
}

/// The 4x4 with its driver seated and the car at [`AT_SPEED_MPS`] one tick on: the throttle
/// held, and the transfer case's differential locked by a press let go again. The
/// simulation, the car, the driver and the car's speed.
fn four_by_four_at_speed() -> (Sim, EntityId, EntityId, f64) {
    let (mut sim, car, driver) = four_by_four();
    sim.enter(driver, car, Some("driver")).unwrap();
    // The throttle held, and the differential of the transfer case locked by a press.
    sim.set_input(
        driver,
        Input {
            throttle: 1.0,
            diff_lock: true,
            ..Input::default()
        },
    )
    .unwrap();
    while speed(&sim, car) < AT_SPEED_MPS {
        sim.step(1);
    }
    sim.set_input(driver, throttle(1.0)).unwrap();
    sim.step(1);
    let at = speed(&sim, car);
    (sim, car, driver, at)
}

#[test]
fn a_4x4_whose_driver_goes_down_coasts_on_its_engine_with_no_brake_and_no_parking_brake() {
    // The same run with the record let go where the driver goes down: what an empty seat
    // asks, two ticks on (the tick of the down's end and the one a press comes in are the
    // dead driver's own).
    let reference = {
        let (mut sim, car, driver, _) = four_by_four_at_speed();
        sim.set_input(driver, Input::default()).unwrap();
        speeds(&mut sim, car, 120)
    };
    let (mut sim, car, driver, at_down) = four_by_four_at_speed();
    let state = sim.vehicle(car).unwrap();
    assert_eq!(
        state.drivetrain.as_ref().unwrap().locked,
        vec![false, false, true],
        "the press locked the transfer case"
    );
    assert!(state.drivetrain.as_ref().unwrap().engine_torque_nm > 0.0);
    assert!(at_down >= AT_SPEED_MPS, "{at_down}");
    // The driver goes down by a command between two ticks.
    down_by_a_command(&mut sim, driver, None);
    assert!(sim.is_dead(driver));
    sim.step(1);
    asks_nothing(&sim, driver);
    // No parking brake comes on for it, and no wheel is braked.
    assert_eq!(sim.parking_brake(car), Ok(false));
    assert_eq!(asked_of_the_wheels(&sim, car), (0.0, 0.0));
    // The engine drags at a closed throttle: nothing drives the wheels.
    let state = sim.vehicle(car).unwrap();
    assert!(
        state.drivetrain.as_ref().unwrap().engine_torque_nm <= 0.0,
        "the engine brakes: {:?}",
        state.drivetrain
    );
    // A press while it is down is not the vehicle's: the lock stays as it was.
    sim.set_input(
        driver,
        Input {
            diff_lock: true,
            handbrake: 1.0,
            clutch: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let state = sim.vehicle(car).unwrap();
    assert_eq!(
        state.drivetrain.as_ref().unwrap().locked,
        vec![false, false, true]
    );
    assert_eq!(asked_of_the_wheels(&sim, car), (0.0, 0.0));
    asks_nothing(&sim, driver);
    assert_eq!(sim.parking_brake(car), Ok(false));
    // It coasts on the engine's drag and the ground, as with an empty seat.
    let mine = speeds(&mut sim, car, 118);
    assert!(
        mine.windows(2)
            .all(|pair| pair[1] < pair[0] + SETTLE_WOBBLE_MPS)
            && mine[117] < at_down,
        "it coasts from {at_down}: {mine:?}"
    );
    assert_eq!(asked_of_the_wheels(&sim, car), (0.0, 0.0));
    assert_eq!(sim.parking_brake(car), Ok(false));
    assert_eq!(mine.len(), reference.len() - 2);
    assert!(
        same_speeds(&mine, &reference[2..]),
        "a dead driver's car coasts as one nobody drives: {:?} against {:?}",
        &mine[..6],
        &reference[2..8]
    );
}
