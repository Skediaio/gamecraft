//! A kept world keeps who sits in which seat (`docs/design/physics.md`, *Seats*, since
//! 2026-12-20): a run kept with `Sim::into_world` writes each seated character's seat into
//! the document, and a new start seats the characters where they were, posed and seen from
//! their seats as before, at rest; their input drives at once. A world without a kept seat
//! writes the text it always did. A character that joins a running world takes the seat its
//! document names; one in it keeps the seat the run gave it.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::{Input, Seated, Sim};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Seat, SeatTaken, Shape, ShapeKind, Vehicle,
    Wheel, World,
};

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
/// Where the car starts: its wheels just touching the ground, so nothing drops.
const START_Y: f64 = GROUND + REST_M + RADIUS_M;
const MASS_KG: f64 = 1200.0;
const WHEELBASE_M: f64 = 2.6;
/// The car's seats in its own frame: left and right in front, each leaving to its own side.
const DRIVER_SEAT: [f64; 3] = [-0.4, 0.1, -0.5];
const GUNNER_SEAT: [f64; 3] = [0.4, 0.1, -0.5];
const DRIVER_EXIT: [f64; 3] = [-1.6, 0.0, -0.5];
const GUNNER_EXIT: [f64; 3] = [1.6, 0.0, -0.5];
/// The driver's eyes in the car's frame, and where its hips rest: the seat says both.
const DRIVER_EYE: [f64; 3] = [0.0, 1.19, -0.45];
const DRIVER_CUSHION: [f64; 3] = [-0.4, 0.5, -0.5];
/// Where the car stands: facing north (-z), turned a little to the east.
const CAR_AT: [f64; 3] = [0.0, START_Y, 100.0];
const CAR_YAW_DEG: f64 = 20.0;
/// The characters: beside the car's two doors, and one far off.
const DRIVER_AT: [f64; 3] = [-1.6, GROUND, 99.5];
const GUNNER_AT: [f64; 3] = [1.6, GROUND, 99.5];
const WALKER_AT: [f64; 3] = [6.0, GROUND, 99.5];

/// A car with a driver's seat, which says where the driver's eyes and hips are, and a
/// gunner's beside it: the box with a body, the vehicle whose steering wheels are in front
/// (the entity's -z) and driven wheels behind.
fn seats_car(world: &mut World, name: &str, position: [f64; 3]) -> EntityId {
    let driver = Seat {
        eye: Some(DRIVER_EYE),
        cushion: Some(DRIVER_CUSHION),
        ..Seat::at("driver", DRIVER_SEAT, DRIVER_EXIT).with_role("driver")
    };
    let gunner = Seat::at("gunner", GUNNER_SEAT, GUNNER_EXIT).with_role("gunner");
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
            rotation_y_deg: CAR_YAW_DEG,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)],
                    seats: vec![driver, gunner],
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A character of the scene.
fn person(world: &mut World, name: &str, at: [f64; 3], character: Character) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Character(character)],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The scene: flat ground, the car with its two seats, a driver and a gunner beside it and a
/// walker far off. The simulation, settled, and the ids.
fn scene() -> (Sim, EntityId, EntityId, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = seats_car(&mut world, "Car", CAR_AT);
    let driver = person(&mut world, "driver", DRIVER_AT, Character::default());
    let gunner = person(&mut world, "gunner", GUNNER_AT, Character::default());
    let walker = person(&mut world, "walker", WALKER_AT, Character::default());
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car, driver, gunner, walker)
}

/// How each character is where it sits, as the run left it: its place, its facing, its eyes
/// and how a host poses it.
#[derive(Debug, PartialEq)]
struct AsLeft {
    position: [f64; 3],
    yaw_deg: f64,
    eye: Option<[f64; 3]>,
    driver: Option<bool>,
    stands: Option<bool>,
}

fn as_left(sim: &Sim, who: EntityId) -> AsLeft {
    let entity = sim.world().entity(who).unwrap();
    AsLeft {
        position: entity.position,
        yaw_deg: entity.rotation_y_deg,
        eye: sim.eye(who),
        driver: sim.seated_as_driver(who),
        stands: sim.seat_pose(who).map(|pose| pose.stands),
    }
}

