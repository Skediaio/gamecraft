//! A zone that hangs under a mount's node (`docs/design/physics.md`, *Vehicle damage* and
//! *A ring mount*): the hit zones of a vehicle with a ring mount turn with it. A gunner's
//! shield under the ring's node is met from the front at rest, from the left once the ring
//! turned 90 degrees and from behind once it turned 180, and no longer protects the front;
//! the armour of the face it meets is the face's own, turned with it; the vehicle's pitch is
//! in it; a zone under the cradle's node rises with the elevation; a zone of the hull does
//! not turn; the same shots give the same hash; and a zone without `on` is met as before.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach its helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::{Orientation, Portable, deg_to_rad, rad_to_deg, yaw_forward};
use gamecraft_sim::{Event, EventKind, Input, MountState, Sim, VehicleOutcome};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Launcher, RingMount, Seat, Shape, ShapeKind,
    Vehicle, VehicleZone, Wheel,
};
use serde_json::json;

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const START_Y: f64 = GROUND + REST_M + RADIUS_M;
const MASS_KG: f64 = 1200.0;
const WHEELBASE_M: f64 = 2.6;
/// The seats in the car's own frame: the driver in front on the left, the gunner behind on
/// the right, each leaving to its own side.
const DRIVER_SEAT: [f64; 3] = [-0.4, 0.1, -0.5];
const DRIVER_EXIT: [f64; 3] = [-1.6, 0.0, -0.5];
const GUNNER_SEAT: [f64; 3] = [0.4, 0.1, 0.2];
const GUNNER_EXIT: [f64; 3] = [1.6, 0.0, 0.2];
/// Where the car stands on the flat: facing north (-z).
const CAR_AT: [f64; 3] = [0.0, START_Y, 100.0];
/// The ring's axis through the trunnion, over the roof and a little behind the middle, and
/// the muzzle of the weapon on its cradle.
const TRUNNION: [f64; 3] = [0.0, 1.1, 0.2];
const MUZZLE: [f64; 3] = [0.0, 1.2, -0.8];
/// The shield's plate at rest, in the entity's own frame: 1 m wide, 0.6 m high and 4 cm
/// thick, 0.95 m ahead of the ring's axis, its thick face forward.
const SHIELD_AT: [f64; 3] = [0.0, 1.25, -0.75];
const SHIELD_SIZE: [f64; 3] = [1.0, 0.6, 0.04];
/// The gun's receiver on the cradle, at rest: a block 0.12 m wide, 0.4 m high (the car sinks
/// a few centimetres on its springs once it stands, so a thin bar would be shot over) and
/// 0.4 m long.
const RECEIVER_AT: [f64; 3] = [0.0, 1.2, -0.4];
const RECEIVER_SIZE: [f64; 3] = [0.12, 0.4, 0.4];
/// The engine of the hull: in front, 10 mm of armour.
const ENGINE_AT: [f64; 3] = [0.0, 0.3, -1.85];
const ENGINE_SIZE: [f64; 3] = [1.6, 0.6, 1.0];
/// Where a round flies, over the middle of each: metres over the car's base as it stands.
const SHIELD_ROUND_Y: f64 = SHIELD_AT[1];
const RECEIVER_ROUND_Y: f64 = RECEIVER_AT[1];
const ENGINE_ROUND_Y: f64 = ENGINE_AT[1];
/// A round this far to the left of the car's middle: under the shield at rest, and clear of
/// it once the ring turned 90 degrees (the plate then stands 0.95 m to the left).
const OFF_CENTRE_X: f64 = -0.3;
/// How far the guns stand from the car.
const RANGE_M: f64 = 20.0;
/// The slope scene: a hill of 10 degrees.
const SLOPE_DEG: f64 = 10.0;
const HILL_CENTRE: [f64; 3] = [0.0, 0.0, 100.0];
const HILL: [f64; 3] = [4.0, 0.4, 60.0];

