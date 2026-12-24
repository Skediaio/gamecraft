//! How the one in a seat is posed, as the simulation sees it (`docs/design/physics.md`,
//! *Seats*; `decisions.md`, 2026-12-09): a seat with a `cushion` puts its occupant's eyes over
//! the cushion by the rise of a sitting body's eyes, and its own weapon fires from them; a
//! seat whose `posture` is `stand` keeps a standing body's eyes over its floor; a seat with
//! neither is as it always was.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::{DQuat, DVec3, Portable};
use gamecraft_sim::{EventKind, Input, Met, SeatPose, Sim, VehicleInput};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Launcher, Seat, Shape, ShapeKind, Vehicle,
    Wheel, seated_eye_rise,
};

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
const START_Y: f64 = GROUND + 0.3 + 0.35;
const MASS_KG: f64 = 1200.0;
const WHEELBASE_M: f64 = 2.6;
const CAR_AT: [f64; 3] = [0.0, START_Y, 100.0];
/// A low seat: its floor at the box's base, its cushion 0.3 m over it, a little behind.
const LOW_SEAT: [f64; 3] = [-0.4, 0.0, -0.5];
const LOW_CUSHION: [f64; 3] = [-0.4, 0.3, -0.4];
/// A gunner's seat whose occupant stands on the floor behind.
const RING_SEAT: [f64; 3] = [0.4, 0.0, 0.6];
/// A seat of today, with neither.
const PLAIN_SEAT: [f64; 3] = [0.4, 0.0, -0.5];

/// A rifle without a sight, so its bore is the eye.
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

/// The car with three seats: a low one with a cushion, a gunner's that stands, and a plain
/// one; and one character with a rifle beside each. The simulation, settled, and the ids.
fn scene() -> (Sim, EntityId, [EntityId; 3]) {
    let mut world = common::flat_world(GROUND);
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    let car = world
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
                    seats: vec![
                        Seat::at("low", LOW_SEAT, [-1.6, 0.0, -0.5])
                            .with_cushion(LOW_CUSHION, None),
                        Seat::at("ring", RING_SEAT, [1.6, 0.0, 0.6])
                            .with_role("gunner")
                            .standing(),
                        Seat::at("plain", PLAIN_SEAT, [1.6, 0.0, -0.5]),
                    ],
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let person = |world: &mut gamecraft_world::World, name: &str, x: f64, z: f64| {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, GROUND, z],
                components: vec![
                    Component::Character(Character::default()),
                    Component::Launcher(rifle()),
                ],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let low = person(&mut world, "low", -1.6, 99.5);
    let ring = person(&mut world, "ring", 1.6, 100.6);
    let plain = person(&mut world, "plain", 1.6, 99.5);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(low, car, Some("low")).unwrap();
    sim.enter(ring, car, Some("ring")).unwrap();
    sim.enter(plain, car, Some("plain")).unwrap();
    (sim, car, [low, ring, plain])
}

/// A point of the car's own frame where the running world has the car.
fn on_car(sim: &Sim, car: EntityId, local: [f64; 3]) -> [f64; 3] {
    let e = sim.world().entity(car).unwrap();
    let q: DQuat = e.orientation().quaternion();
    (DVec3::from_array(e.position) + q * DVec3::from_array(local)).to_array()
}

fn close(a: [f64; 3], b: [f64; 3], tolerance: f64, what: &str) {
    let d = DVec3::from_array(a).distance(DVec3::from_array(b));
    assert!(d <= tolerance, "{what}: {a:?} against {b:?} ({d} m apart)");
}

/// The character's measures.
fn measures(sim: &Sim, id: EntityId) -> (f64, f64) {
    let c = sim.world().entity(id).unwrap().character().unwrap().clone();
    (c.height_m, c.eye_height_m)
}

#[test]
fn a_cushioned_seat_puts_the_eyes_over_the_cushion_and_the_shots_leave_from_them() {
    let (mut sim, car, [low, _, _]) = scene();
    let (height, eye_height) = measures(&sim, low);
    let rise = seated_eye_rise(height, eye_height);
    // The rise of a sitting body's eyes over its hips: its eye height less 0.52 of its height.
    assert!((rise - (eye_height - 0.52 * height)).abs() < 1e-12);
    assert!(rise > 0.5 && rise < 0.9, "{rise}");
    let want = on_car(
        &sim,
        car,
        [LOW_CUSHION[0], LOW_CUSHION[1] + rise, LOW_CUSHION[2]],
    );
    let eye = sim.eye(low).unwrap();
    close(eye, want, 1e-9, "the eye over the cushion");
    assert_eq!(sim.seat_eye(low), Some(eye));
    assert_eq!(sim.fitted_seat_eye(low), Some(eye));
    // Lower than a standing body's eyes over the seat's floor, by what the legs took away.
    let base = sim.world().entity(low).unwrap().position;
    assert!(
        eye[1] < base[1] + eye_height - 0.5,
        "the seated eye {eye:?} is a sitting body's, not one standing at {base:?}"
    );
    // The host is told how to pose it: the cushion in the occupant's own frame.
    let pose: SeatPose = sim.seat_pose(low).unwrap();
    assert!(!pose.driver && !pose.stands);
    let fit = pose.fit.expect("a fitted seat");
    close(
        fit.hips,
        [0.0, 0.3, 0.1],
        1e-12,
        "the hips in the occupant's frame",
    );
    assert_eq!(fit.feet, None);
    // Its own weapon fires from the seated eyes (the rifle has no sight: the bore is the eye).
    sim.fire(low, Some(0.0), Some(0.0)).unwrap();
    let shot = sim.last_shot(low).expect("it fired");
    close(shot.point, eye, 1e-9, "the shot leaves from the seated eye");
}

