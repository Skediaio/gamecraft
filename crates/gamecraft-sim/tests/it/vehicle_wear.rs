//! The wear of a vehicle's zones (`docs/design/physics.md`, *Vehicle damage*): an engine
//! gives the share of its torque that its `torque_at_health` curve leaves it at its health,
//! against the closed forms of the car's top speed (the engine as a force, and with a
//! drivetrain); a tyre below the health its zone names loses its air at `leak_kpa_per_s`, its
//! spring following, until it is flat; a zone without the data drives and hashes as before;
//! and what a run leaves of the zones is written into the world when it is kept and read back
//! from it, so a kept world drives on as it was left.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::{Portable, StateHasher};
use gamecraft_sim::vehicle_dynamics::{TyreModel, WHEEL_INERTIA_SHARE};
use gamecraft_sim::{Event, EventKind, Sim, VehicleInput, ZoneRead};
use gamecraft_world::limits::{
    FINAL_DRIVE_DEFAULT, TYRE_PRESSURE_DEFAULT_KPA, TYRE_SIDEWALL_DEFAULT_M,
    TYRE_SLIP_STIFFNESS_DEFAULT, TYRE_WIDTH_DEFAULT_M, WHEEL_MASS_DEFAULT_KG,
};
use gamecraft_world::{
    Body, Brakes, Component, Drivetrain, EntityDraft, EntityId, Gearbox, Launcher, Shape,
    ShapeKind, Terrain, TerrainSource, TorqueAtHealth, Vehicle, VehicleZone, Wheel, World,
};

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
/// The defaults of the wheels' springs: a rest length of 0.3 m and a radius of 0.35 m.
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const WHEELBASE_M: f64 = 2.6;
/// Where a car starts: its wheels just touching the ground, so nothing drops.
const START_Y: f64 = GROUND + REST_M + RADIUS_M;
const MASS_KG: f64 = 1200.0;
/// The four wheels' spin as mass, as `tests/it/vehicles.rs` counts it.
const SPIN_KG: f64 = 4.0 * WHEEL_INERTIA_SHARE * WHEEL_MASS_DEFAULT_KG;
/// The engine as a force at the driven wheels, with its drag and rolling resistance.
const ENGINE_FORCE_N: f64 = 4000.0;
const DRAG: f64 = 40.0;
const ROLLING: f64 = 0.015;
const ENGINE_HEALTH: f64 = 800.0;
const TYRE_HEALTH: f64 = 1000.0;
const TANK_HEALTH: f64 = 300.0;
const TANK_L: f64 = 95.0;
const TANK_LEAK_L_PER_S: f64 = 0.2;
const LEAK_KPA_PER_S: f64 = 20.0;
const WHOLE_KPA: f64 = TYRE_PRESSURE_DEFAULT_KPA;
/// The engine's curve: nothing just above no health, 60 % at half of it, the whole torque
/// whole; linear in between.
const CURVE: [[f64; 2]; 2] = [[0.0, 0.0], [0.5, 0.6]];
const RAD_S_PER_RPM: f64 = core::f64::consts::TAU / 60.0;
const GEAR_RATIO: f64 = 3.5;

/// The car's four wheels: the steering wheels in front (the entity's -z, its facing) and the
/// driven ones behind, with tyres of the default pressure when `tyres`.
fn wheels(tyres: bool) -> Vec<Wheel> {
    let wheel = |x: f64, z: f64, front: bool| {
        let bare = Wheel {
            steer: front,
            drive: !front,
            ..Wheel::at([x, 0.0, z])
        };
        if tyres {
            Wheel {
                tyre_pressure_kpa: Some(WHOLE_KPA),
                ..bare
            }
        } else {
            bare
        }
    };
    vec![
        wheel(-0.8, -WHEELBASE_M / 2.0, true),
        wheel(0.8, -WHEELBASE_M / 2.0, true),
        wheel(-0.8, WHEELBASE_M / 2.0, false),
        wheel(0.8, WHEELBASE_M / 2.0, false),
    ]
}

/// The engine in front of the car, 800 of health, with `curve` when the zone has one.
fn engine_zone(curve: Option<TorqueAtHealth>) -> VehicleZone {
    VehicleZone {
        health: ENGINE_HEALTH,
        torque_at_health: curve,
        ..VehicleZone::boxed("engine", [0.0, 0.3, -1.5], [1.4, 0.5, 0.8]).with_part("engine")
    }
}

/// A zone for each wheel's tyre, by the order of `wheels`, 1000 of health; `leak` names the
/// ones that puncture, with their threshold.
fn tyre_zones(leak: &[usize], puncture_below: Option<f64>) -> Vec<VehicleZone> {
    const NAMES: [&str; 4] = ["front_left", "front_right", "rear_left", "rear_right"];
    NAMES
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let punctures = leak.contains(&index);
            VehicleZone {
                health: TYRE_HEALTH,
                leak_kpa_per_s: punctures.then_some(LEAK_KPA_PER_S),
                puncture_below: punctures.then_some(puncture_below).flatten(),
                ..VehicleZone::of_wheel(name, index)
            }
        })
        .collect()
}

/// The tank behind, on the left: 95 litres, leaking 0.2 l/s at no health.
fn tank_zone() -> VehicleZone {
    VehicleZone {
        health: TANK_HEALTH,
        capacity_l: Some(TANK_L),
        leak_l_per_s: Some(TANK_LEAK_L_PER_S),
        ..VehicleZone::boxed("tank", [-0.5, 0.35, 1.4], [0.8, 0.5, 0.8]).with_part("fuel")
    }
}

/// The car whose engine is a force at its driven wheels.
fn plain(zones: Vec<VehicleZone>, tyres: bool) -> Vehicle {
    Vehicle {
        wheels: wheels(tyres),
        zones,
        engine_force_n: ENGINE_FORCE_N,
        drag: DRAG,
        rolling_resistance: ROLLING,
        ..Vehicle::default()
    }
}