/// The ring mount of the gunner's seat, its nodes `ring` and `cradle`; the ring goes round.
fn mount() -> RingMount {
    RingMount {
        ring: "ring".into(),
        cradle: "cradle".into(),
        trunnion: TRUNNION,
        muzzle: MUZZLE,
        ring_axis: None,
        launcher: Launcher {
            muzzle_velocity_mps: 800.0,
            magazine: 100,
            ..Launcher::default()
        },
        traverse: None,
        elevation: [-10.0, 60.0],
        traverse_deg_s: 30.0,
        elevation_deg_s: 20.0,
    }
}

/// A seat of the car: by id, role, place and exit, with the mount where `mounted` says.
fn seat(id: &str, role: &str, at: [f64; 3], exit: [f64; 3], mounted: bool) -> Seat {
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
        mount: mounted.then(mount),
        controls: Vec::new(),
    }
}

/// A zone from its JSON, as the document reads it.
fn zone(value: serde_json::Value) -> VehicleZone {
    serde_json::from_value(value).unwrap()
}

/// The shield: a plate under the ring's node (`None`: a plate of the hull), 50 mm on its
/// front face and nothing behind.
fn shield(on: Option<&str>) -> VehicleZone {
    let mut value = json!({
        "name": "shield",
        "box": {"at": SHIELD_AT, "size": SHIELD_SIZE},
        "faces_mm": {"front": 50.0},
        "health": 5000.0
    });
    if let Some(on) = on {
        value["on"] = json!(on);
    }
    zone(value)
}

/// The receiver: the gun's bar under the cradle's node, 50 mm all round.
fn receiver() -> VehicleZone {
    zone(json!({
        "name": "receiver",
        "box": {"at": RECEIVER_AT, "size": RECEIVER_SIZE},
        "armour_mm": 50.0,
        "health": 5000.0,
        "on": "cradle"
    }))
}

/// The engine of the hull: it does not turn.
fn engine() -> VehicleZone {
    VehicleZone {
        armour_mm: 10.0,
        health: 800.0,
        ..VehicleZone::boxed("engine", ENGINE_AT, ENGINE_SIZE)
    }
}