#[test]
fn a_standing_gunner_has_a_standing_body_s_eyes_over_the_seat_s_floor() {
    let (mut sim, car, [_, ring, _]) = scene();
    let (_, eye_height) = measures(&sim, ring);
    let base = sim.world().entity(ring).unwrap().position;
    close(
        base,
        on_car(&sim, car, RING_SEAT),
        1e-9,
        "the gunner's feet on the seat's floor",
    );
    let eye = sim.eye(ring).unwrap();
    close(
        eye,
        [base[0], base[1] + eye_height, base[2]],
        1e-9,
        "a standing eye over the floor",
    );
    assert_eq!(sim.seat_eye(ring), None);
    assert_eq!(sim.fitted_seat_eye(ring), None);
    let pose = sim.seat_pose(ring).unwrap();
    assert!(pose.stands && !pose.driver && pose.fit.is_none());
    sim.fire(ring, Some(0.0), Some(0.0)).unwrap();
    close(
        sim.last_shot(ring).expect("it fired").point,
        eye,
        1e-9,
        "it aims from its standing eye",
    );
}

#[test]
fn a_seat_with_neither_is_posed_and_shot_from_as_it_always_was() {
    let (mut sim, _, [_, _, plain]) = scene();
    let (_, eye_height) = measures(&sim, plain);
    let base = sim.world().entity(plain).unwrap().position;
    assert_eq!(sim.seat_eye(plain), None);
    assert_eq!(sim.fitted_seat_eye(plain), None);
    let pose = sim.seat_pose(plain).unwrap();
    assert!(!pose.stands && pose.fit.is_none());
    assert_eq!(sim.seated_as_driver(plain), Some(false));
    let eye = sim.eye(plain).unwrap();
    close(
        eye,
        [base[0], base[1] + eye_height, base[2]],
        1e-9,
        "as before",
    );
    sim.fire(plain, Some(0.0), Some(0.0)).unwrap();
    close(
        sim.last_shot(plain).expect("it fired").point,
        eye,
        1e-9,
        "the shot as before",
    );
    // On foot, nothing.
    assert_eq!(sim.seat_pose(EntityId(999)), None);
}

/// The scene again with a changed document, everyone back on foot beside the car.
fn again(
    change: impl FnOnce(&mut gamecraft_world::World, EntityId),
) -> (Sim, EntityId, [EntityId; 3]) {
    let (sim, car, ids) = scene();
    let mut world = sim.world().clone();
    for (id, at) in ids.into_iter().zip([
        [-1.6, GROUND, 99.5],
        [1.6, GROUND, 100.6],
        [1.6, GROUND, 99.5],
    ]) {
        world.entity_mut(id).unwrap().position = at;
    }
    change(&mut world, car);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    (sim, car, ids)
}

