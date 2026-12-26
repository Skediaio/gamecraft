//! Seats in the simulation (`docs/design/physics.md`, *Seats*): a character takes the
//! nearest free seat in reach and follows it; what is refused is refused by name; a driver's
//! input drives and is refused on foot; leaving stands the character on free ground or says
//! why; a press of `interact` does both; an order that drives brings the vehicle to its point
//! (`docs/design/ai.md`, *Driving*); a vehicle that goes takes its riders out; and seats are
//! in the state hash only while one is in use.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::Portable;
use gamecraft_sim::{
    DRIVE_ARRIVE_M, DRIVE_GIVE_UP_S, DT, EventKind, Input, Posture, Seated, Sim, VehicleInput,
};
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Seat, Shape, ShapeKind, Vehicle, Wheel,
};

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
/// The spring of the tests' wheels: the defaults, a rest length of 0.3 m and a radius of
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
/// Where the car stands: facing north (-z).
const CAR_AT: [f64; 3] = [0.0, START_Y, 100.0];
/// The characters: one beside the driver's seat, one a little further from the passenger's,
/// one out of reach.
const DRIVER_AT: [f64; 3] = [-1.6, GROUND, 99.5];
const PASSENGER_AT: [f64; 3] = [1.6, GROUND, 97.5];
const FAR_AT: [f64; 3] = [6.0, GROUND, 99.5];

/// A car with two seats, the driver's on the left: the box with a body, the vehicle whose
/// steering wheels are in front (the entity's -z) and driven wheels behind.
fn seats_car(world: &mut gamecraft_world::World, name: &str, position: [f64; 3]) -> EntityId {
    let seat = |id: &str, role: &str, at: [f64; 3], exit: [f64; 3]| Seat {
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
    };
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
            name: name.into(),
            position,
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

/// A character of the scene.
fn person(world: &mut gamecraft_world::World, name: &str, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Character(Default::default())],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The scene: flat ground, the car with its two seats, and three characters. The simulation,
/// settled, and the ids.
fn scene() -> (Sim, EntityId, EntityId, EntityId, EntityId) {
    scene_with(DRIVER_AT)
}

/// The scene with the driver character at `driver_at`.
fn scene_with(driver_at: [f64; 3]) -> (Sim, EntityId, EntityId, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = seats_car(&mut world, "Car", CAR_AT);
    let driver = person(&mut world, "driver", driver_at);
    let passenger = person(&mut world, "passenger", PASSENGER_AT);
    let far = person(&mut world, "far", FAR_AT);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car, driver, passenger, far)
}

