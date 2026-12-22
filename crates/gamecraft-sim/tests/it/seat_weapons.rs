//! A seat's `weapons` (`docs/design/physics.md`, *Seats*; `decisions.md`, 2026-12-09): true
//! unless the document says else, and then a seated character fires as it always did; false
//! keeps the weapon the one in it carries of its own quiet (no shot, no steadied aim, no held
//! breath, no zero stepped), `sim.fire` is refused naming the seat, a host is told the weapon
//! is down, the mount of the seat is served as ever, and leaving the seat gives the weapon
//! back at once.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::{DownBy, EventKind, Input, Sim};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Launcher, RingMount, Seat, Shape, ShapeKind,
    Vehicle, Wheel,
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
/// The gunner's seat behind the passenger's, and where the ring mount stands on the roof.
const GUNNER_SEAT: [f64; 3] = [0.4, 0.0, 0.2];
const GUNNER_EXIT: [f64; 3] = [1.6, 0.0, 0.2];
const TRUNNION: [f64; 3] = [0.0, 1.1, 0.2];
const MUZZLE: [f64; 3] = [0.0, 1.2, -0.8];
/// Where the car stands: facing north (-z).
const CAR_AT: [f64; 3] = [0.0, START_Y, 100.0];
/// The characters: the driver beside the driver's seat, the gunner beside the gunner's.
const DRIVER_AT: [f64; 3] = [-1.6, GROUND, 99.5];
const PASSENGER_AT: [f64; 3] = [1.6, GROUND, 99.5];

/// A rifle of thirty rounds, one every 0.1 s, that flies two seconds at most.
fn rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.0,
        max_flight_s: 2.0,
        ..Launcher::default()
    }
}

/// The car with a driver's seat, a passenger's seat whose `weapons` is `weapons` where it is
/// said (`None`: the seat is built as one that says nothing of it), and where `mount` says a
/// gunner's seat with that ring mount: the box with a body, the vehicle whose steering wheels
/// are in front (the entity's -z) and driven wheels behind. The driver's seat says nothing of
/// `weapons`: it is left to the default.
fn car(
    world: &mut gamecraft_world::World,
    weapons: Option<bool>,
    mount: Option<RingMount>,
) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    let passenger = Seat::at("passenger", PASSENGER_SEAT, PASSENGER_EXIT);
    let mut seats = vec![
        Seat::at("driver", DRIVER_SEAT, DRIVER_EXIT).with_role("driver"),
        match weapons {
            Some(weapons) => passenger.with_weapons(weapons),
            None => passenger,
        },
    ];
    seats.extend(mount.map(|mount| {
        let gunner = Seat::at("gunner", GUNNER_SEAT, GUNNER_EXIT).with_role("gunner");
        Seat {
            mount: Some(mount),
            controls: Vec::new(),
            ..match weapons {
                Some(weapons) => gunner.with_weapons(weapons),
                None => gunner,
            }
        }
    }));
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: CAR_AT,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)],
                    seats,
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A character with the rifle.
fn person(
    world: &mut gamecraft_world::World,
    name: &str,
    at: [f64; 3],
    launcher: Launcher,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![
                Component::Character(Character::default()),
                Component::Launcher(launcher),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The scene: flat ground, the car, a driver beside its seat and a passenger beside the
/// passenger's, each with `launcher`. The simulation, settled, and the ids.
fn scene(
    weapons: bool,
    mount: Option<RingMount>,
    launcher: Launcher,
) -> (Sim, EntityId, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = car(&mut world, Some(weapons), mount);
    let driver = person(&mut world, "driver", DRIVER_AT, launcher.clone());
    let passenger = person(&mut world, "passenger", PASSENGER_AT, launcher);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car, driver, passenger)
}

/// Steps, and hands over what was heard. What the launchers did stays for
/// [`Sim::last_shot`] and [`Sim::take_fired`], which the tests read.
fn step(sim: &mut Sim, ticks: u32) -> Vec<gamecraft_sim::Event> {
    sim.step(ticks);
    sim.take_events()
}

/// The magazine of the character's own launcher: the shots left and the shots fired.
fn own(sim: &Sim, id: EntityId) -> (u32, u64) {
    let magazine = sim.magazine_of(id).expect("it carries a launcher");
    (magazine.left, magazine.shots)
}

/// An input holding `fire`, aiming and holding its breath where `ask` says.
fn asking(fire: bool, aim: bool) -> Input {
    Input {
        fire,
        aiming: aim,
        hold_breath: aim,
        ..Input::default()
    }
}

#[test]
fn a_seat_that_says_nothing_of_weapons_lets_the_one_in_it_fire_as_before() {
    let (mut sim, car, driver, passenger) = scene(true, None, rifle());
    // On foot, and for the vehicle itself, the answer is true: nobody sits in a seat that
    // refuses.
    assert!(sim.may_use_own_weapon(passenger));
    assert!(sim.may_use_own_weapon(car));
    assert_eq!(sim.weapon_down(passenger), None);
    sim.enter(passenger, car, Some("passenger")).unwrap();
    // The default: the weapon is the character's to use, and nothing is down.
    assert!(sim.may_use_own_weapon(passenger));
    assert_eq!(sim.weapon_down(passenger), None, "the weapon is up");
    sim.set_input(passenger, asking(true, true)).unwrap();
    let events = step(&mut sim, 1);
    assert_eq!(
        own(&sim, passenger),
        (29, 1),
        "it fires from its seat, as it did"
    );
    assert_eq!(sim.projectiles().len(), 1);
    assert!(sim.last_shot(passenger).is_some());
    assert!(
        events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Heard { .. })),
        "the shot is heard: {events:?}"
    );
    assert!(
        sim.breath(passenger).is_some(),
        "its aim holds its breath, as on foot"
    );
    // The driver's seat, which says nothing of `weapons`, is the same.
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.set_input(driver, asking(true, false)).unwrap();
    step(&mut sim, 1);
    assert_eq!(own(&sim, driver), (29, 1));
}

