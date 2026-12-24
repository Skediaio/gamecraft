//! Ring mounts in the simulation (`docs/design/physics.md`, *A ring mount*): the gunner's
//! look turns the ring and the cradle at their rates and within their limits; what is outside
//! them is refused by name; a shot leaves the mount's muzzle along its bore with the vehicle's
//! velocity added and hits where the firing solution says, from a still and from a moving
//! vehicle; the gunner's own launcher stays quiet; and a mount is in the state hash only once
//! its gunner sits there.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::aim::{AIM_TOLERANCE_M, aim_point, solve_moving};
use gamecraft_sim::{DT, EventKind, Input, MountState, Sim, VehicleInput};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Health, Launcher, RingMount, Seat, Shape,
    ShapeKind, Vehicle, Wheel,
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
/// The car's seats in its own frame: the driver in front on the left, the gunner behind on
/// the right, each leaving to its own side.
const DRIVER_SEAT: [f64; 3] = [-0.4, 0.0, -0.5];
const GUNNER_SEAT: [f64; 3] = [0.4, 0.0, 0.2];
const DRIVER_EXIT: [f64; 3] = [-1.6, 0.0, -0.5];
const GUNNER_EXIT: [f64; 3] = [1.6, 0.0, 0.2];
/// Where the car stands: facing north (-z).
const CAR_AT: [f64; 3] = [0.0, START_Y, 100.0];
const DRIVER_AT: [f64; 3] = [-1.6, GROUND, 99.5];
const GUNNER_AT: [f64; 3] = [1.6, GROUND, 100.2];
/// The ring's axis, 0.5 m over the roof and a little behind the middle, and the muzzle of
/// the weapon on its cradle: 1 m ahead of the axis and 0.1 m above it.
const TRUNNION: [f64; 3] = [0.0, 1.1, 0.2];
const MUZZLE: [f64; 3] = [0.0, 1.2, -0.8];
/// The gunner's seat in the car's `seats`.
const GUNNER: usize = 1;

/// A launcher without dispersion and a long magazine: every shot flies where it is aimed.
fn gun() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 199.6,
        dispersion_mrad: 0.0,
        magazine: 100,
        ..Launcher::default()
    }
}

/// The ring mount of the gunner's seat, with the sector the ring moves in (`None`: it goes
/// round).
fn mount(traverse: Option<[f64; 2]>) -> RingMount {
    RingMount {
        ring: "ring".into(),
        cradle: "cradle".into(),
        trunnion: TRUNNION,
        muzzle: MUZZLE,
        ring_axis: None,
        launcher: gun(),
        traverse,
        elevation: [-10.0, 60.0],
        traverse_deg_s: 30.0,
        elevation_deg_s: 20.0,
    }
}