/// A solid box on the ground.
fn box_in(world: &mut gamecraft_world::World, centre: [f64; 3], size: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Box".into(),
            position: centre,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The seat's place in the world for a character on it: the car's base and the seat's offset.
fn on_seat(sim: &Sim, car: EntityId, who: EntityId, seat: [f64; 3]) -> bool {
    let base = common::pos(sim, car);
    let at = common::pos(sim, who);
    // A car under way pitches and rolls by a whisker: the seat's offset changes with it.
    (at[0] - base[0] - seat[0]).abs() < 1e-4 && (at[2] - base[2] - seat[2]).abs() < 1e-4
}

fn throttle(value: f64) -> Input {
    Input {
        throttle: value,
        ..Input::default()
    }
}

#[test]
fn a_character_takes_the_nearest_free_seat_in_reach_and_follows_it() {
    let (mut sim, car, driver, passenger, far) = scene();
    // Left out: the nearest free one. The one beside the driver's seat takes it.
    assert_eq!(sim.enter(driver, car, None).unwrap(), 0);
    assert_eq!(
        sim.seated(driver),
        Some(Seated {
            vehicle: car,
            index: 0
        })
    );
    assert_eq!(sim.occupant_of(car, 0), Some(driver));
    assert_eq!(sim.seat_occupants(car), vec![Some(driver), None]);
    // At the seat's place in the world, facing the car's way.
    assert!(
        on_seat(&sim, car, driver, DRIVER_SEAT),
        "{:?}",
        common::pos(&sim, driver)
    );
    assert_eq!(sim.world().entity(driver).unwrap().rotation_y_deg, 0.0);
    let events = sim.take_events();
    assert!(
        matches!(
            events.as_slice(),
            [event] if matches!(
                &event.kind,
                EventKind::Entered { who, target, seat }
                    if *who == driver && *target == car && seat == "driver"
            )
        ),
        "{events:?}"
    );
    // Out of reach: the nearest free seat is too far, and it says how far and how close.
    let why = sim.enter(far, car, None).unwrap_err().to_string();
    assert!(
        why.contains("nearest free seat \"passenger\"")
            && why.contains("5.6 m")
            && why.contains("3 m"),
        "{why}"
    );
    // The other one beside the car takes the passenger's seat: the nearest free one for it.
    assert_eq!(sim.enter(passenger, car, None).unwrap(), 1);
    assert!(on_seat(&sim, car, passenger, PASSENGER_SEAT));
    // All taken.
    let why = sim.enter(far, car, None).unwrap_err().to_string();
    assert!(
        why.contains("2 seats and all are taken") && why.contains(&format!("{driver}")),
        "{why}"
    );
    // It follows: the car drives off and both stay on their seats.
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 0.3,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    for _ in 0..120 {
        sim.step(1);
    }
    assert!(sim.vehicle(car).unwrap().speed_mps > 1.0);
    assert!(common::pos(&sim, car)[2] < 98.5, "the car went");
    assert!(on_seat(&sim, car, driver, DRIVER_SEAT));
    assert!(on_seat(&sim, car, passenger, PASSENGER_SEAT));
    // A seated character does not walk: asked to, it stays on its seat while the car rolls on.
    sim.set_input(driver, common::walk(90.0)).unwrap();
    sim.set_input(passenger, common::walk(270.0)).unwrap();
    for _ in 0..30 {
        sim.step(1);
    }
    assert!(on_seat(&sim, car, driver, DRIVER_SEAT));
    assert!(on_seat(&sim, car, passenger, PASSENGER_SEAT));
    // Who sits where is read back.
    assert_eq!(sim.occupant_of(car, 1), Some(passenger));
    assert_eq!(sim.seated(far), None);
}

#[test]
fn a_seat_is_refused_by_name_with_the_nearest_valid_value() {
    let (mut sim, car, driver, passenger, far) = scene();
    // An unknown id: the seats it has.
    let why = sim
        .enter(driver, car, Some("pilot"))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("\"pilot\"") && why.contains("\"driver\", \"passenger\""),
        "{why}"
    );
    // Taken by the one in it: who, and the free ones.
    sim.enter(driver, car, Some("driver")).unwrap();
    let why = sim
        .enter(passenger, car, Some("driver"))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("taken by entity") && why.contains("free seats are \"passenger\""),
        "{why}"
    );
    // Out of reach: the seat, the distance and the reach.
    let why = sim
        .enter(far, car, Some("passenger"))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("seat \"passenger\"") && why.contains("enter_reach_m"),
        "{why}"
    );
    // Already seated.
    let why = sim
        .enter(driver, car, Some("passenger"))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("already sits in seat \"driver\"") && why.contains("vehicle.exit"),
        "{why}"
    );
    // Not a vehicle; a vehicle without seats.
    assert!(matches!(
        sim.enter(far, passenger, None),
        Err(gamecraft_sim::SimError::NotAVehicle(_))
    ));
    let mut world = sim.world().clone();
    let bare = seats_car(&mut world, "Bare", [0.0, START_Y, 50.0]);
    // The same car without seats.
    world
        .entity_mut(bare)
        .unwrap()
        .set_component(Component::Vehicle(Vehicle::on(vec![
            Wheel::at([0.8, 0.0, -1.3]),
            Wheel {
                drive: true,
                ..Wheel::at([0.8, 0.0, 1.3])
            },
        ])));
    sim.replace_world(world).unwrap();
    let why = sim.enter(far, bare, None).unwrap_err().to_string();
    assert!(
        why.contains("has no seats") && why.contains("vehicle.set"),
        "{why}"
    );
    // Leaving a seat nobody is in.
    let why = sim.exit(far).unwrap_err().to_string();
    assert!(why.contains("sits in no seat"), "{why}");
}

