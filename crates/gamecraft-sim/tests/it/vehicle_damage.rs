//! A vehicle takes hits by zone (`docs/design/physics.md`, *Vehicle damage*): a round meets
//! the hit zones of a vehicle and not its chassis; the armour of a zone goes by the round's
//! card and the obliquity of its path; a round that goes through takes health off the zone,
//! and a zone at no health does what it is for: a wheel goes flat and pulls the vehicle to its
//! side, an engine gives no torque and the vehicle coasts, a tank leaks its rate and the
//! engine stops when it is empty; a round through the cabin goes on into who sits there; the
//! events say what happened; the same shots give the same hash; a vehicle whose zones are
//! whole moves and hashes as one without zones, to the bit.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_sim::{DT, Event, EventKind, Sim, VehicleInput};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Health, HitZones, Launcher, Shape,
    ShapeKind, Vehicle, VehicleZone, Wheel,
};

const GROUND: f64 = 0.0;
/// A generic heavy four-by-four, by public numbers of its class and no model in particular:
/// 5,500 kg, a wheelbase of 3.30 m, a track of 1.80 m, tyres of 37 in (a radius of 0.47 m) and
/// 0.41 m of ground clearance.
const MASS_KG: f64 = 5500.0;
const WHEELBASE_M: f64 = 3.30;
const TRACK_M: f64 = 1.80;
const RADIUS_M: f64 = 0.47;
/// The spring's rest length: the wheel's centre hangs this far under its mount.
const REST_M: f64 = 0.35;
const CLEARANCE_M: f64 = 0.41;
/// The chassis: 2.3 m wide, 1 m high, 4.8 m long, its base at the entity's position.
const CAR: [f64; 3] = [2.3, 1.0, 4.8];
/// Where the vehicle starts: its base a clearance above the ground, so its wheels' centres
/// stand a radius above it.
const START_Y: f64 = GROUND + CLEARANCE_M;
/// The wheel's mount in the entity's own frame: the centre a rest length under it.
const MOUNT_Y: f64 = RADIUS_M - CLEARANCE_M + REST_M;
/// Its engine: a 6.5 l diesel of some 190 hp, as the force it pushes with.
const ENGINE_FORCE_N: f64 = 16_000.0;
const DRAG: f64 = 8.0;
/// The armour of the tests: a light armoured vehicle's steel.
const ARMOUR_MM: f64 = 10.0;
const THIN_ARMOUR_MM: f64 = 6.0;

/// The wheels, in the order the zones name them: front left, front right, rear left, rear
/// right. The front ones steer, the rear ones are driven.
fn wheels() -> Vec<Wheel> {
    let at = |x: f64, z: f64| Wheel {
        radius_m: RADIUS_M,
        suspension_m: REST_M,
        ..Wheel::at([x, MOUNT_Y, z])
    };
    vec![
        Wheel {
            steer: true,
            ..at(-TRACK_M / 2.0, -WHEELBASE_M / 2.0)
        },
        Wheel {
            steer: true,
            ..at(TRACK_M / 2.0, -WHEELBASE_M / 2.0)
        },
        Wheel {
            drive: true,
            ..at(-TRACK_M / 2.0, WHEELBASE_M / 2.0)
        },
        Wheel {
            drive: true,
            ..at(TRACK_M / 2.0, WHEELBASE_M / 2.0)
        },
    ]
}

/// A zone for each wheel's tyre, by the order of `wheels`.
fn wheel_zones(health: f64) -> Vec<VehicleZone> {
    ["front_left", "front_right", "rear_left", "rear_right"]
        .into_iter()
        .enumerate()
        .map(|(index, name)| VehicleZone {
            health,
            ..VehicleZone::of_wheel(name, index)
        })
        .collect()
}