/// A car with a driver's seat and a gunner's seat that has the mount `ring`: the box with a
/// body, the vehicle whose steering wheels are in front (the entity's -z) and driven wheels
/// behind.
fn mount_car(
    world: &mut gamecraft_world::World,
    name: &str,
    position: [f64; 3],
    ring: Option<RingMount>,
) -> EntityId {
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
                        Seat {
                            mount: ring,
                            ..seat("gunner", "gunner", GUNNER_SEAT, GUNNER_EXIT)
                        },
                    ],
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A character of the scene, with a launcher where `launcher` says.
fn person(
    world: &mut gamecraft_world::World,
    name: &str,
    at: [f64; 3],
    launcher: Option<Launcher>,
) -> EntityId {
    let mut components = vec![Component::Character(Character::default())];
    components.extend(launcher.map(Component::Launcher));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A character to shoot at: 100 m ahead of the car's rest, with a health to lose.
fn target(world: &mut gamecraft_world::World, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Target".into(),
            position: at,
            components: vec![
                Component::Character(common::at_rest(Character::default())),
                Component::Health(Health {
                    max: 100.0,
                    current: 100.0,
                    armor: 0.0,
                    blood_volume_ml: None,
                    bleed_down_share: None,
                    incapacitation: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The scene: flat ground, the car with its mount and two characters beside it. The
/// simulation, settled, and the ids of the car, the driver and the gunner.
fn scene(ring: Option<RingMount>) -> (Sim, EntityId, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = mount_car(&mut world, "Car", CAR_AT, ring);
    let driver = person(&mut world, "driver", DRIVER_AT, None);
    let gunner = person(&mut world, "gunner", GUNNER_AT, None);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, car, driver, gunner)
}

/// The gunner in its seat, looking where `yaw_deg` and `pitch_deg` say.
fn seated_gunner(sector: Option<[f64; 2]>) -> (Sim, EntityId, EntityId) {
    let (mut sim, car, _driver, gunner) = scene(Some(mount(sector)));
    assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
    (sim, car, gunner)
}

/// An input record that looks at `yaw_deg` and `pitch_deg`, and holds `fire` where `fire`
/// says.
fn look(yaw_deg: f64, pitch_deg: f64, fire: bool) -> Input {
    Input {
        yaw_deg,
        pitch_deg,
        fire,
        ..Input::default()
    }
}

/// The mount of the gunner's seat as the last step left it.
fn at(sim: &Sim, car: EntityId) -> MountState {
    sim.mount(car, GUNNER)
        .expect("the gunner's seat has a mount")
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// Arrived, to the last bit a turn of a degree a tick leaves: the mount steps by its rate and
/// lands within a few ulps of the target derived through the angles of a look.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 4.0 * f64::EPSILON * 360.0
}

#[test]
fn the_ring_and_the_cradle_follow_the_look_at_their_rates() {
    let (mut sim, car, gunner) = seated_gunner(None);
    // As its gunner finds it: at its rest, going nowhere, a full magazine.
    let rest = at(&sim, car);
    assert!(
        near(rest.bearing_deg, 0.0) && near(rest.elevation_deg, 0.0),
        "{rest:?}"
    );
    assert!(near(rest.target_bearing_deg, 0.0) && near(rest.target_elevation_deg, 0.0));
    assert_eq!(rest.magazine.left, 100);
    assert_eq!(sim.vehicle(car).unwrap().mounts.len(), 2);
    assert!(sim.vehicle(car).unwrap().mounts[0].is_none());
    // The muzzle at rest: where the document puts it, over the car's base.
    let aim = sim.mount_aim_of(gunner).unwrap();
    let base = common::pos(&sim, car);
    assert!(
        (aim.muzzle[0] - base[0]).abs() < 1e-4
            && (aim.muzzle[1] - base[1] - MUZZLE[1]).abs() < 1e-4
            && (aim.muzzle[2] - base[2] - MUZZLE[2]).abs() < 1e-4,
        "{aim:?}"
    );
    assert!(
        near(aim.yaw_deg, 0.0) && near(aim.pitch_deg, 0.0),
        "{aim:?}"
    );

    // Looking 90 degrees to the left: the ring turns at 30 degrees a second, half a degree
    // a tick, and is there in three seconds.
    sim.set_input(gunner, look(90.0, 0.0, false)).unwrap();
    sim.step(1);
    let one = at(&sim, car);
    assert!(near(one.target_bearing_deg, 90.0), "{one:?}");
    assert!(near(one.bearing_deg, 0.5), "{one:?}");
    sim.step(179);
    assert!(near(at(&sim, car).bearing_deg, 90.0), "{:?}", at(&sim, car));
    sim.step(30);
    assert!(
        near(at(&sim, car).bearing_deg, 90.0),
        "it stays where it arrived"
    );
    // The gunner turns with the ring.
    let facing = sim.world().entity(gunner).unwrap().rotation_y_deg;
    assert!(near(facing, 90.0), "{facing}");
    // The muzzle swung round the ring's axis (the car still settles a hair: where it is
    // now).
    let base = common::pos(&sim, car);
    let aim = sim.mount_aim_of(gunner).unwrap();
    assert!(
        (aim.muzzle[0] - base[0] + 1.0).abs() < 1e-4
            && (aim.muzzle[1] - base[1] - MUZZLE[1]).abs() < 1e-4
            && (aim.muzzle[2] - base[2] - TRUNNION[2]).abs() < 1e-4,
        "{aim:?}"
    );
    assert!(near(aim.yaw_deg, 90.0), "{aim:?}");
    // The shortest way round: from 90 to 350 is 100 degrees back through 0, not 260 on.
    sim.set_input(gunner, look(350.0, 0.0, false)).unwrap();
    sim.step(1);
    assert!(near(at(&sim, car).bearing_deg, 89.5), "{:?}", at(&sim, car));

    // The cradle raises at 20 degrees a second: level to the gunner's look of 80 degrees,
    // which is past its limit of 60.
    sim.set_input(gunner, look(350.0, 80.0, false)).unwrap();
    sim.step(1);
    assert!(
        near(at(&sim, car).target_elevation_deg, 60.0)
            && near(at(&sim, car).elevation_deg, DT * 20.0),
        "{:?}",
        at(&sim, car)
    );
    sim.step(179);
    assert!(
        near(at(&sim, car).elevation_deg, 60.0),
        "{:?}",
        at(&sim, car)
    );
    sim.step(60);
    assert!(
        near(at(&sim, car).elevation_deg, 60.0),
        "it stops at its limit"
    );
    // And lowers to -10, its other limit.
    sim.set_input(gunner, look(350.0, -30.0, false)).unwrap();
    sim.step(211);
    let low = at(&sim, car);
    assert!(
        near(low.target_elevation_deg, -10.0) && near(low.elevation_deg, -10.0),
        "{low:?}"
    );
    // The bore points down 10 degrees in the world, from the muzzle's height.
    let aim = sim.mount_aim_of(gunner).unwrap();
    assert!(
        near(aim.pitch_deg, -10.0) && near(aim.yaw_deg, 350.0),
        "{aim:?}"
    );
}

#[test]
fn the_mount_stays_within_its_sector_and_refuses_what_is_outside() {
    // A front arc: -120 to 120.
    let (mut sim, car, gunner) = seated_gunner(Some([-120.0, 120.0]));
    sim.set_input(gunner, look(150.0, 0.0, false)).unwrap();
    sim.step(1);
    assert!(
        near(at(&sim, car).target_bearing_deg, 120.0),
        "{:?}",
        at(&sim, car)
    );
    sim.step(240);
    let stopped = at(&sim, car);
    assert!(near(stopped.bearing_deg, 120.0), "{stopped:?}");
    // Said by vehicle.aim too, with the nearest the ring reaches.
    let why = sim
        .aim_mount(car, None, Some(170.0), None)
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("yaw_deg 170") && why.contains("-120 to 120"),
        "{why}"
    );
    let why = sim
        .aim_mount(car, None, None, Some(70.0))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("pitch_deg 70") && why.contains("-10 to 60"),
        "{why}"
    );
    // Nothing changed.
    assert_eq!(at(&sim, car), stopped);
    // What is inside is taken, and the mount goes there.
    sim.aim_mount(car, Some("gunner"), Some(-90.0), Some(10.0))
        .unwrap();
    sim.step(700);
    let aimed = at(&sim, car);
    assert!(
        near(aimed.bearing_deg, -90.0) && near(aimed.elevation_deg, 10.0),
        "{aimed:?}"
    );
    let why = sim
        .aim_mount(car, Some("driver"), Some(0.0), None)
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("\"driver\"") && why.contains("mounts are on \"gunner\""),
        "{why}"
    );
    let why = sim
        .aim_mount(car, None, Some(f64::NAN), None)
        .unwrap_err()
        .to_string();
    assert!(why.contains("`yaw_deg` is NaN"), "{why}");

    // A rear arc: the mount's rest is outside it. Either end is 100 degrees from the rest:
    // it swings to the start at its rate, 30 degrees a second.
    let (mut sim, car, gunner) = seated_gunner(Some([100.0, 260.0]));
    sim.step(1);
    let swung = at(&sim, car);
    assert!(
        near(swung.bearing_deg, 0.5) && near(swung.target_bearing_deg, 100.0),
        "{swung:?}"
    );
    sim.step(198);
    assert_eq!(
        at(&sim, car).bearing_deg,
        99.5,
        "three seconds and a tick short"
    );
    sim.step(2);
    assert!(
        near(at(&sim, car).bearing_deg, 100.0),
        "{:?}",
        at(&sim, car)
    );
    sim.set_input(gunner, look(180.0, 0.0, false)).unwrap();
    sim.step(160);
    assert!(
        near(at(&sim, car).bearing_deg, 180.0),
        "{:?}",
        at(&sim, car)
    );
    // Looking over the bonnet, out of the rear arc: the nearest end is 100.
    sim.set_input(gunner, look(10.0, 0.0, false)).unwrap();
    sim.step(1);
    assert!(
        near(at(&sim, car).target_bearing_deg, 100.0),
        "{:?}",
        at(&sim, car)
    );
    let why = sim
        .aim_mount(car, None, Some(0.0), None)
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("100 to 260") && why.contains("nearest it reaches is 100"),
        "{why}"
    );
    // Between the ends the long way round the sector: -100 is 260.
    sim.aim_mount(car, None, Some(-100.0), None).unwrap();
    assert!(
        near(at(&sim, car).target_bearing_deg, -100.0),
        "{:?}",
        at(&sim, car)
    );
    // The gunner's look is where the mount is going, so it keeps going there.
    sim.step(170);
    assert!(
        near(at(&sim, car).bearing_deg, -100.0),
        "{:?}",
        at(&sim, car)
    );
}