#[test]
fn a_driver_drives_with_its_input_which_is_refused_on_foot() {
    let (mut sim, car, driver, passenger, _) = scene();
    // On foot: the field is refused.
    let why = sim
        .set_input(driver, throttle(0.5))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("sits in no seat") && why.contains("`throttle`"),
        "{why}"
    );
    assert!(sim.input(driver).is_none(), "nothing was stored");
    // Seated as the driver: out of range is refused by name.
    sim.enter(driver, car, Some("driver")).unwrap();
    let why = sim
        .set_input(
            driver,
            Input {
                steer: 1.5,
                ..Input::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(why.contains("`steer`") && why.contains("-1 to 1"), "{why}");
    // In range: stored, in the state hash, and it drives the car as the vehicle's own input does.
    let still = sim.state_hash();
    sim.set_input(driver, throttle(1.0)).unwrap();
    let going = sim.state_hash();
    assert_ne!(
        still, going,
        "a seated driver's throttle is in the state hash"
    );
    // A passenger's throttle drives nothing: refused.
    sim.enter(passenger, car, Some("passenger")).unwrap();
    let why = sim
        .set_input(passenger, throttle(1.0))
        .unwrap_err()
        .to_string();
    assert!(why.contains("no driver's seat"), "{why}");
    sim.exit(passenger).unwrap();
    let (mut reference, reference_car) = reference_car();
    reference
        .set_vehicle_input(
            reference_car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::default()
            },
        )
        .unwrap();
    for _ in 0..120 {
        sim.step(1);
        reference.step(1);
    }
    let mine = sim.vehicle(car).unwrap();
    let theirs = reference.vehicle(reference_car).unwrap();
    assert!(mine.speed_mps > 2.0, "{mine:?}");
    assert!(
        (mine.speed_mps - theirs.speed_mps).abs() < 1e-9,
        "a driver's throttle is the vehicle's: {mine:?} vs {theirs:?}"
    );
    // The throttle goes when the character leaves its seat.
    sim.exit(driver).unwrap();
    assert_eq!(sim.input(driver).unwrap().throttle, 0.0);
}

/// The same car without seats, driven by the vehicle's own input: what a driver's throttle
/// must match.
fn reference_car() -> (Sim, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = seats_car(&mut world, "Car", CAR_AT);
    world
        .entity_mut(car)
        .unwrap()
        .set_component(Component::Vehicle(Vehicle::on(vec![
            Wheel {
                steer: true,
                ..Wheel::at([-0.8, 0.0, -WHEELBASE_M / 2.0])
            },
            Wheel {
                steer: true,
                ..Wheel::at([0.8, 0.0, -WHEELBASE_M / 2.0])
            },
            Wheel {
                drive: true,
                ..Wheel::at([-0.8, 0.0, WHEELBASE_M / 2.0])
            },
            Wheel {
                drive: true,
                ..Wheel::at([0.8, 0.0, WHEELBASE_M / 2.0])
            },
        ])));
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car)
}