/// What the simulation hits of the one in a standing seat is the body the picture draws: a
/// standing capsule over the seat's floor. Over the car's box a ray and a round strike the
/// gunner, as high as its head; under the box's top they strike the car, which hides its legs.
#[test]
fn a_standing_gunner_is_hit_as_it_stands_and_covered_by_the_vehicle_below() {
    let everywhere = gamecraft_sim::Groups::EVERYWHERE;
    let west = [-1.0, 0.0, 0.0];
    let (sim, car, [_, ring, _]) = scene();
    let base = sim.world().entity(ring).unwrap().position;
    let (height, eye_height) = measures(&sim, ring);
    // Straight at the gunner from its right, level, at that height over its floor.
    let met = |over: f64| {
        sim.raycast_moving(
            [base[0] + 5.0, base[1] + over, base[2]],
            west,
            10.0,
            everywhere,
        )
        .map(|hit| hit.met)
    };
    assert_eq!(met(0.3), Some(Met::Body(car)), "its legs are in the car");
    for over in [0.9, eye_height, height - 0.05] {
        assert_eq!(
            met(over),
            Some(Met::Character(ring)),
            "{over} m over its floor"
        );
    }
    assert_eq!(met(height + 0.05), None, "over its head");
    // A round of one who stands on the ground beside the car, level from its eyes.
    let mut shooter = EntityId(0);
    let (mut sim, car, [_, ring, _]) = again(|world, _| {
        shooter = world
            .add_entity(EntityDraft {
                name: "Shooter".into(),
                position: [11.6, GROUND, 100.6],
                components: vec![
                    Component::Character(Character::default()),
                    Component::Launcher(rifle()),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    });
    sim.enter(ring, car, Some("ring")).unwrap();
    sim.step(1);
    sim.take_events();
    sim.fire(shooter, Some(90.0), Some(0.0)).unwrap();
    sim.step(30);
    let hit = sim.take_events().into_iter().find_map(|e| match e.kind {
        EventKind::Hit { target, point, .. } => Some((target, point)),
        _ => None,
    });
    let (target, point) = hit.expect("the round struck something");
    assert_eq!(target, Some(ring), "{point:?}");
}

/// The points for the hands follow the ring, the cradle and the steering wheel as the
/// simulation turns them, in the occupant's own frame; and saying them changes no state.
#[test]
fn the_hands_follow_the_mount_and_the_steering_wheel() {
    let hands = |json: serde_json::Value| Some(serde_json::from_value(json).unwrap());
    let run = |said: bool| {
        let (mut sim, car, [low, ring, _]) = again(|world, car| {
            let v = world.entity_mut(car).unwrap().vehicle_mut().unwrap();
            v.seats[0].role = "driver".into();
            v.seats[1].mount = Some(
                serde_json::from_value(serde_json::json!({
                    "ring": "ring", "cradle": "cradle", "trunnion": [0.4, 1.3, 0.2],
                    "muzzle": [0.4, 1.4, -0.8], "ring_axis": [0.4, 1.0, 0.6],
                    "traverse_deg_s": 90.0, "launcher": {}
                }))
                .unwrap(),
            );
            if said {
                v.seats[0].steering_wheel = Some(
                    serde_json::from_value(serde_json::json!({
                        "at": [-0.4, 0.7, -0.9], "axis": [0, 0, 1]
                    }))
                    .unwrap(),
                );
                v.seats[0].hands = hands(serde_json::json!({
                    "left": {"at": [-0.6, 0.7, -0.9], "on": "steering_wheel"}
                }));
                v.seats[1].hands = hands(serde_json::json!({
                    "left": {"at": [0.3, 1.3, 0.4], "on": "ring"},
                    "right": {"at": [0.4, 1.4, -0.8], "on": "cradle"}
                }));
                v.seats[1].clip = Some("ring_stand".into());
            }
        });
        assert_eq!(sim.seat_place(low), None, "on foot");
        sim.enter(low, car, Some("low")).unwrap();
        sim.enter(ring, car, Some("ring")).unwrap();
        let look = Input {
            yaw_deg: 60.0,
            pitch_deg: 20.0,
            ..Input::default()
        };
        sim.set_input(ring, look).unwrap();
        let steer = VehicleInput {
            steer: 1.0,
            ..VehicleInput::default()
        };
        sim.set_input(
            low,
            Input {
                right: -1.0,
                ..Input::default()
            },
        )
        .unwrap();
        sim.set_vehicle_input(car, steer).unwrap();
        sim.step(90);
        (sim, car, low, ring)
    };
    let (sim, car, low, ring) = run(true);
    let to_world = |id: EntityId, p: [f64; 3]| {
        let e = sim.world().entity(id).unwrap();
        let q: DQuat = e.orientation().quaternion();
        (DVec3::from_array(e.position) + q * DVec3::from_array(p)).to_array()
    };
    let state = sim.mount(car, 1).unwrap();
    assert!(state.bearing_deg.abs() > 30.0, "{state:?}");
    let place = sim.seat_place(ring).unwrap();
    assert!(place.holds() && place.vehicle == car && place.index == 1);
    let [left, right] = place.hands;
    // A point where the muzzle is goes where the simulation has the muzzle.
    close(
        to_world(ring, right.unwrap()),
        sim.mount_aim_of(ring).unwrap().muzzle,
        1e-6,
        "on the cradle",
    );
    // The gunner turns with the ring, so a point on the ring stays put before it.
    close(left.unwrap(), [-0.1, 1.3, -0.2], 1e-3, "on the ring");
    // The rim turns to the left with the wheels, as far as an arm goes.
    let deg = sim.steering_wheel_deg(sim.seated(low).unwrap()).unwrap();
    assert!(deg.abs() > 80.0, "{deg}");
    let (sin, cos) = (75f64.to_radians() * deg.signum()).psin_cos();
    let [left, right] = sim.seat_place(low).unwrap().hands;
    assert_eq!(right, None);
    close(
        to_world(low, left.unwrap()),
        on_car(&sim, car, [-0.4 - 0.2 * cos, 0.7 - 0.2 * sin, -0.9]),
        1e-6,
        "on the steering wheel",
    );
    // For the picture alone: every body stands where it stands without them.
    let (mute, ..) = run(false);
    for id in [car, low, ring] {
        assert_eq!(
            sim.world().entity(id).unwrap().position,
            mute.world().entity(id).unwrap().position
        );
    }
    assert_eq!(mute.seat_place(ring).unwrap().hands, [None, None]);
}