#[test]
fn a_seat_with_weapons_false_keeps_the_character_s_own_weapon_quiet() {
    let (mut sim, car, _driver, passenger) = scene(false, None, rifle());
    // On foot the weapon is the character's; sitting takes it from that tick.
    assert!(sim.may_use_own_weapon(passenger));
    sim.enter(passenger, car, Some("passenger")).unwrap();
    assert!(!sim.may_use_own_weapon(passenger));
    // The trigger held with the aim and the breath: nothing leaves, nothing is heard, and
    // the magazine stands.
    sim.set_input(passenger, asking(true, true)).unwrap();
    let events = step(&mut sim, 20);
    assert_eq!(own(&sim, passenger), (30, 0), "not one shot");
    assert!(sim.projectiles().is_empty());
    assert!(
        sim.last_shot(passenger).is_none(),
        "no shot and no dry pull"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Heard { .. })),
        "nothing is heard: {events:?}"
    );
    // The aim is no aim: no breath is held for a shot that cannot leave.
    assert!(sim.breath(passenger).is_none());
    // Nothing of it is handed to a host: no shot, no dry pull.
    assert!(sim.take_fired().is_empty());
    // A host is told the weapon is down, by the seat, and that nothing raises it.
    let down = sim
        .weapon_down(passenger)
        .expect("the seat keeps its weapon down");
    assert_eq!(down.by, DownBy::Seat);
    assert_eq!(down.raising_s, 0.0);
    assert!(down.raise_s > 0.0, "{}", down.raise_s);
    // `sim.fire` is refused, naming the seat and the ways out.
    let why = sim.fire(passenger, None, None).unwrap_err().to_string();
    assert!(
        why.contains("seat \"passenger\"")
            && why.contains(&format!("entity {car}"))
            && why.contains("`weapons` is false")
            && why.contains("vehicle.exit")
            && why.contains("vehicle.set"),
        "{why}"
    );
    assert!(sim.magazine_of(passenger).unwrap().ready());
}

#[test]
fn a_weapons_false_seat_steps_no_zero_of_the_character_s_own_launcher() {
    let with_zeroes = || Launcher {
        zeros_m: Some(vec![100.0, 200.0, 300.0]),
        ..rifle()
    };
    let zero_after_two_ticks = |weapons: bool| {
        let (mut sim, car, _driver, passenger) = scene(weapons, None, with_zeroes());
        sim.enter(passenger, car, Some("passenger")).unwrap();
        assert_eq!(sim.zero_range(passenger), Some(100.0));
        sim.set_input(
            passenger,
            Input {
                zero_adjust: 1,
                ..Input::default()
            },
        )
        .unwrap();
        step(&mut sim, 2);
        sim.zero_range(passenger)
    };
    // A seat that lets the weapon: one setting along the list a tick, as on foot.
    assert_eq!(zero_after_two_ticks(true), Some(300.0));
    // One that refuses it: the zero stays where it was.
    assert_eq!(zero_after_two_ticks(false), Some(100.0));
}