/// The car with the default drivetrain in the one forward gear of 3.5 (nothing shifts) and
/// brakes split 0.6 to the front with a handbrake on the rear wheels, at a drag of 20 newtons
/// per (m/s)² and no rolling resistance, as `tests/it/drivetrain.rs` drives it.
fn powered(zones: Vec<VehicleZone>) -> Vehicle {
    Vehicle {
        wheels: wheels(true),
        zones,
        drag: 20.0,
        rolling_resistance: 0.0,
        drivetrain: Some(Drivetrain {
            gearbox: Gearbox {
                ratios: vec![GEAR_RATIO],
                ..Gearbox::default()
            },
            ..Drivetrain::default()
        }),
        brakes: Some(Brakes {
            bias: Some(0.6),
            front_wheels: vec![0, 1],
            handbrake_wheels: vec![2, 3],
            ..Brakes::default()
        }),
        ..Vehicle::default()
    }
}

/// A world with flat terrain at height 0, `size_m` square with cells of `cell_m`.
fn flat(size_m: f64, cell_m: f64) -> World {
    let mut world = World::new("test", 7);
    world.terrain = Some(Terrain {
        size_m,
        cell_m,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world
}

/// The car with `vehicle` at `position`.
fn car_in(world: &mut World, position: [f64; 3], vehicle: Vehicle) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A pistol-class round: 8 g at 360 m/s, no spread, going `height` metres up from its post;
/// `damage_per_joule` is the launcher's.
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

/// A heavy machine gun's ball round: 40 g at 820 m/s, no spread, going `height` metres up.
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
fn gun_in(world: &mut World, at: [f64; 3], launcher: Launcher) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: at,
            components: vec![Component::Launcher(launcher)],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The simulation of the world, started and settled for half a second.
fn started(world: World) -> Sim {
    let mut sim = Sim::new(world).unwrap();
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
    // A tick past the flight: a zone the round hurt has lost its first air, and its tyre's
    // spring says so.
    sim.step(1);
    sim.take_events();
    all
}

/// The one event of a kind.
fn one(events: &[Event], name: &str) -> EventKind {
    let found: Vec<&Event> = events.iter().filter(|e| e.kind.name() == name).collect();
    assert_eq!(found.len(), 1, "{name}");
    found[0].kind.clone()
}

/// The zone `name` of the car as the simulation keeps it.
fn zone(sim: &Sim, car: EntityId, name: &str) -> ZoneRead {
    sim.vehicle_zones(car)
        .unwrap()
        .into_iter()
        .find(|read| read.name == name)
        .unwrap_or_else(|| panic!("no zone {name}"))
}

/// A wheel of the car as the last step left it.
fn wheel(sim: &Sim, car: EntityId, index: usize) -> gamecraft_sim::physics::WheelState {
    sim.vehicle(car).unwrap().wheels[index].clone()
}

/// What the tyre of the test's wheels gives at `pressure` kilopascals, by the tyre's own law.
fn stiffness(pressure_kpa: f64) -> f64 {
    TyreModel::stiffness_n_per_m(
        pressure_kpa,
        TYRE_WIDTH_DEFAULT_M,
        TYRE_SIDEWALL_DEFAULT_M,
        RADIUS_M,
    )
}

/// The wheel `index` of the car is at `pressure` kilopascals, and its spring says so.
fn assert_at_pressure(sim: &Sim, car: EntityId, index: usize, pressure_kpa: f64) {
    let read = wheel(sim, car, index);
    assert!(
        (read.tyre_pressure_kpa - pressure_kpa).abs() < 1e-9,
        "wheel {index}: {} against {pressure_kpa} kPa",
        read.tyre_pressure_kpa
    );
    let want = stiffness(pressure_kpa);
    assert!(
        (read.tyre_stiffness_n_per_m - want).abs() <= 1e-9 * want,
        "wheel {index}: {} against {want} N/m",
        read.tyre_stiffness_n_per_m
    );
}

/// How fast the car goes along its facing, metres per second.
fn speed(sim: &Sim, car: EntityId) -> f64 {
    sim.vehicle(car).unwrap().speed_mps
}

/// Asks nothing of the car.
fn coast(sim: &mut Sim, car: EntityId) {
    sim.set_vehicle_input(car, VehicleInput::ZERO).unwrap();
}

/// Asks full throttle of the car.
fn full_throttle(sim: &mut Sim, car: EntityId) {
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
}

/// The mean of the car's speed over the next `ticks` ticks.
fn mean_speed(sim: &mut Sim, car: EntityId, ticks: u32) -> f64 {
    let mut sum = 0.0;
    for _ in 0..ticks {
        sim.step(1);
        sum += speed(sim, car);
    }
    sum / ticks as f64
}

/// The curve's share of the torque at `share` of the zone's whole health, in closed form for
/// [`CURVE`]: nothing up to no health, rising to 60 % at half, to the whole torque whole.
fn curve(share: f64) -> f64 {
    if share >= 1.0 {
        1.0
    } else if share >= 0.5 {
        0.6 + (share - 0.5) * (0.4 / 0.5)
    } else {
        share * (0.6 / 0.5)
    }
}

/// The top speed of the car whose engine is a force `engine` newtons at the driven wheels:
/// where it equals the rolling resistance and the drag.
fn top_speed(engine: f64) -> f64 {
    ((engine - ROLLING * MASS_KG * gamecraft_sim::GRAVITY_MPS2) / DRAG).sqrt()
}

/// The car in front of a heavy gun that reaches its engine, 50 m ahead, firing south: one
/// round takes 30 J off the zone's health for every joule it arrives with.
fn engine_scene(zones: Vec<VehicleZone>) -> (Sim, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = car_in(&mut world, [0.0, START_Y, 100.0], plain(zones, false));
    // The engine's centre stands 0.95 m up; the round drops 2 cm over 50 m.
    let gun = gun_in(&mut world, [0.0, 0.0, 50.0], heavy(0.93, 0.03));
    let sim = started(world);
    (sim, car, gun)
}

/// The car with tyres in front of pistols that reach its front-left tyre, 6 m ahead along its
/// line, firing south.
fn tyres_scene(zones: Vec<VehicleZone>, guns: &[Launcher]) -> (Sim, EntityId, Vec<EntityId>) {
    let mut world = common::flat_world(GROUND);
    let car = car_in(&mut world, [0.0, START_Y, 100.0], plain(zones, true));
    let guns: Vec<EntityId> = guns
        .iter()
        .map(|launcher| gun_in(&mut world, [-0.8, 0.0, 94.0], launcher.clone()))
        .collect();
    let sim = started(world);
    (sim, car, guns)
}

/// Ten ticks: long enough for a launcher of the tests to be ready again.
fn wait(sim: &mut Sim) {
    sim.step(10);
}

#[test]
fn a_hurt_engine_gives_the_share_of_its_force_its_curve_says_and_reaches_that_top_speed() {
    // Whole, the engine gives the whole force, and says so.
    let (mut sim, car, gun) = engine_scene(vec![engine_zone(Some(TorqueAtHealth(CURVE.to_vec())))]);
    let whole = zone(&sim, car, "engine");
    assert_eq!(whole.health, ENGINE_HEALTH);
    assert_eq!(whole.torque, Some(1.0));
    assert_eq!(whole.tyre_pressure_kpa, None, "no tyre");
    // One heavy round: some 330 of its 800.
    let events = shoot(&mut sim, gun, 180.0);
    let EventKind::VehicleHit {
        zone: name, target, ..
    } = one(&events, "vehicle_hit")
    else {
        panic!("a vehicle_hit")
    };
    assert_eq!((target, name), (car, "engine".to_owned()));
    let hurt = zone(&sim, car, "engine");
    let share = hurt.health / ENGINE_HEALTH;
    assert!(
        share > 0.5 && share < 0.8,
        "one round leaves {share} of the engine"
    );
    let power = curve(share);
    assert!(
        (hurt.torque.unwrap_or(0.0) - power).abs() < 1e-12,
        "{} against {power}",
        hurt.torque.unwrap_or(0.0)
    );
    // Full throttle from rest: after a second the closed form, within a tenth; the steady
    // speed where the share of the force meets the resistance, within five percent.
    full_throttle(&mut sim, car);
    sim.step(60);
    let v_inf = top_speed(power * ENGINE_FORCE_N);
    let after_a_second = v_inf * (DRAG * v_inf / (MASS_KG + SPIN_KG)).ptanh();
    let now = speed(&sim, car);
    assert!(
        (now - after_a_second).abs() < 0.1 * after_a_second,
        "{now} against {after_a_second} after a second"
    );
    sim.step(540);
    let steady = mean_speed(&mut sim, car, 60);
    assert!(
        ((steady / v_inf) - 1.0).abs() < 0.05,
        "the sim settles at {steady} m/s, the closed form at {v_inf}"
    );
    let whole_speed = top_speed(ENGINE_FORCE_N);
    assert!(
        steady < 0.9 * whole_speed,
        "{steady} against {whole_speed} whole"
    );
    assert_eq!(
        zone(&sim, car, "engine").health,
        hurt.health,
        "driving wears nothing more"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_hurt_engine_with_a_drivetrain_pulls_with_the_share_of_its_torque_its_curve_says() {
    let mut world = flat(1024.0, 8.0);
    let car = car_in(
        &mut world,
        [0.0, START_Y, 400.0],
        powered(vec![engine_zone(Some(TorqueAtHealth(CURVE.to_vec())))]),
    );
    let gun = gun_in(&mut world, [0.0, 0.0, 350.0], heavy(0.93, 0.03));
    let mut sim = started(world);
    let events = shoot(&mut sim, gun, 180.0);
    assert!(matches!(
        one(&events, "vehicle_hit"),
        EventKind::VehicleHit { .. }
    ));
    let hurt = zone(&sim, car, "engine");
    let power = curve(hurt.health / ENGINE_HEALTH);
    assert!(
        (hurt.torque.unwrap_or(0.0) - power).abs() < 1e-12,
        "{} against {power}",
        hurt.torque.unwrap_or(0.0)
    );
    assert!(power > 0.5 && power < 0.8, "{power}");

    // Thirty seconds at full throttle: the steady speed is where the share of the engine's
    // power meets the resistance, as `tests/it/drivetrain.rs` has it in closed form.
    full_throttle(&mut sim, car);
    for _ in 0..1800 {
        sim.step(1);
    }
    let state = sim.vehicle(car).unwrap();
    let drivetrain = state.drivetrain.as_ref().unwrap();
    assert!(!drivetrain.clutch_slipping && drivetrain.gear == 1);
    let stiffness = state.wheels[2].tyre_stiffness_n_per_m;
    let closed = top_speed_of_the_drivetrain(power, stiffness);
    let last = state.speed_mps;
    assert!(
        ((last / closed) - 1.0).abs() < 0.03,
        "the sim settles at {last} m/s, the closed form at {closed}"
    );
    let whole = top_speed_of_the_drivetrain(1.0, stiffness);
    assert!(last < 0.9 * whole, "{last} against {whole} whole");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// The top speed of the drivetrain's car in its one gear where the engine's power meets the
/// resistance, the engine giving `power` of its curve: as `tests/it/drivetrain.rs` works it
/// out, with the driven tyres' slip from `tyre_stiffness`.
fn top_speed_of_the_drivetrain(power: f64, tyre_stiffness: f64) -> f64 {
    let engine = &Drivetrain::default().engine;
    let rho = GEAR_RATIO * FINAL_DRIVE_DEFAULT;
    let load = MASS_KG * gamecraft_sim::GRAVITY_MPS2 / 4.0;
    let arm = RADIUS_M - load / tyre_stiffness;
    let resist = |v: f64| 20.0 * v * v;
    let drive = |v: f64| {
        // Force balance on a driven wheel gives its slip: F = C kappa Fz.
        let kappa = resist(v) / (2.0 * TYRE_SLIP_STIFFNESS_DEFAULT * load);
        let rpm = rho * v * (1.0 + kappa) / RADIUS_M / RAD_S_PER_RPM;
        power * engine.torque_at(rpm) * rho / arm
    };
    let (mut low, mut high) = (5.0, 40.0);
    assert!(
        drive(low) > resist(low),
        "under its top speed the engine has the upper hand"
    );
    assert!(drive(high) < resist(high), "past it the resistance has");
    for _ in 0..200 {
        let mid = 0.5 * (low + high);
        if drive(mid) > resist(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    0.5 * (low + high)
}

#[test]
fn an_engine_zone_without_a_curve_drives_as_before_how_hurt_it_is() {
    let (mut sim, car, gun) = engine_scene(vec![engine_zone(None)]);
    shoot(&mut sim, gun, 180.0);
    let hurt = zone(&sim, car, "engine");
    assert!(hurt.health < 0.8 * ENGINE_HEALTH, "{hurt:?}");
    assert_eq!(hurt.torque, None, "no curve, no share to read");
    full_throttle(&mut sim, car);
    sim.step(600);
    let steady = mean_speed(&mut sim, car, 60);
    let v_inf = top_speed(ENGINE_FORCE_N);
    assert!(
        ((steady / v_inf) - 1.0).abs() < 0.05,
        "hurt, without a curve: {steady} against {v_inf}, the whole engine's top speed"
    );
}

#[test]
fn zones_with_wear_data_drive_and_hash_as_zones_without_it_while_they_are_whole() {
    // The same car, the same gun, the same drive: with the curve and the puncture in the data
    // of its zones and without them, the run is the same to the bit while nothing is hurt.
    let worn = || {
        let mut zones = tyre_zones(&[0, 1, 2, 3], Some(0.8));
        zones.push(engine_zone(Some(TorqueAtHealth(CURVE.to_vec()))));
        zones.push(tank_zone());
        plain(zones, true)
    };
    let bare = || plain(vec![], true);
    let run = |vehicle: Vehicle| {
        let mut world = common::flat_world(GROUND);
        let car = car_in(&mut world, [0.0, START_Y, 100.0], vehicle);
        let mut sim = started(world);
        full_throttle(&mut sim, car);
        for _ in 0..300 {
            sim.step(1);
        }
        let mut hasher = StateHasher::new();
        sim.physics().write_state(&mut hasher);
        (hasher.finish(), speed(&sim, car))
    };
    let (with, speed) = run(worn());
    let (without, again) = run(bare());
    assert_eq!(with, without, "the physics hashes the same");
    assert_eq!(speed, again);
}

#[test]
fn a_punctured_tyre_loses_its_air_at_its_rate_until_it_is_flat() {
    let (mut sim, car, guns) = tyres_scene(tyre_zones(&[0], None), &[pistol(RADIUS_M, 1.0)]);
    let gun = guns[0];
    let before = zone(&sim, car, "front_left");
    assert_eq!(before.tyre_pressure_kpa, Some(WHOLE_KPA));
    assert!(!before.flat && before.health == TYRE_HEALTH);
    assert_at_pressure(&sim, car, 0, WHOLE_KPA);
    let whole_height = common::pos(&sim, car)[1];
    // One pistol round, some 500 J: 480 of its 1000, below any health it names.
    let events = shoot(&mut sim, gun, 180.0);
    let EventKind::VehicleHit { zone: hit, .. } = one(&events, "vehicle_hit") else {
        panic!("a vehicle_hit")
    };
    assert_eq!(hit, "front_left");
    let hurt = zone(&sim, car, "front_left");
    let share = hurt.health / TYRE_HEALTH;
    assert!(share > 0.4 && share < 0.6, "{share}");
    assert!(!hurt.flat, "hurt, with its air in: it rolls");
    // The reading is a tick past the flight: at most two ticks of the leak are gone.
    let start = hurt.tyre_pressure_kpa.unwrap_or(0.0);
    assert!(
        WHOLE_KPA - 1.0 < start && start < WHOLE_KPA,
        "{start}: the leak began as it was hit"
    );
    assert_at_pressure(&sim, car, 0, start);
    // A second more: 20 kilopascals gone, to the bit; its spring follows.
    let start = zone(&sim, car, "front_left")
        .tyre_pressure_kpa
        .unwrap_or(0.0);
    assert_at_pressure(&sim, car, 0, start);
    for _ in 0..60 {
        sim.step(1);
    }
    let after = zone(&sim, car, "front_left");
    let pressure = after.tyre_pressure_kpa.unwrap_or(0.0);
    assert!(
        (start - pressure - LEAK_KPA_PER_S).abs() < 1e-9,
        "{start} to {pressure}"
    );
    assert_at_pressure(&sim, car, 0, pressure);
    assert_eq!(after.health, hurt.health, "air goes, health stays");
    // The other tyres hold theirs: a zone that cannot puncture is not one the run keeps air of.
    for name in ["front_right", "rear_left", "rear_right"] {
        let other = zone(&sim, car, name);
        assert_eq!(other.tyre_pressure_kpa, None, "{name}");
        assert!(!other.flat, "{name}");
    }
    for index in 1..4 {
        assert_at_pressure(&sim, car, index, WHOLE_KPA);
    }
    // Eleven seconds after the hit no air is left: flat, as a zone at no health is, though
    // the zone keeps its health; it stands lower; and the engine is not stopped by it.
    for _ in 0..600 {
        sim.step(1);
    }
    let flat = zone(&sim, car, "front_left");
    assert_eq!(flat.tyre_pressure_kpa, Some(0.0));
    assert!(flat.flat, "{flat:?}");
    assert_eq!(flat.health, hurt.health);
    assert_eq!(wheel(&sim, car, 0).tyre_pressure_kpa, 0.0);
    assert_at_pressure(&sim, car, 0, 0.0);
    assert_eq!(sim.engine_runs(car), Some(true));
    for _ in 0..60 {
        sim.step(1);
    }
    assert!(
        common::pos(&sim, car)[1] < whole_height - 0.01,
        "it stands lower on the flat tyre"
    );
    assert_eq!(
        zone(&sim, car, "front_left").tyre_pressure_kpa,
        Some(0.0),
        "nothing more comes out"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());

    // Mended: whole, at its wheel's pressure and stiffness.
    assert_eq!(
        sim.repair_vehicle(car, Some(0)).unwrap(),
        vec!["front_left"]
    );
    let mended = zone(&sim, car, "front_left");
    assert_eq!(mended.health, TYRE_HEALTH);
    assert_eq!(mended.tyre_pressure_kpa, Some(WHOLE_KPA));
    assert!(!mended.flat);
    assert_at_pressure(&sim, car, 0, WHOLE_KPA);
}

#[test]
fn a_tyre_whose_zone_cannot_puncture_keeps_its_air_and_drives_as_before() {
    let (mut sim, car, guns) = tyres_scene(tyre_zones(&[], None), &[pistol(RADIUS_M, 1.0)]);
    let gun = guns[0];
    assert_eq!(zone(&sim, car, "front_left").tyre_pressure_kpa, None);
    shoot(&mut sim, gun, 180.0);
    let hurt = zone(&sim, car, "front_left");
    assert!(
        hurt.health < 0.6 * TYRE_HEALTH && hurt.health > 0.0,
        "{hurt:?}"
    );
    assert!(!hurt.flat);
    for _ in 0..660 {
        sim.step(1);
    }
    assert_at_pressure(&sim, car, 0, WHOLE_KPA);
    assert!(!zone(&sim, car, "front_left").flat);
    full_throttle(&mut sim, car);
    sim.step(600);
    let steady = mean_speed(&mut sim, car, 60);
    let v_inf = top_speed(ENGINE_FORCE_N);
    assert!(
        ((steady / v_inf) - 1.0).abs() < 0.05,
        "{steady} against {v_inf}"
    );
}

#[test]
fn a_tyre_leaks_only_below_the_health_its_zone_names() {
    // Below 80 % of its health: a round that takes 5 % does not open it up.
    let (mut sim, car, guns) = tyres_scene(
        tyre_zones(&[0], Some(0.8)),
        &[pistol(RADIUS_M, 0.1), pistol(RADIUS_M, 1.0)],
    );
    let events = shoot(&mut sim, guns[0], 180.0);
    assert!(matches!(
        one(&events, "vehicle_hit"),
        EventKind::VehicleHit { .. }
    ));
    let scratched = zone(&sim, car, "front_left");
    assert!(scratched.health > 0.9 * TYRE_HEALTH, "{scratched:?}");
    assert_eq!(
        scratched.tyre_pressure_kpa,
        Some(WHOLE_KPA),
        "above the threshold: it holds"
    );
    for _ in 0..120 {
        sim.step(1);
    }
    assert_eq!(
        zone(&sim, car, "front_left").tyre_pressure_kpa,
        Some(WHOLE_KPA)
    );
    assert_at_pressure(&sim, car, 0, WHOLE_KPA);
    // A round that takes half its health: under the threshold, and it leaks from what it has.
    let events = shoot(&mut sim, guns[1], 180.0);
    assert!(matches!(
        one(&events, "vehicle_hit"),
        EventKind::VehicleHit { .. }
    ));
    let opened = zone(&sim, car, "front_left");
    assert!(opened.health / TYRE_HEALTH < 0.8, "{opened:?}");
    let start = opened.tyre_pressure_kpa.unwrap_or(0.0);
    for _ in 0..60 {
        sim.step(1);
    }
    let after = zone(&sim, car, "front_left")
        .tyre_pressure_kpa
        .unwrap_or(0.0);
    assert!(
        (start - after - LEAK_KPA_PER_S).abs() < 1e-9,
        "{start} to {after}"
    );
}

/// The state hash of the physics alone, as a replay is checked with.
fn physics_hash(sim: &Sim) -> u64 {
    let mut hasher = StateHasher::new();
    sim.physics().write_state(&mut hasher);
    hasher.finish()
}

/// The same shot on the engine, the front-left tyre and the tank, then five seconds of
/// driving and a stop: the run a session keeps.
fn worn_to_rest() -> (Sim, EntityId) {
    let mut zones = tyre_zones(&[0], None);
    zones.push(engine_zone(Some(TorqueAtHealth(CURVE.to_vec()))));
    zones.push(tank_zone());
    let mut world = flat(256.0, 4.0);
    let car = car_in(&mut world, [0.0, START_Y, 100.0], plain(zones, true));
    let engine_gun = gun_in(&mut world, [0.0, 0.0, 50.0], heavy(0.93, 0.03));
    let tyre_gun = gun_in(&mut world, [-0.8, 0.0, 94.0], pistol(RADIUS_M, 1.0));
    // The tank's centre stands 1.00 m up; the round drops 2 cm over 50 m.
    let tank_gun = gun_in(&mut world, [-0.5, 0.0, 150.0], heavy(0.98, 0.03));
    let mut sim = started(world);
    for (gun, yaw) in [(engine_gun, 180.0), (tyre_gun, 180.0), (tank_gun, 0.0)] {
        let events = shoot(&mut sim, gun, yaw);
        assert!(
            matches!(one(&events, "vehicle_hit"), EventKind::VehicleHit { .. }),
            "the shot reaches"
        );
    }
    full_throttle(&mut sim, car);
    sim.step(120);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    for _ in 0..600 {
        sim.step(1);
        if speed(&sim, car).abs() < 0.005 {
            break;
        }
    }
    coast(&mut sim, car);
    sim.step(30);
    sim.take_events();
    (sim, car)
}

/// What the run leaves of a zone as the document keeps it, from what the simulation read: a
/// hurt zone's health, a tank's litres that are not its capacity, a punctured tyre's pressure
/// that is not its wheel's.
fn kept_of(read: &ZoneRead, puncture: bool) -> (Option<f64>, Option<f64>, Option<f64>) {
    let health = (read.health != read.health_max).then_some(read.health);
    let fuel = read.fuel_l.filter(|fuel| *fuel != TANK_L);
    let pressure = if puncture {
        read.tyre_pressure_kpa
            .filter(|pressure| *pressure != WHOLE_KPA)
    } else {
        None
    };
    (health, fuel, pressure)
}

#[test]
fn a_kept_run_writes_what_the_zones_lost_into_the_world() {
    let (sim, car) = worn_to_rest();
    let before: Vec<ZoneRead> = sim.vehicle_zones(car).unwrap();
    assert_eq!(before.len(), 6, "four tyres, the engine and the tank");
    let (engine, tyre, tank) = (&before[4], &before[0], &before[5]);
    assert!(engine.health < 0.8 * ENGINE_HEALTH && engine.torque.is_some());
    let pressure = tyre.tyre_pressure_kpa.unwrap_or(0.0);
    assert!(pressure > 20.0 && pressure < WHOLE_KPA - 40.0, "{pressure}");
    assert_eq!(tank.health, 0.0, "at no health");
    assert!(tank.fuel_l.is_some_and(|fuel| fuel < TANK_L), "{tank:?}");
    assert_eq!(sim.physics().damaged().count(), 1, "one vehicle is hurt");

    // The document: each hurt zone's `health_now`, the tank's `fuel_l` and the punctured
    // tyre's `tyre_pressure_kpa`, each the number the simulation kept; nothing where whole.
    let kept = sim.into_world();
    let vehicle = kept.entity(car).and_then(|e| e.vehicle()).cloned().unwrap();
    for (zone, read) in vehicle.zones.iter().zip(&before) {
        let puncture = zone.leak_kpa_per_s.is_some();
        let (health, fuel, pressure) = kept_of(read, puncture);
        assert_eq!(zone.name, read.name);
        assert_eq!(zone.health_now, health, "{}: health_now", zone.name);
        assert_eq!(zone.fuel_l, fuel, "{}: fuel_l", zone.name);
        assert_eq!(
            zone.tyre_pressure_kpa, pressure,
            "{}: tyre_pressure_kpa",
            zone.name
        );
    }
    let text = kept.to_json().unwrap();
    assert!(text.contains("\"health_now\"") && text.contains("\"tyre_pressure_kpa\""));
    let again = World::from_json(&text).unwrap();
    assert_eq!(again.entity(car).and_then(|e| e.vehicle()), Some(&vehicle));

    // Read back: the zones as they were left, the health, the litres and the pressure to the
    // bit; the litres gone, counted again from the tank's capacity, to the last of them.
    let mut restarted = Sim::new(again).unwrap();
    let after = restarted.vehicle_zones(car).unwrap();
    for (was, now) in before.iter().zip(&after) {
        assert_eq!(
            (&now.name, &now.part, now.hollow, now.wheel, now.flat),
            (&was.name, &was.part, was.hollow, was.wheel, was.flat)
        );
        assert_eq!(
            now.health.to_bits(),
            was.health.to_bits(),
            "{}: health",
            was.name
        );
        assert_eq!(now.health_max, was.health_max);
        assert_eq!(
            now.torque.map(f64::to_bits),
            was.torque.map(f64::to_bits),
            "{}: torque",
            was.name
        );
        assert_eq!(
            now.fuel_l.map(f64::to_bits),
            was.fuel_l.map(f64::to_bits),
            "{}: fuel",
            was.name
        );
        assert_eq!(
            now.tyre_pressure_kpa.map(f64::to_bits),
            was.tyre_pressure_kpa.map(f64::to_bits),
            "{}: pressure",
            was.name
        );
        let (gone, was_gone) = (now.leaked_l.unwrap_or(0.0), was.leaked_l.unwrap_or(0.0));
        assert!(
            (gone - was_gone).abs() <= 1e-9 * was_gone.max(1.0),
            "{}: {was_gone} to {gone}",
            was.name
        );
    }
    // A step on: it leaks on at the same rate, and its tyre's spring says so.
    restarted.step(1);
    let now = zone(&restarted, car, "front_left")
        .tyre_pressure_kpa
        .unwrap_or(0.0);
    assert!(
        (pressure - now - LEAK_KPA_PER_S / 60.0).abs() < 1e-9,
        "{pressure} to {now}"
    );
    assert_at_pressure(&restarted, car, 0, now);
}

#[test]
fn a_kept_world_drives_on_as_it_was_left() {
    // The run that is kept, and the same run going on: after three seconds more of full
    // throttle both are at the same speed, and the zones have lost the same air and fuel.
    let (mut direct, car) = worn_to_rest();
    let left = zone(&direct, car, "front_left")
        .tyre_pressure_kpa
        .unwrap_or(0.0);
    let fuel_left = zone(&direct, car, "tank").fuel_l.unwrap_or(0.0);
    let kept = {
        let (sim, _) = worn_to_rest();
        sim.into_world()
    };
    let text = kept.to_json().unwrap();

    full_throttle(&mut direct, car);
    for _ in 0..180 {
        direct.step(1);
    }
    let direct_speed = speed(&direct, car);

    let mut restarted = Sim::new(World::from_json(&text).unwrap()).unwrap();
    assert_eq!(
        restarted.tick(),
        0,
        "a world of its own: the run starts again"
    );
    full_throttle(&mut restarted, car);
    let mut speeds = Vec::new();
    for _ in 0..180 {
        restarted.step(1);
        speeds.push(speed(&restarted, car));
    }
    assert!(
        ((speeds[179] / direct_speed) - 1.0).abs() < 0.02,
        "{} against {direct_speed} m/s",
        speeds[179]
    );
    let tyre = zone(&restarted, car, "front_left");
    assert!((tyre.tyre_pressure_kpa.unwrap_or(0.0) - (left - 3.0 * LEAK_KPA_PER_S)).abs() < 1e-9);
    let tank = zone(&restarted, car, "tank");
    assert!(
        (tank.fuel_l.unwrap_or(0.0) - (fuel_left - 3.0 * TANK_LEAK_L_PER_S)).abs() < 1e-9,
        "{tank:?}"
    );
    assert_eq!(tank.health, 0.0);
    assert_eq!(
        zone(&restarted, car, "engine").torque,
        zone(&direct, car, "engine").torque
    );

    // The same kept world, driven the same from the start twice: the same hash.
    let again = || {
        let mut sim = Sim::new(World::from_json(&text).unwrap()).unwrap();
        full_throttle(&mut sim, car);
        sim.step(120);
        coast(&mut sim, car);
        sim.step(30);
        (physics_hash(&sim), speed(&sim, car))
    };
    assert_eq!(again(), again(), "to the bit");

    // A whole car of the same model, started from its own document, pulls away faster than
    // the hurt one: its engine has the whole of its force.
    let mut whole_world = flat(256.0, 4.0);
    let mut zones = tyre_zones(&[0], None);
    zones.push(engine_zone(Some(TorqueAtHealth(CURVE.to_vec()))));
    zones.push(tank_zone());
    let whole_car = car_in(
        &mut whole_world,
        common::pos(&restarted, car),
        plain(zones, true),
    );
    let mut whole = started(whole_world);
    full_throttle(&mut whole, whole_car);
    for _ in 0..180 {
        whole.step(1);
    }
    let whole_speed = speed(&whole, whole_car);
    assert!(
        whole_speed > 1.1 * speeds[179],
        "{whole_speed} against {}",
        speeds[179]
    );

    // Mended, the run keeps nothing of the zones again.
    restarted.repair_vehicle(car, None).unwrap();
    for read in restarted.vehicle_zones(car).unwrap() {
        assert_eq!(read.health, read.health_max, "{}", read.name);
        assert_eq!(
            read.torque,
            read.name.eq("engine").then_some(1.0),
            "{}",
            read.name
        );
        assert_eq!(
            read.tyre_pressure_kpa,
            read.name.eq("front_left").then_some(WHOLE_KPA)
        );
        assert!(!read.flat);
    }
    let mended = restarted.into_world();
    let vehicle = mended.entity(car).and_then(|e| e.vehicle()).unwrap();
    assert!(
        vehicle.zones.iter().all(|zone| zone.health_now.is_none()
            && zone.fuel_l.is_none()
            && zone.tyre_pressure_kpa.is_none()),
        "{:?}",
        vehicle.zones
    );
    assert!(
        vehicle.zones[0].leak_kpa_per_s.is_some(),
        "the data of the zone stays"
    );
    World::from_json(&mended.to_json().unwrap()).unwrap();
}

#[test]
fn a_set_of_a_zone_s_kept_health_or_pressure_is_heard_while_the_run_goes_on() {
    // The engine's curve says 30 % at a quarter of its health.
    let (mut sim, car, gun) = engine_scene(vec![engine_zone(Some(TorqueAtHealth(CURVE.to_vec())))]);
    shoot(&mut sim, gun, 180.0);
    assert_eq!(sim.physics().damaged().count(), 1);
    let mut document = sim.world().clone();
    document
        .entity_mut(car)
        .unwrap()
        .vehicle_mut()
        .unwrap()
        .zones[0]
        .health_now = Some(200.0);
    sim.replace_world(document).unwrap();
    let said = zone(&sim, car, "engine");
    assert_eq!(said.health, 200.0);
    assert_eq!(said.torque, Some(curve(0.25)), "{said:?}");
    // A set that says of the zones what it said: the run's damage stays.
    wait(&mut sim);
    shoot(&mut sim, gun, 180.0);
    let run = zone(&sim, car, "engine").health;
    assert!(run < 200.0);
    let mut document = sim.world().clone();
    document
        .entity_mut(car)
        .unwrap()
        .vehicle_mut()
        .unwrap()
        .drag = DRAG * 2.0;
    sim.replace_world(document).unwrap();
    assert_eq!(
        zone(&sim, car, "engine").health,
        run,
        "heard where it says else, kept otherwise"
    );

    // A tyre that is losing air, given 300 kPa: it goes on from there.
    let (mut sim, car, guns) = tyres_scene(tyre_zones(&[0], None), &[pistol(RADIUS_M, 1.0)]);
    shoot(&mut sim, guns[0], 180.0);
    // A second and a half of it: some thirty kilopascals gone.
    sim.step(90);
    let leaking = zone(&sim, car, "front_left")
        .tyre_pressure_kpa
        .unwrap_or(0.0);
    assert!(leaking < WHOLE_KPA - 10.0 && leaking > 100.0, "{leaking}");
    let mut document = sim.world().clone();
    document
        .entity_mut(car)
        .unwrap()
        .vehicle_mut()
        .unwrap()
        .zones[0]
        .tyre_pressure_kpa = Some(300.0);
    sim.replace_world(document).unwrap();
    sim.step(1);
    let pumped = zone(&sim, car, "front_left")
        .tyre_pressure_kpa
        .unwrap_or(0.0);
    assert!(
        (pumped - (300.0 - LEAK_KPA_PER_S / 60.0)).abs() < 1e-9,
        "{pumped}"
    );
    assert_at_pressure(&sim, car, 0, pumped);
}

/// The ticks a tyre has from `pressure` kilopascals when it loses `rate` a second: the
/// closed form of the leak, rounded up to the tick it runs out on.
fn ticks_of_air(pressure_kpa: f64, rate_kpa_per_s: f64) -> u64 {
    (pressure_kpa / (rate_kpa_per_s * gamecraft_sim::DT)).ceil() as u64
}

/// Steps `ticks` ticks one by one, keeping every event of each.
fn step_one_by_one(sim: &mut Sim, ticks: u64) -> Vec<Event> {
    let mut all = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        all.extend(sim.take_events());
    }
    all
}

/// The events that said a tyre ran out of air.
fn flats(events: &[Event]) -> Vec<Event> {
    events
        .iter()
        .filter(|e| e.kind.name() == "vehicle_tyre_flat")
        .cloned()
        .collect()
}

/// Fires one round from `gun` into the car's front-left tyre and steps tick by tick until
/// the tyre ran out of air and `after` ticks more: the tick the round was booked, the tick
/// the leak began, the tick the tyre first read flat with the pressure the tick before, and
/// every event, with the names of those that are no `vehicle_hit`.
#[allow(clippy::type_complexity)]
fn until_flat(
    sim: &mut Sim,
    car: EntityId,
    gun: EntityId,
    after: u64,
) -> (
    Option<u64>,
    Option<u64>,
    Option<u64>,
    f64,
    Vec<Event>,
    Vec<&'static str>,
) {
    sim.fire(gun, Some(180.0), Some(0.0)).unwrap();
    let (mut hit, mut leak, mut flat) = (None, None, None);
    let mut before = 0.0;
    let (mut events, mut others) = (Vec::new(), Vec::new());
    let pressure = |sim: &Sim| {
        zone(sim, car, "front_left")
            .tyre_pressure_kpa
            .unwrap_or(0.0)
    };
    let mut last = pressure(sim);
    for _ in 0..(ticks_of_air(last, LEAK_KPA_PER_S) + after) {
        sim.step(1);
        let tick = sim.tick();
        for event in sim.take_events() {
            let name = event.kind.name();
            if name == "vehicle_hit" && hit.is_none() {
                hit = Some(tick);
            } else if name != "vehicle_hit" && name != "vehicle_tyre_flat" {
                others.push(name);
            }
            events.push(event);
        }
        let now = pressure(sim);
        if leak.is_none() && now < last {
            leak = Some(tick);
        }
        let read = zone(sim, car, "front_left");
        if flat.is_none() && read.flat {
            flat = Some(tick);
            before = last;
        }
        last = now;
    }
    (hit, leak, flat, before, events, others)
}

#[test]
fn a_punctured_tyre_that_runs_out_of_air_is_said_once_on_the_tick_the_leak_predicts() {
    let (mut sim, car, guns) = tyres_scene(tyre_zones(&[0], None), &[pistol(RADIUS_M, 1.0)]);
    // The closed form: 220 kilopascals at 20 a second is eleven seconds, 660 ticks of leak.
    let air = ticks_of_air(WHOLE_KPA, LEAK_KPA_PER_S);
    assert_eq!(air, 660);
    let (hit, leak, flat, before, events, others) = until_flat(&mut sim, car, guns[0], 180);
    let hit = hit.expect("the round reached the tyre");
    // The round is booked in its flight's tick, and the leak begins the tick after.
    assert_eq!(
        leak,
        Some(hit + 1),
        "the leak begins the tick after the hit"
    );
    // Said once, on the tick the closed form names: the last of the air goes `air` ticks
    // after the leak began.
    let said = flats(&events);
    assert_eq!(
        said.len(),
        1,
        "said once, and not again while flat: {said:?}"
    );
    assert_eq!(said[0].tick, hit + air, "{said:?}");
    assert_eq!(flat, Some(said[0].tick), "flat from the tick it is said");
    // The tick before, it still had the closed form's air; that tick, none.
    let left = WHOLE_KPA - LEAK_KPA_PER_S * gamecraft_sim::DT * (air - 1) as f64;
    assert!(
        ((before - left) / WHOLE_KPA).abs() < 1e-12 && before > 0.0,
        "{before}"
    );
    assert_eq!(
        zone(&sim, car, "front_left").tyre_pressure_kpa,
        Some(0.0),
        "nothing more comes out"
    );
    // The event names the vehicle, the zone and the wheel, and nobody: the tyre keeps its
    // health, so nothing was disabled.
    assert!(matches!(
        &said[0].kind,
        EventKind::VehicleTyreFlat { target, zone, wheel }
            if *target == car && zone == "front_left" && *wheel == 0
    ));
    assert!(!others.contains(&"vehicle_disabled"), "{others:?}");

    // Mended, it holds its air and nothing is said; a new round opens it again, and it is
    // said again on the tick the leak from its wheel's pressure names.
    assert_eq!(
        sim.repair_vehicle(car, Some(0)).unwrap(),
        vec!["front_left"]
    );
    wait(&mut sim);
    assert!(flats(&step_one_by_one(&mut sim, 120)).is_empty());
    let (again, leak, _, _, events, _) = until_flat(&mut sim, car, guns[0], 60);
    let again = again.expect("the second round reached the tyre");
    assert_eq!(leak, Some(again + 1));
    let said = flats(&events);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].tick, again + air, "{said:?}");

    // A set that gives the flat tyre its air back while the world plays: it loses it again
    // from where the set put it, and is said again on the tick the closed form names.
    let mut document = sim.world().clone();
    document
        .entity_mut(car)
        .unwrap()
        .vehicle_mut()
        .unwrap()
        .zones[0]
        .tyre_pressure_kpa = Some(300.5);
    sim.replace_world(document).unwrap();
    let now = sim.tick();
    let again = ticks_of_air(300.5, LEAK_KPA_PER_S);
    assert_eq!(again, 902, "300.5 kPa: not a whole number of ticks of air");
    let said = flats(&step_one_by_one(&mut sim, again + 60));
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].tick, now + again, "{said:?}");
}

#[test]
fn a_tyre_that_cannot_puncture_is_never_said_flat_how_hurt_it_is() {
    // A round that kills a zone without a leak: `vehicle_disabled` says it and its tyre is
    // flat with the air it keeps; the tyre did not run out of anything.
    let (mut sim, car, guns) = tyres_scene(tyre_zones(&[], None), &[pistol(RADIUS_M, 3.0)]);
    sim.fire(guns[0], Some(180.0), Some(0.0)).unwrap();
    let events = step_one_by_one(&mut sim, 780);
    let disabled: Vec<&Event> = events
        .iter()
        .filter(|e| e.kind.name() == "vehicle_disabled")
        .collect();
    assert_eq!(disabled.len(), 1, "{disabled:?}");
    assert!(flats(&events).is_empty(), "a tyre that kept its air");
    let read = zone(&sim, car, "front_left");
    assert!(read.flat && read.health == 0.0 && read.tyre_pressure_kpa.is_none());
    // A minute more: nothing more is said, it is flat and it was said by that alone.
    let events = step_one_by_one(&mut sim, 60);
    assert!(flats(&events).is_empty(), "{events:?}");
}

#[test]
fn a_kept_world_says_its_tyre_flat_when_the_air_it_keeps_is_gone_not_when_it_starts_flat() {
    let (sim, car) = worn_to_rest();
    let kept = zone(&sim, car, "front_left")
        .tyre_pressure_kpa
        .unwrap_or(0.0);
    assert!(kept > 100.0, "{kept}: some seconds of air left");
    let text = sim.into_world().to_json().unwrap();
    // The leak of a kept world starts with its first tick: no air on the tick the closed
    // form names from what the document kept.
    let air = ticks_of_air(kept, LEAK_KPA_PER_S);
    let mut again = Sim::new(World::from_json(&text).unwrap()).unwrap();
    assert_eq!(
        zone(&again, car, "front_left").tyre_pressure_kpa,
        Some(kept)
    );
    let said = flats(&step_one_by_one(&mut again, air + 120));
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].tick, air, "{said:?}");
    assert!(matches!(
        &said[0].kind,
        EventKind::VehicleTyreFlat { target, zone, wheel }
            if *target == car && zone == "front_left" && *wheel == 0
    ));
    assert_eq!(zone(&again, car, "front_left").tyre_pressure_kpa, Some(0.0));
    // The same document with a tyre that had no air: flat from the first tick, and nothing
    // is said: it did not run out in this run.
    let mut flat_world = World::from_json(&text).unwrap();
    flat_world
        .entity_mut(car)
        .unwrap()
        .vehicle_mut()
        .unwrap()
        .zones[0]
        .tyre_pressure_kpa = Some(0.0);
    let mut flat = Sim::new(flat_world).unwrap();
    assert!(zone(&flat, car, "front_left").flat);
    let events = step_one_by_one(&mut flat, 240);
    assert!(flats(&events).is_empty(), "{events:?}");
}