fn throttle(value: f64) -> Input {
    Input {
        throttle: value,
        ..Input::default()
    }
}

/// The horizontal distance between two points, metres.
fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

/// The kept seat of a character in a document.
fn kept_seat(world: &World, who: EntityId) -> Option<SeatTaken> {
    world
        .entity(who)
        .and_then(|e| e.character())
        .and_then(|c| c.seated.clone())
}

#[test]
fn a_kept_run_writes_who_sits_where_and_a_new_start_seats_them_where_they_were() {
    let (mut sim, car, driver, gunner, walker) = scene();
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.enter(gunner, car, Some("gunner")).unwrap();
    sim.set_input(
        driver,
        Input {
            throttle: 1.0,
            steer: 0.15,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(90);
    // Under way: the car has a speed, and so had its riders.
    let moving = sim.rigid_body(car).unwrap().velocity_mps;
    assert!(moving[2].abs() > 1.0, "{moving:?}");
    let left = [as_left(&sim, driver), as_left(&sim, gunner)];
    let on_foot = as_left(&sim, walker);
    assert!(left[0].driver == Some(true) && left[1].driver == Some(false));
    assert!(left[0].eye.is_some(), "the seat says where its eyes are");
    sim.take_events();

    // Kept: the document says who sits where, each the vehicle and the seat by id; nothing
    // of the walker; and it is a document that reads back as it was written.
    let kept = sim.into_world();
    assert_eq!(
        kept_seat(&kept, driver),
        Some(SeatTaken {
            vehicle: car,
            seat: "driver".to_owned()
        })
    );
    assert_eq!(
        kept_seat(&kept, gunner),
        Some(SeatTaken {
            vehicle: car,
            seat: "gunner".to_owned()
        })
    );
    assert_eq!(kept_seat(&kept, walker), None);
    for (who, was) in [driver, gunner].into_iter().zip(&left) {
        assert_eq!(kept.entity(who).unwrap().position, was.position);
    }
    let text = kept.to_json().unwrap();
    assert_eq!(text.matches("\"seated\"").count(), 2, "{text}");
    let read = |text: &str| World::from_json(text).unwrap();
    let document = read(&text);
    assert_eq!(document, kept, "to the bit");

    // Started again from the kept world: seated in the same seats at tick 0, posed, seen
    // from the seat's eye and fit to its cushion as before; at rest; nobody entered.
    let mut again = Sim::new(document).unwrap();
    assert_eq!(again.tick(), 0);
    assert_eq!(
        again.seated(driver),
        Some(Seated {
            vehicle: car,
            index: 0
        })
    );
    assert_eq!(
        again.seated(gunner),
        Some(Seated {
            vehicle: car,
            index: 1
        })
    );
    assert_eq!(again.seat_occupants(car), vec![Some(driver), Some(gunner)]);
    assert_eq!(again.seated(walker), None);
    for (who, was) in [driver, gunner].into_iter().zip(&left) {
        assert_eq!(as_left(&again, who), *was, "posed as it was left");
        let body = again.body(who).unwrap();
        assert_eq!(body.velocity, [0.0; 3], "at rest");
        assert!(!body.grounded);
    }
    assert_eq!(as_left(&again, walker), on_foot);
    let car_now = again.rigid_body(car).unwrap();
    assert_eq!(car_now.velocity_mps, [0.0; 3], "the car starts from rest");
    assert_eq!(car_now.angular_velocity_dps, [0.0; 3]);
    assert!(again.take_events().is_empty(), "nobody entered: no event");
    assert!(again.problems().is_empty(), "{:?}", again.problems());
    // While the world plays the running document has no seat: who sits where is the run's.
    assert_eq!(kept_seat(again.world(), driver), None);
    assert_eq!(kept_seat(again.world(), gunner), None);

    // Getting in again is refused, and the driver's input drives at once.
    let why = again
        .enter(driver, car, Some("driver"))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("already sits in seat \"driver\"") && why.contains("vehicle.exit"),
        "{why}"
    );
    let refused = again
        .set_input(gunner, throttle(1.0))
        .unwrap_err()
        .to_string();
    assert!(refused.contains("no driver's seat"), "{refused}");
    let start = common::pos(&again, car);
    again.set_input(driver, throttle(1.0)).unwrap();
    again.step(60);
    let went = common::pos(&again, car);
    assert!(horizontal(went, start) > 1.0, "{start:?} to {went:?}");

    // The same kept world, started twice: the same hash, to the bit; and who sits where is
    // in it, as it is in any run.
    let driven = |world: World| {
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(driver, throttle(1.0)).unwrap();
        sim.step(60);
        sim.state_hash()
    };
    let kept_again = read(&text);
    assert_eq!(driven(kept_again.clone()), driven(kept_again.clone()));
    // The same characters at the same places, on foot: another state, as who sits where is
    // in the hash of any run.
    let at_start = |world: World| Sim::new(world).unwrap().state_hash();
    let mut standing = kept_again;
    for who in [driver, gunner] {
        standing
            .entity_mut(who)
            .unwrap()
            .character_mut()
            .unwrap()
            .seated = None;
    }
    assert_ne!(at_start(standing), at_start(read(&text)));

    // Out again, and kept once more: the one that left has no seat in the document, the
    // other keeps theirs.
    let at = again.exit(driver).unwrap();
    assert!(
        horizontal(at, common::pos(&again, car)) > 0.9,
        "at the exit point: {at:?}"
    );
    let after = again.into_world();
    assert_eq!(kept_seat(&after, driver), None);
    assert_eq!(
        kept_seat(&after, gunner),
        Some(SeatTaken {
            vehicle: car,
            seat: "gunner".to_owned()
        })
    );
    let text = after.to_json().unwrap();
    assert_eq!(text.matches("\"seated\"").count(), 1, "{text}");
    read(&text);
}

#[test]
fn a_run_that_leaves_nobody_seated_writes_the_text_it_always_did() {
    let (mut sim, _, driver, gunner, walker) = scene();
    sim.step(10);
    let kept = sim.into_world();
    for who in [driver, gunner, walker] {
        assert_eq!(kept_seat(&kept, who), None);
    }
    let text = kept.to_json().unwrap();
    assert!(!text.contains("\"seated\""), "{text}");
    // Seated and out again before the keep: nothing of the seat remains in the document.
    let (mut sim, car, driver, _, _) = scene();
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.step(10);
    sim.exit(driver).unwrap();
    sim.step(60);
    let text = sim.into_world().to_json().unwrap();
    assert!(!text.contains("\"seated\""), "{text}");
}

#[test]
fn a_character_that_joins_a_running_world_takes_the_seat_its_document_names() {
    let (mut sim, car, driver, gunner, _) = scene();
    sim.enter(driver, car, Some("driver")).unwrap();
    // A kept character pasted into the running world: its body is made, and it sits where
    // its document says, the gunner's seat, with no event.
    let mut next = sim.world().clone();
    let late = person(&mut next, "late", [8.0, GROUND, 99.0], Character::default());
    next.entity_mut(late)
        .unwrap()
        .character_mut()
        .unwrap()
        .seated = Some(SeatTaken {
        vehicle: car,
        seat: "gunner".to_owned(),
    });
    sim.take_events();
    sim.replace_world(next).unwrap();
    assert_eq!(
        sim.seated(late),
        Some(Seated {
            vehicle: car,
            index: 1
        })
    );
    assert_eq!(sim.seat_occupants(car), vec![Some(driver), Some(late)]);
    assert!(sim.take_events().is_empty(), "nobody got in: no event");
    assert_eq!(kept_seat(sim.world(), late), None, "the run's from now on");
    // At the seat, where a seat puts it.
    sim.step(2);
    assert!(sim.seat_pose(late).is_some());
    // The gunner, on foot in the running world, keeps to its feet though a change to the
    // world says it sits: who sits where is the run's while it plays.
    let mut next = sim.world().clone();
    next.entity_mut(gunner)
        .unwrap()
        .character_mut()
        .unwrap()
        .seated = Some(SeatTaken {
        vehicle: car,
        seat: "gunner".to_owned(),
    });
    sim.replace_world(next).unwrap();
    assert_eq!(sim.seated(gunner), None);
    assert_eq!(kept_seat(sim.world(), gunner), None);
    assert_eq!(sim.seat_occupants(car), vec![Some(driver), Some(late)]);
}