/// The vehicle's zones: each wheel's tyre (a health of 100), the engine in front (10 mm of
/// armour, 800), the tank behind on the left (6 mm, 300, 95 litres, leaking 0.2 l/s) and the
/// cabin in the middle (6 mm, 400).
fn zones() -> Vec<VehicleZone> {
    let mut zones = wheel_zones(100.0);
    zones.push(
        VehicleZone {
            armour_mm: ARMOUR_MM,
            health: 800.0,
            ..VehicleZone::boxed("engine", [0.0, 0.5, -1.85], [1.6, 0.8, 1.0])
        }
        .with_part("engine"),
    );
    zones.push(
        VehicleZone {
            armour_mm: THIN_ARMOUR_MM,
            health: 300.0,
            capacity_l: Some(95.0),
            leak_l_per_s: Some(0.2),
            ..VehicleZone::boxed("tank", [-0.65, 0.4, 1.7], [0.8, 0.6, 0.9])
        }
        .with_part("fuel"),
    );
    zones.push(
        VehicleZone {
            armour_mm: THIN_ARMOUR_MM,
            health: 400.0,
            ..VehicleZone::boxed("crew", [0.0, 0.55, -0.1], [2.0, 0.9, 2.0])
        }
        .with_part("crew"),
    );
    zones
}

/// A flat range 1 km square without wind.
fn range() -> gamecraft_world::World {
    let mut w = gamecraft_world::World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: GROUND },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

/// The vehicle at `position` with the given `zones` and a driver's seat where `seat` says.
fn vehicle(
    w: &mut gamecraft_world::World,
    name: &str,
    position: [f64; 3],
    zones: Vec<VehicleZone>,
    seat: Option<[f64; 3]>,
) -> EntityId {
    let mut component = Vehicle {
        wheels: wheels(),
        zones,
        engine_force_n: ENGINE_FORCE_N,
        drag: DRAG,
        ..Vehicle::default()
    };
    if let Some(at) = seat {
        let mut seat = gamecraft_world::Seat::at("driver", at, [TRACK_M / 2.0 + 0.8, 0.0, 0.0]);
        seat.role = "driver".into();
        component.seats = vec![seat];
    }
    w.add_entity(EntityDraft {
        name: name.into(),
        position,
        components: vec![
            Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: CAR,
                ..Shape::default()
            }),
            Component::Body(Body::of_mass(MASS_KG)),
            Component::Vehicle(component),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A pistol-class round: 8 g at 360 m/s, no spread, going `height` metres up from its post;
/// its card says 10 mm of armour at the muzzle. `damage_per_joule` is the launcher's.
fn pistol(height: f64, damage_per_joule: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 360.0,
        mass_kg: 0.008,
        ballistic_coefficient: 70.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 17,
        reload_s: 2.0,
        damage_per_joule,
        muzzle_height_m: height,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(9.0),
        penetrator: 1.0,
        penetration_mm: Some(10.0),
        penetration_ref_mps: Some(360.0),
        ..Launcher::default()
    }
}

/// A heavy machine gun's ball round: 40 g at 820 m/s, no spread, going `height` metres up
/// from its post; its card says 20 mm of armour at 800 m/s.
fn heavy(height: f64, damage_per_joule: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 820.0,
        mass_kg: 0.040,
        ballistic_coefficient: 500.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 3.0,
        damage_per_joule,
        muzzle_height_m: height,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(12.7),
        penetrator: 1.9,
        penetration_mm: Some(20.0),
        penetration_ref_mps: Some(800.0),
        ..Launcher::default()
    }
}