#[test]
fn a_mount_without_a_gunner_does_not_turn_and_says_why() {
    let (mut sim, car, driver, _gunner) = scene(Some(mount(None)));
    let why = sim
        .aim_mount(car, None, Some(90.0), None)
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("nobody sits in the seat \"gunner\"") && why.contains("vehicle.enter"),
        "{why}"
    );
    // It did not move, and nothing is kept of it.
    sim.step(60);
    let rest = at(&sim, car);
    assert!(
        rest == MountState::fresh(&mount(None)),
        "nobody serves it: {rest:?}"
    );
    assert!(sim.mount_at(driver).is_none());
    assert!(sim.mount(driver, GUNNER).is_none());
    // Not a vehicle at all, and a vehicle without any mount.
    let why = sim.aim_mount(driver, None, Some(90.0), None).unwrap_err();
    assert!(matches!(why, gamecraft_sim::SimError::NotAVehicle(_)));
    let (mut bare, bare_car, _driver, _gunner) = scene(None);
    let why = bare
        .aim_mount(bare_car, None, Some(90.0), None)
        .unwrap_err()
        .to_string();
    assert!(why.contains("no seat with a mount"), "{why}");
    assert!(bare.mount(bare_car, GUNNER).is_none());
    assert!(bare.mount_aim_of(_gunner).is_none());
}