/// A car with a driver's seat and a gunner's (with its mount unless `mounted`) and `zones`,
/// at `position`, turned by `yaw_deg` and pitched by `pitch_deg`.
fn car(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    yaw_deg: f64,
    pitch_deg: f64,
    mounted: bool,
    zones: Vec<VehicleZone>,
) -> EntityId {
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
            position,
            rotation_y_deg: yaw_deg,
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
                    seats: vec![
                        seat("driver", "driver", DRIVER_SEAT, DRIVER_EXIT, false),
                        seat("gunner", "gunner", GUNNER_SEAT, GUNNER_EXIT, mounted),
                    ],
                    zones,
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The gunner's seat in the car's `seats`.
const GUNNER: usize = 1;

/// A character beside the car, on `at`.
fn person(world: &mut gamecraft_world::World, name: &str, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A heavy machine gun's ball round: 40 g at 820 m/s, no spread, its card 20 mm of armour at
/// 800 m/s; a pistol-class round's card is 10 mm at 360 m/s. Both leave `height` metres over
/// their post and hurt a zone hardly at all, so that the zones stand through every round.
fn gun(height: f64, pistol: bool) -> Launcher {
    let (velocity, mass, bc, diameter, penetrator, mm, reference) = if pistol {
        (360.0, 0.008, 70.0, 9.0, 1.0, 10.0, 360.0)
    } else {
        (820.0, 0.040, 500.0, 12.7, 1.9, 20.0, 800.0)
    };
    Launcher {
        muzzle_velocity_mps: velocity,
        mass_kg: mass,
        ballistic_coefficient: bc,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 3.0,
        damage_per_joule: 0.001,
        muzzle_height_m: height,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(diameter),
        penetrator,
        penetration_mm: Some(mm),
        penetration_ref_mps: Some(reference),
        ..Launcher::default()
    }
}

/// The direction of a look, as `sim.fire` reads `yaw_deg` and `pitch_deg`.
fn aim_direction(yaw_deg: f64, pitch_deg: f64) -> [f64; 3] {
    let f = yaw_forward(yaw_deg);
    let (sin_p, cos_p) = deg_to_rad(pitch_deg).psin_cos();
    [f.x * cos_p, sin_p, f.z * cos_p]
}

/// A point of the entity's own frame turned by a pitch of `pitch_deg` about its own +x
/// (positive raises the front): the rotation the cradle makes about the trunnion.
fn raised_by(pitch_deg: f64, v: [f64; 3]) -> [f64; 3] {
    let (s, c) = deg_to_rad(pitch_deg).psin_cos();
    [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c]
}

/// A gun on a post at `at`, firing `height` metres up from where it stands.
fn add_gun(world: &mut gamecraft_world::World, name: &str, at: [f64; 3], height: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Launcher(gun(height, false))],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The scene on the flat: the car with its mount and `zones`, a gun ahead of it (north,
/// firing south), one behind it and one to its left, all `height` metres up and `x` off the
/// car's middle, and a fourth ahead of it over the car's middle `high` metres up; the gunner
/// beside its door. The heights are over the car's base as it stands once the world settled
/// (the car sinks some 8 cm on its springs, so a round aimed at a rest pose would fly over a
/// small part). The simulation, settled, and the ids of the car, the gunner and the four guns
/// (front, behind, left, high).
#[allow(clippy::type_complexity)]
fn flat(
    zones: Vec<VehicleZone>,
    height: f64,
    x: f64,
    high: f64,
) -> (Sim, EntityId, EntityId, [EntityId; 4]) {
    let mut world = common::flat_world(GROUND);
    let car = car(&mut world, CAR_AT, 0.0, 0.0, true, zones);
    let gunner = person(
        &mut world,
        "gunner",
        [
            CAR_AT[0] + GUNNER_EXIT[0],
            GROUND,
            CAR_AT[2] + GUNNER_EXIT[2],
        ],
    );
    // Let the car settle, then read where its base stands.
    let mut settled = Sim::new(world).unwrap();
    settled.step(30);
    let base_y = settled.world().entity(car).unwrap().position[1];
    let mut world = settled.into_world();
    let guns = [
        add_gun(
            &mut world,
            "front",
            [x, GROUND, CAR_AT[2] - RANGE_M],
            base_y + height,
        ),
        add_gun(
            &mut world,
            "behind",
            [x, GROUND, CAR_AT[2] + RANGE_M],
            base_y + height,
        ),
        add_gun(
            &mut world,
            "left",
            [CAR_AT[0] - RANGE_M, GROUND, CAR_AT[2] + TRUNNION[2]],
            base_y + height,
        ),
        add_gun(
            &mut world,
            "high",
            [CAR_AT[0], GROUND, CAR_AT[2] - RANGE_M],
            base_y + high,
        ),
    ];
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.take_events();
    (sim, car, gunner, guns)
}

/// Fires one round from `gun` along `yaw_deg` and `pitch_deg` and steps until its flight is
/// over: every event of the ticks it flew, in order.
fn shoot(sim: &mut Sim, gun: EntityId, yaw_deg: f64, pitch_deg: f64) -> Vec<Event> {
    sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
    let mut all = Vec::new();
    for _ in 0..660 {
        sim.step(1);
        all.extend(sim.take_events());
        if sim.projectiles().is_empty() && sim.tick() > 1 {
            break;
        }
    }
    all
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

/// The one event of a kind.
fn one(events: &[Event], name: &str) -> EventKind {
    let found = of_kind(events, name);
    assert_eq!(found.len(), 1, "{name}: {:?}", names(events));
    found[0].kind.clone()
}

/// The `vehicle_hit` of `events`, as (zone, point, normal, outcome).
fn hit(events: &[Event]) -> (String, [f64; 3], [f64; 3], VehicleOutcome) {
    let EventKind::VehicleHit {
        zone,
        point,
        normal,
        outcome,
        ..
    } = one(events, "vehicle_hit")
    else {
        panic!("a vehicle_hit")
    };
    (zone, point, normal, outcome)
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

fn near(a: [f64; 3], b: [f64; 3], within: f64) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| close(*x, *y, within))
}

/// An input record that looks at `yaw_deg` and `pitch_deg`.
fn look(yaw_deg: f64, pitch_deg: f64) -> Input {
    Input {
        yaw_deg,
        pitch_deg,
        ..Input::default()
    }
}

/// The gunner sits, and the mount turns to the look `yaw_deg`, `pitch_deg`: stepped until it
/// is there; the bearing is checked (the elevation is the look's in the car's own frame, which
/// a car on a slope tips). The mount as the last step left it.
fn turn_to(
    sim: &mut Sim,
    car: EntityId,
    gunner: EntityId,
    yaw_deg: f64,
    pitch_deg: f64,
) -> MountState {
    sim.set_input(gunner, look(yaw_deg, pitch_deg)).unwrap();
    // 30 degrees a second: a half turn and the cradle's whole travel are there in 12 seconds.
    sim.step(12 * 60);
    sim.take_events();
    let state = sim
        .mount(car, GUNNER)
        .expect("the gunner's seat has a mount");
    assert!(close(state.bearing_deg, yaw_deg, 1e-6), "{state:?}");
    state
}

/// The world point `height` metres over the car's base as it stands, at `x` and `z`.
fn over_base(sim: &Sim, car: EntityId, x: f64, height: f64, z: f64) -> [f64; 3] {
    [x, sim.world().entity(car).unwrap().position[1] + height, z]
}

/// The world point of the entity's own `local` point, as the entity stands.
fn world_point(standing: Orientation, base: [f64; 3], local: [f64; 3]) -> [f64; 3] {
    let turned = standing.turn(local);
    [
        base[0] + turned[0],
        base[1] + turned[1],
        base[2] + turned[2],
    ]
}

#[test]
fn a_shield_under_the_ring_is_met_where_the_ring_turned_it() {
    let (mut sim, car, gunner, guns) = flat(
        vec![shield(Some("ring")), engine()],
        SHIELD_ROUND_Y,
        OFF_CENTRE_X,
        SHIELD_ROUND_Y,
    );
    let [front, behind, left, _] = guns;
    assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
    // At rest the plate is ahead: a round from the front meets its thick face and stops; one
    // from the left passes where the flank is open (the chassis is no wall to a round).
    let (zone, point, normal, outcome) = hit(&shoot(&mut sim, front, 180.0, 0.0));
    assert_eq!(zone, "shield");
    assert_eq!(outcome, VehicleOutcome::Stops);
    assert!(near(normal, [0.0, 0.0, -1.0], 1e-6), "{normal:?}");
    assert!(
        near(
            point,
            over_base(
                &sim,
                car,
                OFF_CENTRE_X,
                SHIELD_ROUND_Y,
                CAR_AT[2] + SHIELD_AT[2] - SHIELD_SIZE[2] / 2.0
            ),
            5e-3
        ),
        "{point:?}"
    );
    let events = shoot(&mut sim, left, 270.0, 0.0);
    assert!(
        of_kind(&events, "vehicle_hit").is_empty(),
        "{:?}",
        names(&events)
    );

    // A quarter turn to the left: the plate stands on the car's left, its thick face west
    // (towards the left gun), its bare back east, 0.95 m from the ring's axis. The left gun
    // is the nearer: it stands at the ring's own distance ahead of the car and fires east
    // along the plate's middle, at x = -0.3, which is the plate's own x now.
    turn_to(&mut sim, car, gunner, 90.0, 0.0);
    let events = shoot(&mut sim, front, 180.0, 0.0);
    assert!(
        of_kind(&events, "vehicle_hit").is_empty(),
        "the front is open: {:?}",
        names(&events)
    );
    let (zone, point, normal, outcome) = hit(&shoot(&mut sim, left, 270.0, 0.0));
    assert_eq!(zone, "shield");
    assert_eq!(
        outcome,
        VehicleOutcome::Stops,
        "its thick face is towards the left gun"
    );
    assert!(near(normal, [-1.0, 0.0, 0.0], 1e-6), "{normal:?}");
    assert!(
        near(
            point,
            over_base(
                &sim,
                car,
                CAR_AT[0] - (TRUNNION[2] - SHIELD_AT[2]) - SHIELD_SIZE[2] / 2.0,
                SHIELD_ROUND_Y,
                CAR_AT[2] + TRUNNION[2]
            ),
            5e-3
        ),
        "{point:?}"
    );

    // Half a turn: the plate is behind the car, its thick face towards the rear gun.
    turn_to(&mut sim, car, gunner, 180.0, 0.0);
    let (zone, point, normal, outcome) = hit(&shoot(&mut sim, behind, 0.0, 0.0));
    assert_eq!(zone, "shield");
    assert_eq!(outcome, VehicleOutcome::Stops);
    assert!(near(normal, [0.0, 0.0, 1.0], 1e-6), "{normal:?}");
    assert!(
        near(
            point,
            over_base(
                &sim,
                car,
                CAR_AT[0] + OFF_CENTRE_X,
                SHIELD_ROUND_Y,
                CAR_AT[2] + 2.0 * TRUNNION[2] - SHIELD_AT[2] + SHIELD_SIZE[2] / 2.0
            ),
            5e-3
        ),
        "{point:?}"
    );
    // From the front the plate no longer protects: the round goes through its bare back and
    // flies on.
    let (zone, _, normal, outcome) = hit(&shoot(&mut sim, front, 180.0, 0.0));
    assert_eq!(zone, "shield");
    assert_eq!(outcome, VehicleOutcome::Through, "nothing behind the plate");
    assert!(near(normal, [0.0, 0.0, -1.0], 1e-6), "{normal:?}");
}

#[test]
fn a_zone_of_the_hull_does_not_turn_with_the_mount() {
    let (mut sim, car, gunner, guns) = flat(
        vec![shield(Some("ring")), engine()],
        ENGINE_ROUND_Y,
        0.0,
        ENGINE_ROUND_Y,
    );
    let [front, _, _, _] = guns;
    assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
    let (zone, before, normal, outcome) = hit(&shoot(&mut sim, front, 180.0, 0.0));
    assert_eq!(zone, "engine");
    assert_eq!(
        outcome,
        VehicleOutcome::Through,
        "a heavy round goes through 10 mm and ends in the engine"
    );
    assert!(near(normal, [0.0, 0.0, -1.0], 1e-6), "{normal:?}");
    turn_to(&mut sim, car, gunner, 180.0, 0.0);
    let (zone, after, normal, outcome) = hit(&shoot(&mut sim, front, 180.0, 0.0));
    assert_eq!(zone, "engine");
    assert_eq!(outcome, VehicleOutcome::Through);
    assert!(near(normal, [0.0, 0.0, -1.0], 1e-6), "{normal:?}");
    assert!(near(before, after, 1e-6), "{before:?} vs {after:?}");
    assert!(
        near(
            after,
            over_base(
                &sim,
                car,
                0.0,
                ENGINE_ROUND_Y,
                CAR_AT[2] + ENGINE_AT[2] - ENGINE_SIZE[2] / 2.0
            ),
            5e-3
        ),
        "{after:?}"
    );
}

#[test]
fn a_zone_under_the_cradle_rises_with_the_elevation() {
    // Where the end of the bar is once the cradle raised it 30 degrees about the trunnion,
    // over the car's base as the document places it.
    let face_rel = [
        RECEIVER_AT[0] - TRUNNION[0],
        RECEIVER_AT[1] - TRUNNION[1],
        RECEIVER_AT[2] - RECEIVER_SIZE[2] / 2.0 - TRUNNION[2],
    ];
    let turned = raised_by(30.0, face_rel);
    let face = [
        TRUNNION[0] + turned[0],
        TRUNNION[1] + turned[1],
        TRUNNION[2] + turned[2],
    ];
    assert!(face[1] > RECEIVER_AT[1] + 0.2, "the end went up: {face:?}");
    let (mut sim, car, gunner, guns) = flat(vec![receiver()], RECEIVER_ROUND_Y, 0.0, face[1]);
    let base = sim.world().entity(car).unwrap().position;
    let at = [base[0] + face[0], base[1] + face[1], base[2] + face[2]];
    let [front, _, _, high] = guns;
    assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
    // At rest the bar is level: a round over its middle meets its end, face on.
    let (zone, point, normal, outcome) = hit(&shoot(&mut sim, front, 180.0, 0.0));
    assert_eq!(zone, "receiver");
    assert_eq!(outcome, VehicleOutcome::Stops);
    assert!(near(normal, [0.0, 0.0, -1.0], 1e-6), "{normal:?}");
    assert!(
        near(
            point,
            over_base(
                &sim,
                car,
                0.0,
                RECEIVER_ROUND_Y,
                CAR_AT[2] + RECEIVER_AT[2] - RECEIVER_SIZE[2] / 2.0
            ),
            5e-3
        ),
        "{point:?}"
    );
    // Raised 30 degrees about the trunnion: the bar tips up, and the round passes under it.
    let raised = turn_to(&mut sim, car, gunner, 0.0, 30.0);
    assert!(close(raised.elevation_deg, 30.0, 1e-6), "{raised:?}");
    let events = shoot(&mut sim, front, 180.0, 0.0);
    assert!(
        of_kind(&events, "vehicle_hit").is_empty(),
        "{:?}",
        names(&events)
    );
    // The face it meets now is the end's, turned up by the elevation.
    let standing = sim.world().entity(car).unwrap().orientation();
    let (zone, point, normal, outcome) = hit(&shoot(&mut sim, high, 180.0, 0.0));
    assert_eq!(zone, "receiver");
    assert_eq!(outcome, VehicleOutcome::Stops);
    assert!(
        near(
            normal,
            standing.turn(raised_by(30.0, [0.0, 0.0, -1.0])),
            1e-6
        ),
        "{normal:?}"
    );
    assert!(near(point, at, 2e-2), "{point:?} vs {at:?}");
}

/// The hill of the slope scene: a box of 10 degrees, its top under the car.
fn hill_draft() -> EntityDraft {
    EntityDraft {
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
    }
}

#[test]
fn a_zone_under_the_ring_turns_with_the_vehicle_s_pitch_too() {
    // The car on a hill of 10 degrees, pitched with it and held by its driver's brake, its
    // shield under the ring: the face a round meets is the rest's face turned by the mount
    // and then by the car as it stands on the slope.
    let turned = Orientation {
        yaw_deg: 0.0,
        pitch_deg: SLOPE_DEG,
        roll_deg: 0.0,
    };
    let up = turned.turn([0.0, 1.0, 0.0]);
    let top = turned.turn([0.0, HILL[1], 0.0]);
    let through = [
        HILL_CENTRE[0] + top[0],
        HILL_CENTRE[1] + top[1],
        HILL_CENTRE[2] + top[2],
    ];
    // The height of the slope's surface over (`x`, `z`).
    let on_slope =
        |x: f64, z: f64| through[1] - (up[0] * (x - through[0]) + up[2] * (z - through[2])) / up[1];
    let height = REST_M + RADIUS_M + 0.01;
    let at = [
        through[0] + up[0] * height,
        through[1] + up[1] * height,
        through[2] + up[2] * height,
    ];
    let mut world = common::flat_world(GROUND);
    world.add_entity(hill_draft()).unwrap();
    // The car settles on its springs on the slope, its driver holding the brake. A first
    // simulation of the car and its driver alone says where it stands then; the scene is made
    // from that pose, so a round flies over the plate's middle as the car really is.
    let settled = {
        let mut first = common::flat_world(GROUND);
        first.add_entity(hill_draft()).unwrap();
        let car = car(
            &mut first,
            at,
            0.0,
            SLOPE_DEG,
            true,
            vec![shield(Some("ring"))],
        );
        let exit = first.entity(car).unwrap().orientation().turn(DRIVER_EXIT);
        let driver = person(
            &mut first,
            "driver",
            [
                at[0] + exit[0],
                on_slope(at[0] + exit[0], at[2] + exit[2]) + 0.05,
                at[2] + exit[2],
            ],
        );
        let mut sim = Sim::new(first).unwrap();
        sim.enter(driver, car, Some("driver")).unwrap();
        sim.set_input(
            driver,
            Input {
                brake: 1.0,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(120);
        sim.world().entity(car).unwrap().position
    };
    let base = settled;
    let car = car(
        &mut world,
        base,
        0.0,
        SLOPE_DEG,
        true,
        vec![shield(Some("ring"))],
    );
    let facing = world.entity(car).unwrap().orientation();
    let exit = facing.turn(GUNNER_EXIT);
    let driver_exit = facing.turn(DRIVER_EXIT);
    let driver = person(
        &mut world,
        "driver",
        [
            base[0] + driver_exit[0],
            on_slope(base[0] + driver_exit[0], base[2] + driver_exit[2]) + 0.05,
            base[2] + driver_exit[2],
        ],
    );
    let gunner = person(
        &mut world,
        "gunner",
        [
            base[0] + exit[0],
            on_slope(base[0] + exit[0], base[2] + exit[2]) + 0.05,
            base[2] + exit[2],
        ],
    );
    // The plate's thick face at the rest bearing, as the car stands; the rear face, where a
    // half turn puts it.
    let face_centre = [
        SHIELD_AT[0],
        SHIELD_AT[1],
        SHIELD_AT[2] - SHIELD_SIZE[2] / 2.0,
    ];
    let front_face = world_point(facing, base, face_centre);
    let rear_face = world_point(
        facing,
        base,
        [
            face_centre[0],
            face_centre[1],
            2.0 * TRUNNION[2] - face_centre[2],
        ],
    );
    // The guns stand 20 m back along their round's way from the face, up the slope ahead of
    // the car and down the slope behind it, and fire along the slope through the face (a
    // launcher's round leaves `muzzle_height_m` over its entity: the post stands where the
    // way back meets the hill, and the height is the face's over it; the post is no lower
    // than the hill there, so the height stays above 0).
    let (down, up_hill) = (
        aim_direction(180.0, -SLOPE_DEG),
        aim_direction(0.0, SLOPE_DEG),
    );
    // The post stands on the hill where the hill is above the ground, and on the ground
    // where the hill's top has sunk below it (the hill slopes down towards the rear gun).
    let post = |face: [f64; 3], dir: [f64; 3]| {
        let x = face[0] - dir[0] * RANGE_M;
        let z = face[2] - dir[2] * RANGE_M;
        [x, on_slope(x, z).max(GROUND), z]
    };
    // A launcher's round leaves `muzzle_height_m` over its entity, so the post stands on the
    // hill under the way back and the muzzle a hand over it.
    const MUZZLE_OVER_POST_M: f64 = 0.1;
    let (front, behind) = (post(front_face, down), post(rear_face, up_hill));
    let front_gun = add_gun(&mut world, "front", front, MUZZLE_OVER_POST_M);
    let behind_gun = add_gun(&mut world, "behind", behind, MUZZLE_OVER_POST_M);
    let mut sim = Sim::new(world).unwrap();
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.set_input(
        driver,
        Input {
            brake: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(30);
    sim.take_events();
    assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
    let standing = sim.world().entity(car).unwrap().orientation();
    assert!(standing.pitch_deg > 5.0, "{standing:?}");
    // The faces as the car stands now, and the pitch of the way from each muzzle to its face,
    // so the round meets the face's middle whatever the post's height.
    let live = sim.world().entity(car).unwrap().position;
    let front_face = world_point(standing, live, face_centre);
    let muzzle_of = |at: [f64; 3]| [at[0], at[1] + MUZZLE_OVER_POST_M, at[2]];
    let pitch_to = |from: [f64; 3], to: [f64; 3]| {
        let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
        let flat = (dx * dx + dz * dz).sqrt();
        rad_to_deg((to[1] - from[1]).patan2(flat))
    };
    let front_pitch = pitch_to(muzzle_of(front), front_face);
    // From up the slope: the thick face, turned by the mount and by the car's pitch.
    let events = shoot(&mut sim, front_gun, 180.0, front_pitch);
    let (zone, point, normal, outcome) = hit(&events);
    assert_eq!(zone, "shield");
    assert_eq!(outcome, VehicleOutcome::Stops);
    let want = standing
        .then(RingMount::orientation(0.0, 0.0))
        .turn([0.0, 0.0, -1.0]);
    assert!(near(normal, want, 1e-3), "{normal:?} vs {want:?}");
    assert!(normal[1] > 0.1, "the face looks up the slope: {normal:?}");
    assert!(near(point, front_face, 5e-2), "{point:?} vs {front_face:?}");
    // Half a turn: from down the slope, the thick face again, its normal the mount's turn
    // and the car's pitch. The rear face as the car stands after the turn.
    turn_to(&mut sim, car, gunner, 180.0, 0.0);
    let standing = sim.world().entity(car).unwrap().orientation();
    let live = sim.world().entity(car).unwrap().position;
    let rear_face = world_point(
        standing,
        live,
        [
            face_centre[0],
            face_centre[1],
            2.0 * TRUNNION[2] - face_centre[2],
        ],
    );
    let behind_pitch = pitch_to(muzzle_of(behind), rear_face);
    let events = shoot(&mut sim, behind_gun, 0.0, behind_pitch);
    let (zone, point, normal, outcome) = hit(&events);
    assert_eq!(zone, "shield");
    assert_eq!(outcome, VehicleOutcome::Stops);
    let want = standing
        .then(RingMount::orientation(180.0, 0.0))
        .turn([0.0, 0.0, -1.0]);
    assert!(near(normal, want, 1e-3), "{normal:?} vs {want:?}");
    assert!(near(point, rear_face, 5e-2), "{point:?} vs {rear_face:?}");
}

#[test]
fn the_same_shots_at_the_turned_zones_give_the_same_hash() {
    let play = || {
        let (mut sim, car, gunner, guns) = flat(
            vec![shield(Some("ring")), engine()],
            SHIELD_ROUND_Y,
            OFF_CENTRE_X,
            SHIELD_ROUND_Y,
        );
        let [front, behind, _, _] = guns;
        sim.enter(gunner, car, Some("gunner")).unwrap();
        shoot(&mut sim, front, 180.0, 0.0);
        turn_to(&mut sim, car, gunner, 90.0, 0.0);
        shoot(&mut sim, front, 180.0, 0.0);
        turn_to(&mut sim, car, gunner, 180.0, 0.0);
        shoot(&mut sim, behind, 0.0, 0.0);
        (sim.state_hash(), sim.tick())
    };
    assert_eq!(play(), play());
}

#[test]
fn a_zone_without_on_is_met_as_before() {
    // The same plate, not under the ring: the mount turns under it and it stays ahead.
    let (mut sim, car, gunner, guns) = flat(
        vec![shield(None), engine()],
        SHIELD_ROUND_Y,
        OFF_CENTRE_X,
        SHIELD_ROUND_Y,
    );
    let [front, _, _, _] = guns;
    sim.enter(gunner, car, Some("gunner")).unwrap();
    let (zone, before, normal, outcome) = hit(&shoot(&mut sim, front, 180.0, 0.0));
    assert_eq!(zone, "shield");
    assert_eq!(outcome, VehicleOutcome::Stops);
    assert!(near(normal, [0.0, 0.0, -1.0], 1e-6), "{normal:?}");
    turn_to(&mut sim, car, gunner, 180.0, 0.0);
    let (zone, after, normal, outcome) = hit(&shoot(&mut sim, front, 180.0, 0.0));
    assert_eq!(zone, "shield");
    assert_eq!(
        outcome,
        VehicleOutcome::Stops,
        "its thick face is still towards the front"
    );
    assert!(near(normal, [0.0, 0.0, -1.0], 1e-6), "{normal:?}");
    assert!(near(before, after, 1e-6), "{before:?} vs {after:?}");
}