#[test]
fn leaving_a_seat_stands_the_character_on_free_ground_or_says_why() {
    let (mut sim, car, driver, _, _) = scene();
    sim.enter(driver, car, Some("driver")).unwrap();
    // The seat's exit point, on the ground.
    let at = sim.exit(driver).unwrap();
    assert!((at[0] - DRIVER_EXIT[0]).abs() < 1e-6, "{at:?}");
    assert!(
        (at[2] - (CAR_AT[2] + DRIVER_EXIT[2])).abs() < 1e-6,
        "{at:?}"
    );
    assert!((at[1] - GROUND).abs() < 1e-6, "{at:?}");
    assert_eq!(sim.seated(driver), None);
    assert_eq!(common::pos(&sim, driver), at);
    assert_eq!(sim.occupant_of(car, 0), None);
    let events = sim.take_events();
    let names: Vec<&str> = events.iter().map(|event| event.kind.name()).collect();
    assert_eq!(names, ["entered", "exited"]);
    // It stands there: the ground has it.
    sim.step(30);
    assert!((common::pos(&sim, driver)[1] - GROUND).abs() < 1e-3);
    // Nothing free: a solid over the exit point and the ground around it.
    let mut world = sim.world().clone();
    box_in(&mut world, [-3.0, 1.5, 99.5], [3.0, 3.0, 6.0]);
    sim.replace_world(world).unwrap();
    sim.enter(driver, car, Some("driver")).unwrap();
    let why = sim.exit(driver).unwrap_err().to_string();
    assert!(
        why.contains("cannot leave seat \"driver\"") && why.contains("no free ground within 2.5 m"),
        "{why}"
    );
    assert!(sim.seated(driver).is_some(), "it stays in its seat");
    // The solid gone: it leaves.
    let mut world = sim.world().clone();
    let the_box = world.entities().find(|e| e.name == "Box").unwrap().id;
    world.remove_entity(the_box);
    sim.replace_world(world).unwrap();
    assert!(sim.exit(driver).is_ok());
    // A bounded drop: from a platform the exit point lies off, onto the ground below.
    let mut world = common::flat_world(GROUND);
    box_in(&mut world, [0.0, 0.5, 100.0], [2.5, 1.0, 8.0]);
    let high = seats_car(&mut world, "Car", [0.0, 1.0 + START_Y, 100.0]);
    let who = person(&mut world, "driver", [-1.6, 1.0, 99.5]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    sim.enter(who, high, Some("driver")).unwrap();
    let at = sim.exit(who).unwrap();
    assert!(
        (at[1] - GROUND).abs() < 1e-6,
        "a drop of a metre and a half is taken: {at:?}"
    );
}

/// A press of `interact` by `who`, which faces `yaw_deg`: whether the screen offered the
/// vehicle on the tick before, and whether it sits in one after.
fn offered_and_seated(sim: &mut Sim, who: EntityId, yaw_deg: f64) -> (bool, bool) {
    let turned = Input {
        yaw_deg,
        ..Input::default()
    };
    sim.set_input(who, turned.clone()).unwrap();
    sim.step(1);
    let offered = sim.reached_prompt(who).is_some();
    let interact = true;
    sim.set_input(who, Input { interact, ..turned }).unwrap();
    sim.step(1);
    (offered, sim.seated(who).is_some())
}

/// The way from `from` to `to` along the ground, degrees counter-clockwise from north.
fn yaw_to(from: [f64; 3], to: [f64; 3]) -> f64 {
    (from[0] - to[0]).patan2(from[2] - to[2]).to_degrees()
}

/// A lorry 8 m long, its cab's seats 3 m ahead of its middle: at the cab's door, looking at
/// it, the middle is out of reach and out of the way it faces, and the seat is neither.
#[test]
fn interact_at_the_cab_of_a_long_truck_gets_in() {
    let place = |who_at: [f64; 3], full: bool| {
        let mut world = common::flat_world(GROUND);
        let truck = seats_car(&mut world, "Truck", CAR_AT);
        let entity = world.entity_mut(truck).unwrap();
        for component in &mut entity.components {
            if let Component::Shape(shape) = component {
                shape.size = [2.4, 1.2, 8.0];
            }
        }
        let vehicle = entity.vehicle_mut().unwrap();
        for (index, wheel) in vehicle.wheels.iter_mut().enumerate() {
            wheel.position[2] = if index < 2 { -2.8 } else { 2.8 };
        }
        for seat in &mut vehicle.seats {
            seat.position[2] = -3.0;
            seat.exit = [seat.exit[0].signum() * 2.2, 0.0, -3.0];
        }
        let others =
            [[-3.0, GROUND, 97.0], [3.0, GROUND, 97.0]].map(|at| person(&mut world, "other", at));
        let who = person(&mut world, "driver", who_at);
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        if full {
            for (seat, other) in ["driver", "passenger"].into_iter().zip(others) {
                sim.set_input(other, Input::default()).unwrap();
                sim.enter(other, truck, Some(seat)).unwrap();
            }
        }
        (sim, who)
    };
    let door = [-2.2, GROUND, 97.0];
    let (mut sim, who) = place(door, false);
    assert_eq!(offered_and_seated(&mut sim, who, 270.0), (true, true));
    // With its back to the cab, and at the tail 7 m from it, there is nothing to get into.
    let (mut sim, who) = place(door, false);
    assert_eq!(offered_and_seated(&mut sim, who, 90.0), (false, false));
    let (mut sim, who) = place([-2.2, GROUND, 103.5], false);
    assert_eq!(offered_and_seated(&mut sim, who, 270.0), (false, false));
    // Every seat taken: nothing is offered.
    let (mut sim, who) = place(door, true);
    assert_eq!(offered_and_seated(&mut sim, who, 270.0), (false, false));
}

/// All round a small car, looking at its middle, at its seat and past it: whoever got in by its
/// middle being reached and faced still does, and the screen offers it exactly when the press
/// gets in.
#[test]
fn a_small_car_is_entered_from_where_it_was_and_the_prompt_says_so() {
    let (mut by_the_middle, mut entered, mut tried) = (0, 0, 0);
    for x in [-3.0_f64, -2.2, -1.4, 0.0, 1.4, 2.2, 3.0] {
        for z in [96.8_f64, 97.5, 98.5, 99.5, 100.5, 101.5, 102.5, 103.2] {
            // Not inside the car.
            if x.abs() < 1.35 && (z - 100.0).abs() < 2.45 {
                continue;
            }
            let at = [x, GROUND, z];
            let middle = yaw_to(at, CAR_AT);
            let mut seat = DRIVER_SEAT;
            seat[0] = if x > 0.0 { 0.4 } else { -0.4 };
            let seat = [CAR_AT[0] + seat[0], GROUND, CAR_AT[2] + seat[2]];
            for yaw in [
                middle,
                middle + 40.0,
                middle - 40.0,
                yaw_to(at, seat),
                middle + 180.0,
            ] {
                let mut world = common::flat_world(GROUND);
                seats_car(&mut world, "Car", CAR_AT);
                let who = person(&mut world, "driver", at);
                let mut sim = Sim::new(world).unwrap();
                sim.step(5);
                let to = |p: [f64; 3]| (p[0] - x).phypot(p[2] - z);
                let eye_over_the_roof = 1.62 - (START_Y + CAR[1]);
                let turned = (yaw - middle).rem_euclid(360.0);
                let before = to(CAR_AT).phypot(eye_over_the_roof) <= 2.99
                    && to(seat) <= 2.99
                    && !(44.9..=315.1).contains(&turned);
                let (offered, seated) = offered_and_seated(&mut sim, who, yaw);
                assert_eq!(offered, seated, "at {at:?} facing {yaw}");
                assert!(seated || !before, "at {at:?} facing {yaw}");
                tried += 1;
                by_the_middle += usize::from(before);
                entered += usize::from(seated);
            }
        }
    }
    println!("{tried} tried: {by_the_middle} by the middle, {entered} get in");
    assert!(
        by_the_middle > 40 && entered < tried,
        "{by_the_middle}, {entered}"
    );
}

#[test]
fn interact_beside_a_vehicle_enters_it_and_interact_while_seated_leaves_it() {
    let (mut sim, car, driver, _, _) = scene();
    // Facing the car, a press: the nearest free seat.
    sim.set_input(
        driver,
        Input {
            interact: true,
            yaw_deg: 270.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(
        sim.seated(driver),
        Some(Seated {
            vehicle: car,
            index: 0
        })
    );
    // Held down: one press, nothing more.
    sim.step(5);
    assert!(sim.seated(driver).is_some());
    // Let go and press again: it leaves.
    sim.set_input(driver, Input::default()).unwrap();
    sim.step(1);
    assert!(sim.seated(driver).is_some());
    sim.set_input(
        driver,
        Input {
            interact: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(sim.seated(driver), None);
    let names: Vec<&str> = sim
        .take_events()
        .iter()
        .map(|event| event.kind.name())
        .collect();
    assert_eq!(names, ["entered", "exited"]);
    // Nothing to leave to: the problem says so and the character stays. Let go, and in again.
    sim.set_input(driver, Input::default()).unwrap();
    sim.step(1);
    sim.set_input(
        driver,
        Input {
            interact: true,
            yaw_deg: 270.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert!(sim.seated(driver).is_some(), "it got in");
    let mut world = sim.world().clone();
    box_in(&mut world, [-3.0, 1.5, 99.5], [3.0, 3.0, 6.0]);
    sim.replace_world(world).unwrap();
    assert!(
        sim.seated(driver).is_some(),
        "the solid changed nothing to its seat"
    );
    sim.set_input(driver, Input::default()).unwrap();
    sim.step(1);
    sim.set_input(
        driver,
        Input {
            interact: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert!(sim.seated(driver).is_some(), "it cannot leave");
    let problems: Vec<String> = sim.problems().to_vec();
    assert!(
        problems.iter().any(|why| why.contains("cannot leave seat")),
        "{problems:?}"
    );
}

#[test]
fn an_order_that_drives_brings_the_vehicle_to_its_point_and_is_refused_by_name() {
    let (mut sim, car, driver, passenger, _) = scene();
    // On foot, a passenger, a bad speed, a bad point.
    let why = sim
        .set_drive(driver, Some([0.0, 80.0]), None)
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("sits in no seat") && why.contains("vehicle.enter"),
        "{why}"
    );
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.enter(passenger, car, Some("passenger")).unwrap();
    let why = sim
        .set_drive(passenger, Some([0.0, 80.0]), None)
        .unwrap_err()
        .to_string();
    assert!(why.contains("no driver's seat"), "{why}");
    let why = sim
        .set_drive(driver, Some([0.0, 80.0]), Some(-1.0))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("`speed_mps`") && why.contains("0 to 50"),
        "{why}"
    );
    let why = sim
        .set_drive(driver, Some([f64::NAN, 0.0]), None)
        .unwrap_err()
        .to_string();
    assert!(why.contains("`to`"), "{why}");
    assert!(sim.drive(driver).is_none(), "nothing was stored");
    // Straight ahead: 20 m north at the order's speed. It arrives and stops, within the
    // tolerance, and the brake stays on.
    sim.set_drive(driver, Some([0.0, 80.0]), None).unwrap();
    let mut arrived_at = None;
    for tick in 1..=60 * 20 {
        sim.step(1);
        if sim.drive(driver).unwrap().arrived {
            arrived_at = Some(tick);
            break;
        }
    }
    let arrived_at = arrived_at.expect("it arrives within 20 s");
    // 20 m from a standstill, accelerating: well under the 20 s it may take, well over the
    // 2.5 s going flat out would be.
    assert!((60 * 4..60 * 15).contains(&arrived_at), "{arrived_at}");
    let base = common::pos(&sim, car);
    let off = ((base[0] - 0.0) * (base[0] - 0.0) + (base[2] - 80.0) * (base[2] - 80.0)).sqrt();
    assert!(off <= DRIVE_ARRIVE_M, "{off} m off: {base:?}");
    assert!(sim.vehicle(car).unwrap().speed_mps.abs() <= 0.5);
    let ask = sim.input(driver).unwrap();
    assert_eq!((ask.throttle, ask.steer, ask.brake), (0.0, 0.0, 1.0));
    sim.step(120);
    assert!(sim.vehicle(car).unwrap().speed_mps.abs() < 0.1, "it stays");
    // The order ends: `to` left out.
    sim.set_drive(driver, None, None).unwrap();
    assert!(sim.drive(driver).is_none());
    // An input of the driver's own ends the order too.
    sim.set_drive(driver, Some([0.0, 60.0]), None).unwrap();
    sim.set_input(driver, throttle(0.0)).unwrap();
    assert!(sim.drive(driver).is_none());
    // A turn and a stop: a point off to the side.
    let before = common::pos(&sim, car);
    sim.set_drive(
        driver,
        Some([before[0] + 12.0, before[2] - 12.0]),
        Some(6.0),
    )
    .unwrap();
    let mut arrived_at = None;
    for tick in 1..=60 * 20 {
        sim.step(1);
        if sim.drive(driver).unwrap().arrived {
            arrived_at = Some(tick);
            break;
        }
    }
    assert!(arrived_at.is_some(), "it turns off to the side and arrives");
    let base = common::pos(&sim, car);
    let off = ((base[0] - before[0] - 12.0) * (base[0] - before[0] - 12.0)
        + (base[2] - before[2] + 12.0) * (base[2] - before[2] + 12.0))
        .sqrt();
    assert!(off <= DRIVE_ARRIVE_M, "{off} m off: {base:?}");
    // The same order twice: the same inputs, tick for tick.
    let (mut again, again_car, again_driver, _, _) = scene();
    again
        .enter(again_driver, again_car, Some("driver"))
        .unwrap();
    again
        .set_drive(again_driver, Some([0.0, 80.0]), None)
        .unwrap();
    let (mut first, first_car, first_driver, _, _) = scene();
    first
        .enter(first_driver, first_car, Some("driver"))
        .unwrap();
    first
        .set_drive(first_driver, Some([0.0, 80.0]), None)
        .unwrap();
    for _ in 0..300 {
        again.step(1);
        first.step(1);
        assert_eq!(
            again.input(again_driver).unwrap().throttle,
            first.input(first_driver).unwrap().throttle
        );
    }
    assert_eq!(again.state_hash(), first.state_hash());
}

#[test]
fn an_order_that_cannot_be_met_gives_up() {
    let mut world = common::flat_world(GROUND);
    // A wall across the way: the car stops at it, 7 m short of the point.
    box_in(&mut world, [0.0, 1.0, 90.0], [6.0, 2.0, 0.4]);
    let car = seats_car(&mut world, "Car", CAR_AT);
    let driver = person(&mut world, "driver", DRIVER_AT);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.set_drive(driver, Some([0.0, 80.0]), None).unwrap();
    let give_up_ticks = (DRIVE_GIVE_UP_S / DT) as u64;
    let mut gave_up_at = None;
    for tick in 1..=give_up_ticks + 600 {
        sim.step(1);
        if sim.drive(driver).unwrap().gave_up {
            gave_up_at = Some(tick);
            break;
        }
    }
    let gave_up_at = gave_up_at.expect("it gives up");
    assert!(gave_up_at > give_up_ticks, "{gave_up_at}");
    let ask = sim.input(driver).unwrap();
    assert_eq!((ask.throttle, ask.brake), (0.0, 1.0), "the brake stays on");
}

#[test]
fn a_vehicle_that_goes_takes_its_riders_out_and_so_does_a_seat_changed_under_one() {
    let (mut sim, car, driver, _, _) = scene();
    sim.enter(driver, car, Some("driver")).unwrap();
    let mut next = sim.world().clone();
    next.remove_entity(car);
    sim.replace_world(next).unwrap();
    assert_eq!(sim.seated(driver), None);
    // It stands where the seat put it, a hand's breadth up: the ground has it.
    sim.step(60);
    let at = common::pos(&sim, driver);
    assert!((at[1] - GROUND).abs() < 1e-3, "{at:?}");
    // A seat changed under its occupant: it stands where it was.
    let (mut sim, car, driver, _, _) = scene();
    sim.enter(driver, car, Some("driver")).unwrap();
    let mut next = sim.world().clone();
    let vehicle = next.entity_mut(car).unwrap();
    let Component::Vehicle(mut component) = vehicle.remove_component("vehicle").unwrap() else {
        panic!("a vehicle");
    };
    component.seats.remove(0);
    vehicle.set_component(Component::Vehicle(component));
    sim.replace_world(next).unwrap();
    assert_eq!(sim.seated(driver), None, "its seat is gone");
}

#[test]
fn seats_are_in_the_state_hash_only_while_a_seat_is_in_use() {
    let plain = || {
        let (mut sim, _, _, _, _) = scene();
        sim.step(10);
        sim.state_hash()
    };
    let seated = || {
        let (mut sim, car, driver, _, _) = scene();
        sim.enter(driver, car, Some("driver")).unwrap();
        sim.step(10);
        sim.state_hash()
    };
    assert_eq!(plain(), plain());
    assert_ne!(plain(), seated(), "who sits where is in the hash");
    // Seated and out again: the same as a world where the character always stood where it
    // came out.
    let (mut sim, car, driver, _, _) = scene();
    sim.enter(driver, car, Some("driver")).unwrap();
    let at = sim.exit(driver).unwrap();
    sim.step(60);
    let after = sim.state_hash();
    let (mut always, _, _, _, _) = scene_with(at);
    always.step(60);
    assert_eq!(after, always.state_hash(), "nothing of the seat remains");
}

#[test]
fn a_seat_without_a_door_is_reached_from_inside_only() {
    // (2026-12-08) The passenger's seat stands in for a gunner's on the roof: it has no door.
    // A character beside the car takes the nearest free seat with a door; naming the doorless
    // one is refused, naming the free seats that have one; and inside, the next seat reaches it.
    let mut world = common::flat_world(GROUND);
    let car = seats_car(&mut world, "Car", CAR_AT);
    world.entity_mut(car).unwrap().vehicle_mut().unwrap().seats[1].door = false;
    let driver = person(&mut world, "driver", PASSENGER_AT);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let refused = sim
        .enter(driver, car, Some("passenger"))
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("has no door") && refused.contains("\"driver\""),
        "{refused}"
    );
    // Without a seat id: the driver's, the one free seat with a door, though the doorless one
    // is nearer.
    sim.enter(driver, car, None).unwrap();
    assert_eq!(
        sim.seat_of(sim.seated(driver).unwrap()).unwrap().1.id,
        "driver"
    );
    let reached = sim.change_seat(driver, true).unwrap();
    assert_eq!(reached, "passenger", "reached from inside");
    // The driver's seat taken and the doorless one free: another character outside is told
    // so, and which seat is reached from inside.
    let mut world = sim.world().clone();
    let late = person(&mut world, "late", DRIVER_AT);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(driver, car, None).unwrap();
    let refused = sim.enter(late, car, None).unwrap_err().to_string();
    assert!(
        refused.contains("every seat with a door is taken") && refused.contains("passenger"),
        "{refused}"
    );
}

/// The scene with the car turned to face `facing_deg` and its driver's seat given an `eye`.
fn scene_with_eye(eye: Option<[f64; 3]>, facing_deg: f64) -> (Sim, EntityId, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = seats_car(&mut world, "Car", CAR_AT);
    let entity = world.entity_mut(car).unwrap();
    entity.rotation_y_deg = facing_deg;
    entity.vehicle_mut().unwrap().seats.get_mut(0).unwrap().eye = eye;
    let driver = person(&mut world, "driver", DRIVER_AT);
    let passenger = person(&mut world, "passenger", PASSENGER_AT);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car, driver, passenger)
}

/// A seat with an `eye` (`docs/design/physics.md`, *Seats*): the player seated there has its
/// eyes where the seat says, in the world, as the vehicle is turned; in a seat without one,
/// and on foot, they are a standing body's over where it stands. Asking for them is no
/// simulation state: the state hash does not move.
#[test]
fn a_seated_player_s_eye_is_its_seat_s_eye_in_the_world() {
    let standing = |sim: &Sim, who: EntityId| {
        let e = sim.world().entity(who).unwrap();
        Posture::default().eye(e.position, e.rotation_y_deg, e.character().unwrap())
    };
    let eye = [0.25, 1.1, -0.4];
    let (mut sim, car, driver, passenger) = scene_with_eye(Some(eye), 90.0);
    // On foot: a standing body's eyes.
    let on_foot = standing(&sim, driver);
    assert_eq!(sim.eye(driver), Some(on_foot));
    assert_eq!(sim.seated_as_driver(driver), None);
    // A seat without an eye: the same, over the seat's base.
    sim.enter(passenger, car, Some("passenger")).unwrap();
    sim.step(2);
    assert_eq!(sim.eye(passenger), Some(standing(&sim, passenger)));
    assert_eq!(sim.seated_as_driver(passenger), Some(false));
    // The driver's seat with an eye: there, where the car stands and as it is turned.
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.step(2);
    let e = sim.world().entity(car).unwrap();
    let turn: gamecraft_math::DQuat = e.orientation().quaternion();
    let expected = gamecraft_math::DVec3::from_array(e.position)
        + turn * gamecraft_math::DVec3::from_array(eye);
    let seen = gamecraft_math::DVec3::from_array(sim.eye(driver).unwrap());
    assert!(
        (seen - expected).length() < 1.0e-9,
        "{seen:?} against {expected:?}"
    );
    let over_base = standing(&sim, driver)[1];
    assert!(
        (seen.y - over_base).abs() > 0.2,
        "not a standing body's eyes over the seat: {seen:?} against {over_base}"
    );
    assert_eq!(sim.seated_as_driver(driver), Some(true));
    // Asking is no simulation state: the hash is as it was, seated and on foot.
    let before = sim.state_hash();
    let _ = (
        sim.eye(driver),
        sim.seat_eye(driver),
        sim.seated_as_driver(driver),
    );
    assert_eq!(sim.state_hash(), before);
    // Out again: on foot.
    sim.exit(driver).unwrap();
    sim.step(2);
    assert_eq!(sim.eye(driver), Some(standing(&sim, driver)));
    let before = sim.state_hash();
    let _ = (
        sim.eye(driver),
        sim.seat_eye(driver),
        sim.seated_as_driver(driver),
    );
    assert_eq!(sim.state_hash(), before, "on foot too");
}