/// Solves for the mount's bore from where the car stands now, turns the mount there, fires
/// one round and gives the hit and the aim point it was solved for.
fn shoot_at(
    sim: &mut Sim,
    car: EntityId,
    gunner: EntityId,
    target: EntityId,
) -> ([f64; 3], [f64; 3]) {
    let aim = sim.mount_aim_of(gunner).unwrap();
    let launcher = sim.launcher_of(gunner).unwrap();
    let gun = gamecraft_sim::combat::card_at(sim.world(), launcher, 0)
        .map_or_else(|| launcher.clone(), |card| card.gun(launcher));
    let wanted = aim_point(sim.world().entity(target).unwrap());
    let s = solve_moving(
        sim.world(),
        sim.heights(),
        aim.muzzle,
        &gun,
        wanted,
        aim.velocity,
    );
    assert!(s.reachable && s.miss_m.unwrap() <= AIM_TOLERANCE_M, "{s:?}");
    // The look the bore is the solution's, less what its zero raises it over the look.
    let look_pitch = s.pitch_deg - sim.zero_elevation_deg(gunner, launcher);
    sim.aim_mount(car, Some("gunner"), Some(s.yaw_deg), Some(look_pitch))
        .unwrap();
    // The mount arrives: the ring at 30 and the cradle at 20 degrees a second.
    for _ in 0..900 {
        sim.step(1);
        let state = sim.mount(car, GUNNER).unwrap();
        if close(state.bearing_deg, state.target_bearing_deg)
            && close(state.elevation_deg, state.target_elevation_deg)
        {
            break;
        }
    }
    let state = sim.mount(car, GUNNER).unwrap();
    assert!(
        close(state.bearing_deg, state.target_bearing_deg)
            && close(state.elevation_deg, state.target_elevation_deg),
        "the mount did not arrive: {state:?}"
    );
    let now = sim.mount_aim_of(gunner).unwrap();
    // The mount's bore, in the world, is the solution's: the simulation derives the ring's
    // bearing and the cradle's elevation from the look through the same angles.
    assert!(
        (now.yaw_deg - s.yaw_deg).abs() < 2e-6 && (now.pitch_deg - s.pitch_deg).abs() < 2e-6,
        "the bore is where the solution says: {now:?} vs {s:?}"
    );
    sim.set_input(gunner, look(now.yaw_deg, now.pitch_deg, true))
        .unwrap();
    sim.step(1);
    assert_eq!(
        sim.mount(car, GUNNER).unwrap().magazine.left,
        99,
        "it fired"
    );
    // What left is the solution's shot: from the muzzle, along the bore with the vehicle's
    // velocity added (less a tick's drag: 800 m/s at a coefficient of 200).
    let left = sim.projectiles()[0].clone();
    let bore = gamecraft_sim::combat::aim_direction(s.yaw_deg, s.pitch_deg);
    let v = gun.muzzle_velocity_mps;
    // (The car creeps a hair while the mount turns: where the muzzle is now.)
    let now_muzzle = sim.mount_aim_of(gunner).unwrap().muzzle;
    assert!(
        (0..3).all(|i| (left.muzzle[i] - now_muzzle[i]).abs() < 0.05),
        "it left from the muzzle: {:?} vs {:?}",
        left.muzzle,
        now_muzzle
    );
    for i in 0..3 {
        let wanted = bore[i] * v + aim.velocity[i];
        assert!(
            (left.velocity[i] - wanted).abs() < v * 0.02,
            "velocity {:?} vs solution {:?} + inherit {:?}",
            left.velocity,
            [bore[0] * v, bore[1] * v, bore[2] * v],
            aim.velocity
        );
    }
    sim.set_input(gunner, look(now.yaw_deg, now.pitch_deg, false))
        .unwrap();
    let mut hit = None;
    for _ in 0..240 {
        sim.step(1);
        hit = sim.take_events().into_iter().find_map(|e| match e.kind {
            EventKind::Hit {
                shooter,
                target: who,
                point,
                ..
            } if shooter == gunner => Some((who, point)),
            _ => None,
        });
        if hit.is_some() {
            break;
        }
    }
    let (who, point) = hit.expect("no hit");
    assert_eq!(who, Some(target), "hit {point:?}");
    (point, wanted)
}