/// A launcher on a post (not a character).
fn add_gun(w: &mut gamecraft_world::World, at: [f64; 3], launcher: Launcher) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Someone at `position`, with hit zones and a health when `zones`.
fn add_body(
    w: &mut gamecraft_world::World,
    name: &str,
    position: [f64; 3],
    zones: bool,
) -> EntityId {
    let mut components = vec![Component::Character(Character::default())];
    if zones {
        components.push(Component::Health(Health::default()));
        components.push(Component::HitZones(HitZones::default()));
    }
    w.add_entity(EntityDraft {
        name: name.into(),
        position,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The simulation of the world, started and settled for a few ticks (the vehicle on its
/// wheels).
fn started(w: gamecraft_world::World) -> Sim {
    let mut sim = Sim::new(w).unwrap();
    sim.step(30);
    sim.take_events();
    sim
}

/// Fires one round from `gun` along `yaw_deg` and steps until its flight is over: every event
/// of the ticks it flew, in order.
fn shoot(sim: &mut Sim, gun: EntityId, yaw_deg: f64) -> Vec<Event> {
    sim.fire(gun, Some(yaw_deg), Some(0.0)).unwrap();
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

/// The health of the zone `zone` of the vehicle, as the simulation keeps it.
fn health(sim: &Sim, car: EntityId, zone: &str) -> f64 {
    sim.vehicle_zones(car)
        .unwrap()
        .into_iter()
        .find(|read| read.name == zone)
        .unwrap_or_else(|| panic!("no zone {zone}"))
        .health
}

/// How fast the vehicle goes along its facing, metres per second.
fn speed(sim: &Sim, car: EntityId) -> f64 {
    sim.vehicle(car).unwrap().speed_mps
}

fn at(sim: &Sim, car: EntityId) -> [f64; 3] {
    sim.world().entity(car).unwrap().position
}

/// The vehicle of every zone at `position`, the guns `guns` adds, and the simulation started
/// with the ids of the vehicle and of the guns.
fn scene(
    vehicle_at: [f64; 3],
    guns: impl FnOnce(&mut gamecraft_world::World, EntityId),
) -> (Sim, EntityId) {
    let mut w = range();
    let car = vehicle(&mut w, "Truck", vehicle_at, zones(), None);
    guns(&mut w, car);
    (started(w), car)
}

/// The entity called `name`.
fn named(sim: &Sim, name: &str) -> EntityId {
    sim.world()
        .entities()
        .find(|e| e.name == name)
        .map(|e| e.id)
        .unwrap_or_else(|| panic!("no entity {name}"))
}

#[test]
fn a_pistol_round_does_not_go_through_ten_mm_and_a_heavy_round_does() {
    // A pistol-class round at 50 m, head-on into the engine: its card is 10 mm at its muzzle,
    // and it has slowed.
    let (mut sim, car) = scene([0.0, START_Y, 0.0], |w, _| {
        add_gun(w, [0.0, 0.0, -50.0], pistol(1.0, 1.0));
    });
    let before = sim.state_hash();
    let gun = named(&sim, "gun");
    let events = shoot(&mut sim, gun, 180.0);
    let EventKind::VehicleHit {
        target,
        zone,
        penetrated,
        damage,
        outcome,
        speed_mps,
        ..
    } = one(&events, "vehicle_hit")
    else {
        panic!("a vehicle_hit")
    };
    assert_eq!(target, car);
    assert_eq!(zone, "engine");
    assert!(!penetrated, "it stopped in the armour at {speed_mps} m/s");
    assert_eq!(outcome, gamecraft_sim::VehicleOutcome::Stops);
    assert_eq!(damage, 0.0);
    // Its flight ended at the zone: the hit says the vehicle and the zone, and nothing is hurt.
    let EventKind::Hit {
        target: hit,
        zone: hit_zone,
        ..
    } = one(&events, "hit")
    else {
        panic!("a hit")
    };
    assert_eq!(hit, Some(car));
    assert_eq!(hit_zone.as_deref(), Some("engine"));
    assert!(of_kind(&events, "vehicle_disabled").is_empty());
    assert_eq!(health(&sim, car, "engine"), 800.0);
    assert_eq!(sim.engine_runs(car), Some(true));

    // A heavy machine gun's ball round at 100 m: its card is 20 mm at 800 m/s, and it still
    // goes through 10 mm, losing what the armour took.
    let (mut sim, car) = scene([0.0, START_Y, 0.0], |w, _| {
        add_gun(w, [0.0, 0.0, -100.0], heavy(1.0, 0.1));
    });
    let gun = named(&sim, "gun");
    let events = shoot(&mut sim, gun, 180.0);
    let EventKind::VehicleHit {
        penetrated,
        damage,
        outcome,
        speed_mps,
        ..
    } = one(&events, "vehicle_hit")
    else {
        panic!("a vehicle_hit")
    };
    assert!(penetrated, "at {speed_mps} m/s");
    assert_eq!(outcome, gamecraft_sim::VehicleOutcome::Through);
    // It ends in the engine and leaves it all it had going in, 12.6 kJ at 0.1 a joule: more
    // than the engine's 800, whose health stops at 0.
    assert!(damage > 1000.0 && damage < 1500.0, "damage {damage}");
    assert_eq!(health(&sim, car, "engine"), 0.0);
    assert_eq!(
        of_kind(&events, "vehicle_disabled").len(),
        1,
        "{:?}",
        names(&events)
    );
    assert_eq!(sim.engine_runs(car), Some(false));
    assert_ne!(sim.state_hash(), before);
}

#[test]
fn a_round_that_meets_no_zone_passes_through_the_vehicle() {
    // A round along the chassis's right flank, outside every zone and inside the chassis's
    // own box: the chassis is no wall to it, and it hits what stands behind the vehicle.
    let (mut sim, _car) = scene([0.0, START_Y, 0.0], |w, _| {
        add_gun(w, [1.1, 0.0, 50.0], pistol(1.0, 1.0));
        add_body(w, "Target", [1.1, 0.0, -20.0], false);
    });
    let gun = named(&sim, "gun");
    let target = named(&sim, "Target");
    let events = shoot(&mut sim, gun, 0.0);
    assert!(
        of_kind(&events, "vehicle_hit").is_empty(),
        "{:?}",
        names(&events)
    );
    let EventKind::Hit { target: hit, .. } = one(&events, "hit") else {
        panic!("a hit")
    };
    assert_eq!(hit, Some(target));
}

#[test]
fn a_grazing_round_bounces_off_the_armour() {
    // A round that meets the cabin's right flank at 10 degrees, below its 20: it bounces off
    // and flies on; nothing is hurt.
    let (mut sim, car) = scene([0.0, START_Y, 0.0], |w, _| {
        // From 20 m south of the cabin's middle, 10 degrees off its flank: it meets x = 1 m
        // (the cabin's right face) at the cabin's middle.
        add_gun(w, [4.53, 0.0, 19.9], heavy(0.96, 0.1));
    });
    let gun = named(&sim, "gun");
    let events = shoot(&mut sim, gun, 10.0);
    let EventKind::VehicleHit {
        zone,
        penetrated,
        outcome,
        damage,
        normal,
        ..
    } = one(&events, "vehicle_hit")
    else {
        panic!("a vehicle_hit")
    };
    assert_eq!(zone, "crew");
    assert!(!penetrated);
    assert_eq!(outcome, gamecraft_sim::VehicleOutcome::Ricochet);
    assert_eq!(damage, 0.0);
    // The face it bounced off: the cabin's right, +x.
    assert!(normal[0] > 0.99, "{normal:?}");
    assert!(of_kind(&events, "vehicle_disabled").is_empty());
    assert_eq!(health(&sim, car, "crew"), 400.0);
}

#[test]
fn a_round_through_the_cabin_goes_on_into_who_sits_there() {
    // A driver with hit zones sits on the left; a heavy round comes in through the cabin's
    // right flank, goes through the armour and meets the driver.
    let mut w = range();
    let car = vehicle(
        &mut w,
        "Truck",
        [0.0, START_Y, 0.0],
        zones(),
        Some([-0.45, 0.1, -0.1]),
    );
    let driver = add_body(&mut w, "driver", [1.6, 0.0, -0.1], true);
    // Four guns on the cabin's right, five centimetres apart in height over a seated body's
    // chest and head: a seated body is not a point, and one of them is on it.
    let heights = [0.80, 0.85, 0.90, 0.95];
    let guns: Vec<EntityId> = heights
        .iter()
        .map(|&height| add_gun(&mut w, [20.0, 0.0, -0.1], heavy(height, 0.1)))
        .collect();
    let mut sim = started(w);
    assert_eq!(sim.enter(driver, car, None).unwrap(), 0);
    let mut hit_driver = false;
    for (gun, height) in guns.iter().zip(heights) {
        let events = shoot(&mut sim, *gun, 90.0);
        let EventKind::VehicleHit {
            zone,
            penetrated,
            outcome,
            ..
        } = one(&events, "vehicle_hit")
        else {
            panic!("a vehicle_hit at {height}")
        };
        assert_eq!(zone, "crew");
        assert!(penetrated, "at {height}");
        assert_eq!(outcome, gamecraft_sim::VehicleOutcome::Through);
        if of_kind(&events, "hit")
            .iter()
            .any(|e| matches!(&e.kind, EventKind::Hit { target: Some(id), .. } if *id == driver))
        {
            hit_driver = true;
            // The round went into the cabin first, and into the driver after it.
            let places: Vec<usize> = events
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    matches!(
                        &e.kind,
                        EventKind::VehicleHit { .. }
                            | EventKind::BodyHit { .. }
                            | EventKind::Hit { .. }
                    )
                })
                .map(|(i, _)| i)
                .collect();
            assert!(places.len() >= 2, "{:?}", names(&events));
            break;
        }
    }
    assert!(hit_driver, "no round of four reached the driver");
}

#[test]
fn a_dead_engine_gives_no_torque_and_the_vehicle_coasts_to_rest() {
    // The vehicle drives north; a heavy round comes head-on into its engine.
    let (mut sim, car) = scene([0.0, START_Y, 20.0], |w, _| {
        add_gun(w, [0.0, 0.0, -40.0], heavy(1.0, 0.1));
    });
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    // It speeds up until it has passed 10 m north of where the gun's line crosses it.
    while at(&sim, car)[2] > 0.0 {
        sim.step(1);
    }
    let before = speed(&sim, car);
    assert!(before > 5.0, "{} m/s after 20 m", before);
    let gun = named(&sim, "gun");
    let events = shoot(&mut sim, gun, 180.0);
    let EventKind::VehicleDisabled { target, zone, .. } = one(&events, "vehicle_disabled") else {
        panic!("a vehicle_disabled: {:?}", names(&events))
    };
    assert_eq!((target, zone.as_str()), (car, "engine"));
    assert_eq!(sim.engine_runs(car), Some(false));
    // The throttle is still wide open, and it only slows: after ten seconds it has lost more
    // than a metre a second, and it comes to rest.
    for _ in 0..600 {
        sim.step(1);
    }
    let after = speed(&sim, car);
    assert!(
        after < before - 1.0,
        "{before} then {after} m/s with the throttle open"
    );
    for _ in 0..6000 {
        sim.step(1);
    }
    assert!(
        speed(&sim, car) < 0.05,
        "it coasts to rest: {}",
        speed(&sim, car)
    );
    // Repaired, it speeds up again: every zone, or the engine alone.
    assert_eq!(
        sim.repair_vehicle(car, None).unwrap(),
        [
            "front_left",
            "front_right",
            "rear_left",
            "rear_right",
            "engine",
            "tank",
            "crew"
        ]
    );
    let names = sim.vehicle_zone_names(car);
    let engine = names.iter().position(|name| *name == "engine").unwrap();
    assert_eq!(
        sim.repair_vehicle(car, Some(engine)).unwrap(),
        vec!["engine"]
    );
    assert_eq!(sim.engine_runs(car), Some(true));
    for _ in 0..600 {
        sim.step(1);
    }
    assert!(
        speed(&sim, car) > 1.0,
        "it drives again: {}",
        speed(&sim, car)
    );
}

#[test]
fn a_flat_wheel_pulls_the_vehicle_to_its_side() {
    // The drive: half throttle, no steering, straight north for 50 m.
    let drive = |mut sim: Sim, car: EntityId| -> (Sim, [f64; 3], f64) {
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 0.5,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
        let start = at(&sim, car);
        let mut farthest = start;
        for _ in 0..3000 {
            sim.step(1);
            let now = at(&sim, car);
            farthest = now;
            if now[2] <= start[2] - 50.0 {
                break;
            }
        }
        let pace = speed(&sim, car);
        (sim, farthest, pace)
    };
    let wheels_only = |gun: bool| {
        let mut w = range();
        let car = vehicle(
            &mut w,
            "Truck",
            [0.0, START_Y, 0.0],
            wheel_zones(100.0),
            None,
        );
        if gun {
            // In front of the left wheels, firing south along x = -0.9 m: the front-left
            // tyre first.
            add_gun(&mut w, [-0.9, 0.0, -6.0], pistol(RADIUS_M, 1.0));
        }
        (started(w), car)
    };
    // Whole, it holds its line.
    let (sim, car) = wheels_only(false);
    let (_, line, _) = drive(sim, car);
    assert!(
        line[0].abs() < 0.3 && line[2] <= -50.0,
        "it drives straight: {line:?}"
    );
    // The front-left tyre at no health: one pistol-class round, 500 J, more than its 100.
    let (mut sim, car) = wheels_only(true);
    let gun = named(&sim, "gun");
    let whole_height = at(&sim, car)[1];
    let events = shoot(&mut sim, gun, 180.0);
    let EventKind::VehicleDisabled { zone, .. } = one(&events, "vehicle_disabled") else {
        panic!("a vehicle_disabled: {:?}", names(&events))
    };
    assert_eq!(zone, "front_left");
    assert!(of_kind(&events, "vehicle_disabled").len() == 1);
    assert_eq!(health(&sim, car, "front_right"), 100.0);
    // It stands lower on that wheel once it has settled: a quarter of its tyre is gone, and
    // the chassis sinks with the corner.
    sim.step(60);
    let flat_height = at(&sim, car)[1];
    assert!(
        flat_height < whole_height - 0.01,
        "the chassis at {whole_height} m whole, {flat_height} m on a flat tyre"
    );
    // And it pulls to that side: more than a metre off its line to the left (-x) in 50 m.
    let (mut sim, at, pace) = drive(sim, car);
    assert!(
        at[0] < -1.0 && at[2] <= -50.0,
        "it pulls to the left: {at:?} at {pace} m/s"
    );
    // Mended, it holds its line again (from wherever it stands).
    let names = sim.vehicle_zone_names(car);
    let front_left = names.iter().position(|name| *name == "front_left").unwrap();
    assert_eq!(
        sim.repair_vehicle(car, Some(front_left)).unwrap(),
        vec!["front_left"]
    );
    assert_eq!(health(&sim, car, "front_left"), 100.0);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 0.0,
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    for _ in 0..600 {
        sim.step(1);
    }
    assert!(speed(&sim, car) < 0.05, "it stops: {}", speed(&sim, car));
}

#[test]
fn a_dead_tank_leaks_its_rate_and_the_engine_stops_when_it_is_empty() {
    // The tank: 95 litres, leaking 0.2 l/s at no health. A heavy round from behind.
    let (mut sim, car) = scene([0.0, START_Y, 0.0], |w, _| {
        add_gun(w, [-0.65, 0.0, 30.0], heavy(0.8, 0.1));
    });
    let tank = |sim: &Sim| {
        sim.vehicle_zones(car)
            .unwrap()
            .into_iter()
            .find(|read| read.name == "tank")
            .unwrap()
    };
    assert_eq!(tank(&sim).fuel_l, Some(95.0));
    let gun = named(&sim, "gun");
    let events = shoot(&mut sim, gun, 0.0);
    assert!(matches!(
        one(&events, "vehicle_disabled"),
        EventKind::VehicleDisabled { ref zone, .. } if zone == "tank"
    ));
    assert_eq!(
        sim.engine_runs(car),
        Some(true),
        "the engine still has fuel"
    );
    // A second: 0.2 litres gone, to within a tick's rounding.
    let after_shot = tank(&sim).fuel_l.unwrap();
    for _ in 0..60 {
        sim.step(1);
    }
    let leaked = after_shot - tank(&sim).fuel_l.unwrap();
    assert!(
        (leaked - 0.2).abs() < 0.2 * DT * 2.0,
        "a second leaks 0.2 l: {leaked}"
    );
    assert!((tank(&sim).leaked_l.unwrap() - (95.0 - tank(&sim).fuel_l.unwrap())).abs() < 1e-9);

    // A tank of half a litre empties in 2.5 s, and then the engine gives no torque.
    let mut w = range();
    let mut half = zones();
    let tank_zone = half.iter_mut().find(|zone| zone.name == "tank").unwrap();
    tank_zone.capacity_l = Some(0.5);
    tank_zone.leak_l_per_s = Some(0.2);
    let car = vehicle(&mut w, "Truck", [0.0, START_Y, 0.0], half, None);
    add_gun(&mut w, [-0.65, 0.0, 30.0], heavy(0.8, 0.1));
    let mut sim = started(w);
    let gun = named(&sim, "gun");
    let events = shoot(&mut sim, gun, 0.0);
    assert!(matches!(
        one(&events, "vehicle_disabled"),
        EventKind::VehicleDisabled { ref zone, .. } if zone == "tank"
    ));
    assert_eq!(sim.engine_runs(car), Some(true));
    for _ in 0..180 {
        sim.step(1);
    }
    let read = sim
        .vehicle_zones(car)
        .unwrap()
        .into_iter()
        .find(|read| read.name == "tank")
        .unwrap();
    assert_eq!(read.fuel_l, Some(0.0));
    assert!((read.leaked_l.unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(sim.engine_runs(car), Some(false));
    // Nothing more comes out of an empty tank.
    sim.step(60);
    let read = sim
        .vehicle_zones(car)
        .unwrap()
        .into_iter()
        .find(|read| read.name == "tank")
        .unwrap();
    assert_eq!(read.fuel_l, Some(0.0));
    assert!((read.leaked_l.unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(sim.engine_runs(car), Some(false));
    // Repaired, the tank is full and the engine turns again.
    let names = sim.vehicle_zone_names(car);
    let tank = names.iter().position(|name| *name == "tank").unwrap();
    assert_eq!(sim.repair_vehicle(car, Some(tank)).unwrap(), vec!["tank"]);
    assert_eq!(sim.engine_runs(car), Some(true));
    assert!(
        (sim.vehicle_zones(car)
            .unwrap()
            .into_iter()
            .find(|read| read.name == "tank")
            .unwrap()
            .fuel_l
            .unwrap()
            - 0.5)
            .abs()
            < 1e-12
    );
}

#[test]
fn the_same_shots_give_the_same_hash_and_a_whole_vehicle_hashes_as_one_without_zones() {
    // The engine killed, twice: the same hash; mended, another.
    let run = |mend: bool| {
        let (mut sim, car) = scene([0.0, START_Y, 0.0], |w, _| {
            add_gun(w, [0.0, 0.0, -100.0], heavy(1.0, 0.1));
        });
        let gun = named(&sim, "gun");
        shoot(&mut sim, gun, 180.0);
        if mend {
            let names = sim.vehicle_zone_names(car);
            let engine = names.iter().position(|name| *name == "engine").unwrap();
            sim.repair_vehicle(car, Some(engine)).unwrap();
        }
        for _ in 0..120 {
            sim.step(1);
        }
        (sim.state_hash(), sim.vehicle_zones(car).unwrap())
    };
    let (a, zones_a) = run(false);
    let (b, zones_b) = run(false);
    let (c, zones_c) = run(true);
    assert_eq!(a, b, "the same shots give the same hash");
    assert_ne!(a, c, "a mended engine hashes another");
    assert_eq!(zones_a, zones_b);
    assert_ne!(zones_a, zones_c);

    // A vehicle with zones that are whole drives as one without zones, to the bit: the same
    // place after a drive (their hashes differ in the world's own text alone, which lists the
    // zones; nothing is written for whole zones).
    let drive = |zones: Vec<VehicleZone>| {
        let mut w = range();
        let car = vehicle(&mut w, "Truck", [0.0, START_Y, 0.0], zones, None);
        let mut sim = started(w);
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 0.7,
                steer: 0.1,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
        for _ in 0..600 {
            sim.step(1);
        }
        (sim.state_hash(), at(&sim, car))
    };
    let (with, at_with) = drive(zones());
    let (again, at_again) = drive(zones());
    let (_, at_without) = drive(Vec::new());
    assert_eq!(
        (with, at_with),
        (again, at_again),
        "the same drive, the same hash"
    );
    assert_eq!(at_with, at_without, "as one without zones, to the bit");
}

/// A crew zone called `name` over `x` (metres, from and to) and `z`, with `armour_mm` all
/// round and no ricochet.
fn walled(name: &str, x: [f64; 2], z: [f64; 2], armour_mm: f64) -> VehicleZone {
    VehicleZone {
        armour_mm,
        ricochet_deg: 0.0,
        health: 5000.0,
        ..VehicleZone::boxed(
            name,
            [(x[0] + x[1]) / 2.0, 0.55, (z[0] + z[1]) / 2.0],
            [x[1] - x[0], 0.9, z[1] - z[0]],
        )
    }
    .with_part("crew")
}

/// What a heavy round does to a vehicle of `zones`, shot along x from its left (`from` -1) or
/// its right (1), `yaw_off_deg` aside, through `z` at x = 0: the zones it met and what came of
/// it.
fn met(zones: Vec<VehicleZone>, from: f64, z: f64, yaw_off_deg: f64) -> Vec<(String, String)> {
    let mut w = range();
    vehicle(&mut w, "Truck", [0.0, START_Y, 0.0], zones, None);
    let aside = 20.0 * from * yaw_off_deg.to_radians().ptan();
    let gun = add_gun(&mut w, [20.0 * from, 0.0, z - aside], heavy(0.96, 0.0));
    let mut sim = started(w);
    shoot(&mut sim, gun, 90.0 * from + yaw_off_deg)
        .into_iter()
        .filter_map(|e| match e.kind {
            EventKind::VehicleHit { zone, outcome, .. } => Some((zone, format!("{outcome:?}"))),
            _ => None,
        })
        .collect()
}

/// A zone that touches another is met as one a millimetre off: a round that leaves a hollow
/// zone of no armour through the face it shares with an armoured one is not inside that one
/// yet, and pays its armour. From both sides, in both orders of the list, square and aslant,
/// for armour that stops it and armour that does not, for a path along the very edge of the
/// armoured zone, and wherever the shared face is: whether a round on it counted as inside hung
/// on the rounding of the place.
#[test]
fn a_zone_that_touches_another_is_met_as_one_a_millimetre_off() {
    let mut wrong = Vec::new();
    for armour_mm in [6.0, 60.0] {
        for (z, aside) in [(0.3, 0.0), (0.3, 1.0), (0.0, 0.0)] {
            for from in [-1.0, 1.0] {
                for armoured_first in [false, true] {
                    for face in [0.0, 0.1, 0.3, -0.37, -0.7] {
                        let shot = |gap: f64| {
                            // The armoured one begins at z = 0: a path at z = 0 is along its edge.
                            let mut zones = vec![
                                walled("skin", [-1.0, face], [-1.0, 1.0], 0.0),
                                walled("cab", [face + gap, 1.0], [0.0, 1.0], armour_mm),
                            ];
                            if armoured_first {
                                zones.reverse();
                            }
                            met(zones, from, z, aside)
                        };
                        let (touching, apart) = (shot(0.0), shot(0.001));
                        let case = format!(
                            "{armour_mm} mm, z {z}, {aside} degrees aside, from {from}, \
                             armoured first {armoured_first}, face at {face}"
                        );
                        if touching != apart {
                            wrong.push(format!("{case}: {touching:?}, not {apart:?}"));
                        }
                        if z > 0.0 {
                            let through = |zone: &str| (zone.to_string(), "Through".to_string());
                            let stops = ("cab".to_string(), "Stops".to_string());
                            let expected = match (armour_mm > 20.0, from < 0.0) {
                                (true, true) => vec![through("skin"), stops],
                                (true, false) => vec![stops],
                                (false, true) => vec![through("skin"), through("cab")],
                                (false, false) => vec![through("cab"), through("skin")],
                            };
                            assert_eq!(apart, expected, "{case}");
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// An armoured zone inside a hollow one, flush with the face the round comes in by, is met
/// too, whichever is first in the list.
#[test]
fn an_armoured_zone_flush_with_the_hollow_one_around_it_is_met() {
    for armoured_first in [false, true] {
        let mut zones = vec![
            walled("skin", [-1.0, 1.0], [-1.0, 1.0], 0.0),
            walled("cab", [-1.0, 0.5], [-0.5, 0.5], 60.0),
        ];
        if armoured_first {
            zones.reverse();
        }
        let met = met(zones, -1.0, 0.3, 0.0);
        println!("armoured first {armoured_first}: {met:?}");
        assert_eq!(
            met.last(),
            Some(&("cab".to_string(), "Stops".to_string())),
            "armoured first {armoured_first}: {met:?}"
        );
    }
}