#[test]
fn leaving_the_seat_gives_the_weapon_back_at_once() {
    let (mut sim, car, _driver, passenger) = scene(false, None, rifle());
    sim.enter(passenger, car, Some("passenger")).unwrap();
    sim.set_input(passenger, asking(true, false)).unwrap();
    step(&mut sim, 3);
    assert_eq!(own(&sim, passenger), (30, 0));
    assert!(sim.weapon_down(passenger).is_some());
    sim.exit(passenger).unwrap();
    // On foot again: the weapon is up, nothing is down, and the trigger still held fires
    // from the next tick.
    assert!(sim.may_use_own_weapon(passenger));
    assert_eq!(sim.weapon_down(passenger), None);
    step(&mut sim, 1);
    assert_eq!(own(&sim, passenger), (29, 1));
    assert_eq!(sim.projectiles().len(), 1);
    // Sitting again takes the weapon back: the trigger is held as before, and nothing more
    // leaves.
    sim.set_input(passenger, asking(false, false)).unwrap();
    step(&mut sim, 6);
    sim.enter(passenger, car, Some("passenger")).unwrap();
    let before = own(&sim, passenger);
    sim.set_input(passenger, asking(true, false)).unwrap();
    step(&mut sim, 5);
    assert_eq!(own(&sim, passenger), before, "quiet again");
}

#[test]
fn a_seat_built_with_weapons_true_is_the_same_document_as_one_that_says_nothing_of_it() {
    // The same run from a world whose passenger's seat says nothing of `weapons` and from one
    // whose seat says `weapons: true`: the text of the vehicle, and the state hash after the
    // driver drove and fired (the still world's hash is taken of the document's text).
    let run = |weapons: Option<bool>| {
        let mut world = common::flat_world(GROUND);
        let car = car(&mut world, weapons, None);
        let text = serde_json::to_string(
            &world
                .entity(car)
                .and_then(|e| e.vehicle())
                .expect("the car is a vehicle"),
        )
        .unwrap();
        let driver = person(&mut world, "driver", DRIVER_AT, rifle());
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        sim.enter(driver, car, Some("driver")).unwrap();
        sim.set_input(
            driver,
            Input {
                throttle: 0.5,
                fire: true,
                ..Input::default()
            },
        )
        .unwrap();
        step(&mut sim, 240);
        (text, sim.state_hash())
    };
    assert_eq!(run(None), run(Some(true)), "the default is not written");
    // Said false, the seat is other text, so another still world, as after any edit: the hash
    // follows the document.
    assert_ne!(run(None).1, run(Some(false)).1);
}

#[test]
fn a_weapons_false_seat_still_sends_the_gunner_to_its_mount() {
    let mount = RingMount {
        ring: "ring".into(),
        cradle: "cradle".into(),
        trunnion: TRUNNION,
        muzzle: MUZZLE,
        ring_axis: None,
        launcher: Launcher {
            muzzle_velocity_mps: 800.0,
            ballistic_coefficient: 199.6,
            dispersion_mrad: 0.0,
            magazine: 100,
            ..Launcher::default()
        },
        traverse: None,
        elevation: [-10.0, 60.0],
        traverse_deg_s: 30.0,
        elevation_deg_s: 20.0,
    };
    let mut world = common::flat_world(GROUND);
    let car = car(&mut world, Some(false), Some(mount));
    let gunner = person(&mut world, "gunner", [1.6, GROUND, 100.2], rifle());
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(gunner, car, Some("gunner")).unwrap();
    // The seat refuses the gunner its own weapon: it is down for a host, and not the
    // mount's.
    assert!(!sim.may_use_own_weapon(gunner));
    assert_eq!(sim.weapon_down(gunner).unwrap().by, DownBy::Seat);
    sim.set_input(
        gunner,
        Input {
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    step(&mut sim, 1);
    // The mount fired: its magazine lost a round, and only its round is in flight (the
    // gunner's own launcher did not fire too: one round in the air, not two).
    let state = sim.mount(car, 2).expect("the gunner's seat has a mount");
    assert_eq!(state.magazine.left, 99);
    assert_eq!(
        sim.projectiles().len(),
        1,
        "the mount's round, and not the gunner's own too"
    );
    // `sim.fire` says how the mount is fired, before it speaks of the seat.
    let why = sim.fire(gunner, None, None).unwrap_err().to_string();
    assert!(why.contains("ring mount"), "{why}");
}

#[test]
fn a_seated_character_without_a_weapon_is_nothing_to_draw_down() {
    let mut world = common::flat_world(GROUND);
    let car = car(&mut world, Some(false), None);
    let passenger = world
        .add_entity(EntityDraft {
            name: "passenger".into(),
            position: PASSENGER_AT,
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(passenger, car, Some("passenger")).unwrap();
    // The seat refuses a weapon the character has not got: nothing to say of it, no error.
    assert!(!sim.may_use_own_weapon(passenger));
    assert_eq!(sim.weapon_down(passenger), None);
    assert!(
        sim.fire(passenger, None, None)
            .unwrap_err()
            .to_string()
            .contains("`weapons` is false")
    );
}