#[test]
fn a_round_leaves_the_muzzle_along_the_bore_and_hits_where_the_solution_says() {
    let mut world = common::flat_world(GROUND);
    let car = mount_car(&mut world, "Car", CAR_AT, Some(mount(None)));
    let gunner = person(&mut world, "gunner", GUNNER_AT, None);
    // 100 m dead ahead of the car and 2 m to the right, standing on the ground.
    let target = target(&mut world, [2.0, GROUND, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
    let speed = sim.vehicle(car).unwrap().speed_mps;
    assert!(speed.abs() < 1e-6, "{speed}");
    let (point, wanted) = shoot_at(&mut sim, car, gunner, target);
    // It enters the capsule close to the chest it was solved for.
    // It enters the capsule close to the chest, from the front (the capsule's surface is
    // 0.3 m before its axis).
    assert!(
        (point[1] - wanted[1]).abs() < 0.1 && (point[0] - wanted[0]).abs() < 0.1,
        "{point:?} vs {wanted:?}"
    );
    assert!(
        (point[2] - wanted[2]).abs() < 0.35,
        "{point:?} vs {wanted:?}"
    );
}

#[test]
fn a_round_from_a_moving_vehicle_carries_its_velocity_and_still_hits() {
    let mut world = common::flat_world(GROUND);
    let car = mount_car(&mut world, "Car", CAR_AT, Some(mount(None)));
    let driver = person(&mut world, "driver", DRIVER_AT, None);
    let gunner = person(&mut world, "gunner", GUNNER_AT, None);
    let target = target(&mut world, [-3.0, GROUND, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    assert_eq!(sim.enter(driver, car, Some("driver")).unwrap(), 0);
    assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    // It gets up to speed towards the target.
    let mut speed = 0.0;
    for _ in 0..300 {
        sim.step(1);
        speed = sim.vehicle(car).unwrap().speed_mps;
    }
    assert!(speed > 5.0, "the car barely moves: {speed}");
    let before = common::pos(&sim, car);
    let aim = sim.mount_aim_of(gunner).unwrap();
    // The vehicle's velocity: along its facing, north.
    assert!(
        aim.velocity[2] < -5.0 && aim.velocity[0].abs() < 0.1,
        "{aim:?}"
    );
    let (point, wanted) = shoot_at(&mut sim, car, gunner, target);
    // It enters the capsule close to the chest, from the front (the capsule's surface is
    // 0.3 m before its axis).
    assert!(
        (point[1] - wanted[1]).abs() < 0.1 && (point[0] - wanted[0]).abs() < 0.1,
        "{point:?} vs {wanted:?}"
    );
    assert!(
        (point[2] - wanted[2]).abs() < 0.35,
        "{point:?} vs {wanted:?}"
    );
    let after = common::pos(&sim, car);
    assert!(
        after[2] < before[2] - 1.0,
        "it kept driving: {before:?} {after:?}"
    );
    // The solution for a moving vehicle is not the one for a still one: the round carries
    // the vehicle's speed, so it is sooner there than one fired from a standing car.
    let moving = solve_moving(
        sim.world(),
        sim.heights(),
        aim.muzzle,
        &gun(),
        wanted,
        aim.velocity,
    );
    let still = solve_moving(
        sim.world(),
        sim.heights(),
        aim.muzzle,
        &gun(),
        wanted,
        [0.0; 3],
    );
    assert!(
        still.time_of_flight_s > moving.time_of_flight_s + 0.001,
        "{still:?} vs {moving:?}"
    );
}

#[test]
fn the_gunners_own_launcher_stays_quiet_while_it_serves_the_mount() {
    let mut world = common::flat_world(GROUND);
    let car = mount_car(&mut world, "Car", CAR_AT, Some(mount(None)));
    // A launcher of its own with a magazine of 7, next to the mount's of 100.
    let own = Launcher {
        magazine: 7,
        ..gun()
    };
    let gunner = person(&mut world, "gunner", GUNNER_AT, Some(own));
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
    // The launcher that acts for the gunner is the mount's.
    let acting = sim.launcher_of(gunner).unwrap();
    assert!(
        std::ptr::eq(
            acting,
            &sim.world().entity(car).unwrap().vehicle().unwrap().seats[GUNNER]
                .mount
                .as_ref()
                .unwrap()
                .launcher
        ),
        "the acting launcher is the mount's"
    );
    sim.set_input(gunner, look(0.0, 0.0, true)).unwrap();
    sim.step(1);
    assert_eq!(sim.mount(car, GUNNER).unwrap().magazine.left, 99);
    assert_eq!(sim.magazine_of(gunner).unwrap().left, 99);
    // One round in flight: the mount's. Its own launcher did not fire too.
    assert_eq!(sim.projectiles().len(), 1);
    assert_eq!(sim.projectiles()[0].shooter, gunner);
    // `sim.fire` on the gunner says how a mount is fired.
    let why = sim.fire(gunner, None, None).unwrap_err().to_string();
    assert!(
        why.contains("ring mount") && why.contains("sim.input") && why.contains("vehicle.aim"),
        "{why}"
    );
    // The rate holds it: a launcher of 0.1 s waits 6 ticks between shots.
    sim.set_input(gunner, look(0.0, 0.0, false)).unwrap();
    sim.step(6);
    // Held through the rate's wait: three shots in 13 ticks, one every 6.
    sim.set_input(gunner, look(0.0, 0.0, true)).unwrap();
    sim.step(13);
    assert_eq!(sim.mount(car, GUNNER).unwrap().magazine.left, 96);
    // A press of `reload` refills it, as a character's launcher: the rounds stay until it is
    // done.
    sim.set_input(
        gunner,
        Input {
            reload: true,
            ..look(0.0, 0.0, false)
        },
    )
    .unwrap();
    sim.step(1);
    let reloading = sim.mount(car, GUNNER).unwrap();
    assert!(
        reloading.magazine.reloading
            && reloading.magazine.ready_in_s > 0.0
            && reloading.magazine.left == 96,
        "{reloading:?}"
    );
    // The press is spent: holding it changes nothing more.
    sim.step(200);
    assert_eq!(sim.mount(car, GUNNER).unwrap().magazine.left, 100);
    // Pulled dry, the last round starts the reload by itself, as every launcher's does:
    // 100 rounds at 6 ticks each, and the reload begins with the hundredth.
    sim.set_input(gunner, look(0.0, 0.0, true)).unwrap();
    sim.step(610);
    let empty = sim.mount(car, GUNNER).unwrap();
    assert!(
        empty.magazine.left == 0 && empty.magazine.reloading && empty.magazine.shots == 104,
        "{empty:?}"
    );
    sim.set_input(gunner, look(0.0, 0.0, false)).unwrap();
    sim.step(160);
    assert_eq!(sim.mount(car, GUNNER).unwrap().magazine.left, 100);
}

#[test]
fn the_mount_is_in_the_state_hash_and_two_runs_give_the_same_bits() {
    // The same history run twice hashes the same at every tick, the mount moving, standing
    // and firing. (That a world where nobody serves a mount hashes as before mounts existed is
    // what the pinned hashes of the engine's tests say: they are worlds without mounts.)
    let mut runs: Vec<Sim> = Vec::new();
    let mut ids = None;
    for _ in 0..2 {
        let (mut sim, car, _driver, gunner) = scene(Some(mount(None)));
        for _ in 0..60 {
            sim.step(1);
        }
        assert_eq!(sim.enter(gunner, car, Some("gunner")).unwrap(), GUNNER);
        ids = Some((car, gunner));
        runs.push(sim);
    }
    let (car, gunner) = ids.unwrap();
    let mut hashes: Vec<Vec<u64>> = vec![Vec::new(); 2];
    for sim in &mut runs {
        sim.step(30);
        sim.set_input(gunner, look(90.0, 0.0, false)).unwrap();
        sim.step(400);
        sim.set_input(gunner, look(90.0, 0.0, true)).unwrap();
        sim.step(3);
        sim.set_input(gunner, look(45.0, 30.0, false)).unwrap();
        sim.step(300);
    }
    for _ in 0..740 {
        let mut at = Vec::new();
        for sim in &mut runs {
            at.push(sim.state_hash());
            sim.step(1);
        }
        hashes[0].push(at[0]);
        hashes[1].push(at[1]);
    }
    assert_eq!(
        hashes[0], hashes[1],
        "two runs, the same bits at every tick"
    );
    assert_ne!(
        hashes[0][30], hashes[0][200],
        "the ring turning is in the hash"
    );
    assert_eq!(runs[0].mount(car, GUNNER), runs[1].mount(car, GUNNER));
    assert_eq!(
        runs[0].mount(car, GUNNER).unwrap().magazine.left,
        runs[1].mount(car, GUNNER).unwrap().magazine.left
    );
}
