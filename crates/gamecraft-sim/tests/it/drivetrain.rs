//! The drivetrain (`docs/design/vehicle-dynamics.md`, step 3): a car with an engine, a
//! clutch, a gearbox, differentials and torque brakes, against closed forms.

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
use gamecraft_sim::drivetrain::{Drive, LAUNCH_ENGAGEMENT_MIN};
use gamecraft_sim::vehicle_dynamics::{
    Chassis, ContactPlane, Dynamics, SteeringAsk, TyreAsk, VehicleModel,
};
use gamecraft_sim::{DT, GRAVITY_MPS2, Sim, VehicleInput};
use gamecraft_world::limits::{
    CLUTCH_TORQUE_DEFAULT_NM, ENGINE_BRAKING_DEFAULT_NM, ENGINE_INERTIA_DEFAULT_KG_M2,
    SHIFT_TIME_DEFAULT_S, TYRE_SLIP_STIFFNESS_DEFAULT,
};
use gamecraft_world::{
    Axle, Body, Brakes, Component, Differential, DifferentialKind, Drivetrain, EntityDraft,
    EntityId, Gearbox, GearboxMode, Shape, ShapeKind, Terrain, TerrainSource, Vehicle, Wheel,
    World,
};

const MASS_KG: f64 = 1200.0;
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const WHEELBASE_M: f64 = 2.6;
/// The default car's wheel and tyre about its axle, kg m2.
const WHEEL_INERTIA_KG_M2: f64 = 3.43;
const RAD_S_PER_RPM: f64 = core::f64::consts::TAU / 60.0;
const IDLE_RPM: f64 = 800.0;
const LIMITER_RPM: f64 = 6500.0;
const FINAL_DRIVE: f64 = 3.9;
const GEAR_RATIOS: [f64; 5] = [3.5, 2.0, 1.4, 1.0, 0.8];
/// The drag of the car of the gears test: 0.1, the largest of the steps tried (0.3, 0.2, 0.1)
/// that takes the fifth gear on the ground in its forty seconds; 0.2 stalled in the fourth at
/// 45 m/s, as the 0.5 of every other car does.
const DRAG_ON_THE_GROUND: f64 = 0.1;
/// The default engine's peak power, watt: 105 N·m at 6000 rpm.
const PEAK_POWER_W: f64 = 105.0 * 6000.0 * RAD_S_PER_RPM;

/// The default car's four wheels: the steering wheels in front (the entity's -z, its
/// facing) and the driven wheels behind.
fn wheels() -> Vec<Wheel> {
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
    vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)]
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

fn sim_of(vehicle: Vehicle) -> (Sim, EntityId) {
    sim_at(
        common::flat_world(0.0),
        vehicle,
        [0.0, REST_M + RADIUS_M, 100.0],
    )
}

/// The car at `position` in `world`, stepped once so its wheels stand on the ground.
fn sim_at(world: World, vehicle: Vehicle, position: [f64; 3]) -> (Sim, EntityId) {
    let mut world = world;
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: wheels(),
                    ..vehicle
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, car)
}

/// The car with the default drivetrain and brakes split 0.6 to the front with a handbrake
/// on the rear wheels, at `drag` newtons per (m/s)².
fn powered(drag: f64) -> Vehicle {
    Vehicle {
        drag,
        drivetrain: Some(Drivetrain::default()),
        brakes: Some(Brakes {
            bias: Some(0.6),
            front_wheels: vec![0, 1],
            handbrake_wheels: vec![2, 3],
            ..Brakes::default()
        }),
        ..Vehicle::default()
    }
}

/// `vehicle` with the one forward gear `ratio` (and the final drive): nothing shifts.
fn one_gear(vehicle: Vehicle, ratio: f64) -> Vehicle {
    Vehicle {
        drivetrain: Some(Drivetrain {
            gearbox: Gearbox {
                ratios: vec![ratio],
                ..Gearbox::default()
            },
            ..Drivetrain::default()
        }),
        ..vehicle
    }
}

/// `vehicle` with a manual gearbox and a rear differential the driver can lock.
fn manual(vehicle: Vehicle) -> Vehicle {
    Vehicle {
        drivetrain: Some(Drivetrain {
            gearbox: Gearbox {
                mode: GearboxMode::Manual,
                ..Gearbox::default()
            },
            axles: Some(vec![Axle {
                wheels: vec![2, 3],
                differential: Differential {
                    lockable: true,
                    ..Differential::default()
                },
            }]),
            ..Drivetrain::default()
        }),
        ..vehicle
    }
}

fn launch(sim: &mut Sim, car: EntityId, speed_mps: f64) {
    sim.impulse_body(car, [0.0, 0.0, -MASS_KG * speed_mps], [0.0; 3], None)
        .unwrap();
}

fn drive(sim: &mut Sim, car: EntityId, input: VehicleInput) {
    sim.set_vehicle_input(car, input).unwrap();
}

fn ticks(sim: &mut Sim, count: u32) {
    for _ in 0..count {
        sim.step(1);
    }
}

fn speed(sim: &Sim, car: EntityId) -> f64 {
    sim.vehicle(car).unwrap().speed_mps
}

/// The state hash of the physics alone, as a replay is checked with: it holds no tick, so a
/// car at rest keeps it from one tick to the next.
fn physics_hash(sim: &Sim) -> u64 {
    let mut hasher = StateHasher::new();
    sim.physics().write_state(&mut hasher);
    hasher.finish()
}

/// The drivetrain's readings of the last step.
fn gear_box(sim: &Sim, car: EntityId) -> gamecraft_sim::physics::DrivetrainStateRead {
    sim.vehicle(car).unwrap().drivetrain.clone().unwrap()
}

/// The ratio from the wheels to the engine's side of the clutch of forward gear `gear`.
fn ratio(gear: usize) -> f64 {
    GEAR_RATIOS[gear - 1] * FINAL_DRIVE
}

/// The angle of the car's velocity against its facing, degrees: positive when it slides to
/// its left.
fn slip_angle_deg(sim: &Sim, car: EntityId) -> f64 {
    let yaw = gamecraft_math::deg_to_rad(sim.world().entity(car).unwrap().rotation_y_deg);
    let facing = [-yaw.psin(), 0.0, -yaw.pcos()];
    let velocity = sim.rigid_body(car).unwrap().velocity_mps;
    (velocity[0].patan2(-velocity[2]) - facing[0].patan2(-facing[2])).to_degrees()
}

#[test]
fn a_parked_car_with_an_engine_holds_still_exactly_like_one_without() {
    let (mut plain, plain_car) = sim_of(Vehicle {
        drag: 0.5,
        ..Vehicle::default()
    });
    let (mut engined, engined_car) = sim_of(powered(0.5));
    for _ in 0..120 {
        plain.step(1);
        engined.step(1);
    }
    assert_eq!(
        common::pos(&plain, plain_car),
        common::pos(&engined, engined_car),
        "to the bit: the engine gives nothing at a closed throttle"
    );
    let plain = plain.vehicle(plain_car).unwrap();
    let engined_state = engined.vehicle(engined_car).unwrap();
    assert!(
        plain.drivetrain.is_none(),
        "a car without the block has no drivetrain"
    );
    for (a, b) in plain.wheels.iter().zip(engined_state.wheels.iter()) {
        assert_eq!(a.spin_rad_s.to_bits(), b.spin_rad_s.to_bits());
        assert_eq!(a.drive_torque_nm, 0.0);
        assert_eq!(
            a.brake_torque_nm, 0.0,
            "no brakes block: the brake is a force"
        );
    }
    let drivetrain = engined_state.drivetrain.as_ref().unwrap();
    assert_eq!(drivetrain.gear, 1);
    assert_eq!(drivetrain.gears, 5);
    assert!(drivetrain.automatic);
    assert_eq!(drivetrain.shifting, None);
    assert_eq!(drivetrain.locked, [false]);
    assert!(
        (drivetrain.engine_rpm - IDLE_RPM).abs() < 1e-9,
        "{}",
        drivetrain.engine_rpm
    );
    assert_eq!(
        drivetrain.engine_torque_nm, 0.0,
        "no engine braking at the idle"
    );
    assert_eq!(
        drivetrain.clutch_torque_nm, 0.0,
        "nothing crosses the clutch"
    );
    assert!(
        (drivetrain.clutch - LAUNCH_ENGAGEMENT_MIN).abs() < 1e-3,
        "a third engaged at a standstill: {}",
        drivetrain.clutch
    );
    assert!(
        drivetrain.clutch_slipping,
        "a third engaged cannot hold an engine at a standstill"
    );
    for wheel in &engined_state.wheels {
        assert_eq!(wheel.drive_torque_nm, 0.0);
    }
}

#[test]
fn the_car_accelerates_through_its_gears_and_the_engine_follows_the_wheels() {
    // On a world of 1,024 m this car drove off the edge at tick 1,300 at full throttle and
    // fell while the test went on: its fourth shift was the engine running up over wheels that
    // hung in the air, not a gear change on the road. So: 4,096 m at the same cell, the car
    // still on the terrain at the end, and a drag that takes the fifth gear on the ground.
    let (mut sim, car) = sim_at(
        flat(4096.0, 8.0),
        powered(DRAG_ON_THE_GROUND),
        [0.0, REST_M + RADIUS_M, 0.0],
    );
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let mut shifts: Vec<(i8, i8, f64, f64)> = Vec::new();
    let mut was_locked = false;
    let mut open_ticks = 0u32;
    let mut top_speed: f64 = 0.0;
    for _ in 0..2400 {
        sim.step(1);
        let state = sim.vehicle(car).unwrap();
        let drivetrain = state.drivetrain.as_ref().unwrap();
        top_speed = top_speed.max(state.speed_mps);
        if let Some((to, _)) = drivetrain.shifting {
            if was_locked {
                shifts.push((drivetrain.gear, to, drivetrain.engine_rpm, 0.0));
            }
            // A shift: the clutch is open, the throttle is cut and the engine brakes.
            assert_eq!(drivetrain.clutch, 0.0);
            assert!(
                drivetrain.clutch_torque_nm == 0.0,
                "{}",
                drivetrain.clutch_torque_nm
            );
            assert!(
                drivetrain.engine_torque_nm < 0.0,
                "the engine falls to its idle: {}",
                drivetrain.engine_torque_nm
            );
            assert!(
                state
                    .wheels
                    .iter()
                    .all(|wheel| wheel.drive_torque_nm == 0.0)
            );
            open_ticks += 1;
            was_locked = false;
        } else if !drivetrain.clutch_slipping {
            if !was_locked {
                if let Some(last) = shifts.last_mut() {
                    last.3 = drivetrain.engine_rpm;
                }
                was_locked = true;
            }
            // Locked in gear: the engine turns with the driven wheels.
            let gear = usize::try_from(drivetrain.gear).unwrap();
            assert!((1..=5).contains(&gear), "forward: {}", drivetrain.gear);
            let rear = &state.wheels[2..];
            let mean = rear.iter().map(|wheel| wheel.spin_rad_s).sum::<f64>() / 2.0;
            let expected = ratio(gear) * mean / RAD_S_PER_RPM;
            assert!(
                (drivetrain.engine_rpm - expected).abs() < 1e-6 * expected.max(1.0),
                "{} against {expected}",
                drivetrain.engine_rpm
            );
            if drivetrain.engine_rpm < 6000.0 {
                assert!(drivetrain.clutch_torque_nm > 0.0, "driving");
            }
            let each = drivetrain.clutch_torque_nm * ratio(gear) / 2.0;
            for wheel in rear {
                assert!((wheel.drive_torque_nm - each).abs() < 1e-6 * each.abs());
            }
        }
    }
    assert_eq!(open_ticks, 60, "four shifts of 15 ticks");
    assert_eq!(
        shifts
            .iter()
            .map(|(from, to, _, _)| (*from, *to))
            .collect::<Vec<_>>(),
        [(1, 2), (2, 3), (3, 4), (4, 5)],
        "up through the box, one gear at a time"
    );
    for (&(from, to, before, after), pair) in shifts.iter().zip(GEAR_RATIOS.windows(2)) {
        let [from_ratio, to_ratio] = pair else {
            panic!("a pair of ratios");
        };
        // Wide open, the shift starts at the up-shift point: 5645 rpm.
        assert!(
            (5200.0..5800.0).contains(&before),
            "{from} to {to} from {before} rpm"
        );
        // The engine falls by the ratios: the wheels keep turning, the gear changes.
        let expected = to_ratio / from_ratio;
        assert!(
            ((after / before) / expected - 1.0).abs() < 0.05,
            "{from} to {to}: {before} to {after} rpm, {expected}"
        );
    }
    assert!(
        top_speed > 25.0,
        "{top_speed} m/s: fifth gear pulls past 90 km/h"
    );
    // Still on the terrain at the end: the car is a vehicle, not a thing at the floor of the
    // world (`edge_things.rs`).
    let at = common::pos(&sim, car);
    assert!(
        at[1] > -1.0 && at[2].abs() < 2048.0,
        "{at:?}: on the terrain, within its edge"
    );
}

/// The top speed of the car with the default engine in the one gear `gear_ratio`, where the
/// engine's power meets the resistance: the driven tyres' slip from their stiffness, the
/// tyre's arm by its squash under the rear axle's share of the weight.
fn top_speed_closed_form(gear_ratio: f64, drag: f64, rolling: f64, tyre_stiffness: f64) -> f64 {
    let engine = &Drivetrain::default().engine;
    let rho = gear_ratio * FINAL_DRIVE;
    let load = MASS_KG * GRAVITY_MPS2 / 4.0;
    let arm = RADIUS_M - load / tyre_stiffness;
    let resist = |v: f64| rolling * MASS_KG * GRAVITY_MPS2 + drag * v * v;
    let drive = |v: f64| {
        // Force balance on a driven wheel gives its slip: F = C kappa Fz.
        let kappa = resist(v) / (2.0 * TYRE_SLIP_STIFFNESS_DEFAULT * load);
        let rpm = rho * v * (1.0 + kappa) / RADIUS_M / RAD_S_PER_RPM;
        engine.torque_at(rpm) * rho / arm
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
fn the_top_speed_is_where_the_engines_power_meets_the_resistance() {
    let (drag, rolling) = (20.0, 0.0);
    let (mut sim, car) = sim_at(
        flat(1024.0, 8.0),
        one_gear(powered(drag), 3.5),
        [0.0, REST_M + RADIUS_M, 400.0],
    );
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let mut speeds = Vec::new();
    for _ in 0..1800 {
        sim.step(1);
        speeds.push(speed(&sim, car));
    }
    let (last, before) = (speeds[1799], speeds[1620]);
    assert!(
        (last - before).abs() < 0.01,
        "steady after 27 s: {before} to {last}"
    );
    let state = sim.vehicle(car).unwrap();
    let drivetrain = state.drivetrain.as_ref().unwrap();
    assert!(!drivetrain.clutch_slipping && drivetrain.clutch_torque_nm > 0.0);
    let stiffness = state.wheels[2].tyre_stiffness_n_per_m;
    assert!(stiffness > 1.0e5, "{stiffness} N/m");
    let closed = top_speed_closed_form(3.5, drag, rolling, stiffness);
    assert!(
        ((last / closed) - 1.0).abs() < 0.03,
        "the sim settles at {last} m/s, the closed form at {closed}"
    );
    assert_eq!(drivetrain.gear, 1, "one gear: nothing shifts");

    // Launched faster than it can hold, it falls back to the same speed.
    let (mut sim, car) = sim_at(
        flat(1024.0, 8.0),
        one_gear(powered(drag), 3.5),
        [0.0, REST_M + RADIUS_M, 400.0],
    );
    launch(&mut sim, car, 18.0);
    ticks(&mut sim, 15);
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    ticks(&mut sim, 1500);
    let back = speed(&sim, car);
    assert!(
        ((back / closed) - 1.0).abs() < 0.03,
        "from 18 m/s it settles at {back} m/s, the closed form at {closed}"
    );
}

/// The time to `target_mps` by a quasi-static integration: full throttle, the engine's
/// inertia through the gear of the moment, the clutch's capacity over the launch, a shift
/// where the up-shift point lies wide open, coasting while it takes.
fn quasi_static_time(target_mps: f64, drag: f64, rolling: f64, tyre_stiffness: f64) -> f64 {
    let engine = &Drivetrain::default().engine;
    let load = MASS_KG * GRAVITY_MPS2 / 4.0;
    let arm = RADIUS_M - load / tyre_stiffness;
    let idle = IDLE_RPM * RAD_S_PER_RPM;
    let up_at = (IDLE_RPM + gamecraft_world::drivetrain::SHIFT_UP_SHARE * (LIMITER_RPM - IDLE_RPM))
        * RAD_S_PER_RPM;
    let dt: f64 = 0.005;
    let (mut v, mut t, mut gear) = (0.0, 0.0, 1usize);
    while v < target_mps {
        while gear < 5 && ratio(gear) * v / RADIUS_M >= up_at {
            t += SHIFT_TIME_DEFAULT_S;
            gear += 1;
        }
        let rho = ratio(gear);
        let input = rho * v / RADIUS_M;
        // Over the launch the clutch slips at its capacity; once the engine is at its idle
        // in the gear it is locked and gives its curve.
        let engagement =
            LAUNCH_ENGAGEMENT_MIN + (1.0 - LAUNCH_ENGAGEMENT_MIN) * (input / idle).clamp(0.0, 1.0);
        let torque = engine
            .torque_at(input / RAD_S_PER_RPM)
            .min(engagement * CLUTCH_TORQUE_DEFAULT_NM);
        let force = torque * rho / arm;
        let wheels_inertia = 4.0 * WHEEL_INERTIA_KG_M2;
        let effective = MASS_KG
            + (ENGINE_INERTIA_DEFAULT_KG_M2 * rho * rho + wheels_inertia) / (RADIUS_M * RADIUS_M);
        let acceleration = (force - rolling * MASS_KG * GRAVITY_MPS2 - drag * v * v) / effective;
        assert!(acceleration > 0.0);
        // The last stretch ends on the target, not past it.
        let step = dt.min((target_mps - v) / acceleration);
        v += step * acceleration;
        t += step;
    }
    t
}

#[test]
fn zero_to_hundred_takes_what_its_power_to_weight_says() {
    let (mut sim, car) = sim_at(
        flat(1024.0, 8.0),
        powered(0.5),
        [0.0, REST_M + RADIUS_M, 0.0],
    );
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let hundred = 100.0 / 3.6;
    let mut ticks_to_hundred = 0u32;
    while speed(&sim, car) < hundred {
        sim.step(1);
        ticks_to_hundred += 1;
        assert!(ticks_to_hundred < 1200, "it never gets to 100 km/h");
    }
    let measured = f64::from(ticks_to_hundred) * DT;
    // Kinetic energy over peak power is the least it can take; twice that and a fifth the
    // most a car with a real gearbox and real tyres needs.
    let least = 0.5 * MASS_KG * hundred * hundred / PEAK_POWER_W;
    assert!(
        (least..=2.2 * least).contains(&measured),
        "0 to 100 in {measured} s; {least} is the power's own"
    );
    let stiffness = sim.vehicle(car).unwrap().wheels[2].tyre_stiffness_n_per_m;
    let expected = quasi_static_time(hundred, 0.5, 0.015, stiffness);
    assert!(
        (measured / expected - 1.0).abs() < 0.15,
        "the sim takes {measured} s, the quasi-static integration {expected}"
    );
}

#[test]
fn engine_braking_slows_a_coasting_car_by_its_curve() {
    let (drag, rolling) = (0.0, 0.015);
    let vehicle = Vehicle {
        drag,
        rolling_resistance: rolling,
        ..one_gear(powered(drag), 2.0)
    };
    // For each run: the speed its measured stretch starts at, and how much it lost over it.
    let mut runs = Vec::new();
    for clutch in [0.0, 1.0] {
        let (mut sim, car) = sim_of(vehicle.clone());
        launch(&mut sim, car, 20.0);
        drive(
            &mut sim,
            car,
            VehicleInput {
                clutch,
                ..VehicleInput::ZERO
            },
        );
        ticks(&mut sim, 120);
        let from = speed(&sim, car);
        let drivetrain = gear_box(&sim, car);
        if clutch == 0.0 {
            assert!(
                !drivetrain.clutch_slipping,
                "the engine turns with the wheels"
            );
            assert!(
                drivetrain.engine_torque_nm < 0.0,
                "a closed throttle brakes: {}",
                drivetrain.engine_torque_nm
            );
        } else {
            assert_eq!(drivetrain.clutch, 0.0);
            assert_eq!(
                drivetrain.clutch_torque_nm, 0.0,
                "the pedal down: nothing crosses"
            );
        }
        ticks(&mut sim, 180);
        runs.push(from);
        runs.push(speed(&sim, car) - from);
    }
    let ((in_gear_from, in_gear), (coasting_from, coasting)) =
        ((runs[0], runs[1]), (runs[2], runs[3]));
    assert!(
        coasting < 0.0 && in_gear < coasting,
        "in gear {in_gear}, coasting {coasting}"
    );
    // What the engine took off over the 3 s against the closed form: its braking torque
    // through the gear, growing from nothing at the idle to all of it at the limiter, on
    // the car with the engine's own inertia through the gear. The rolling resistance is the
    // same in both runs and falls out of the difference.
    let taken = in_gear - coasting;
    let stiffness = 240_000.0_f64;
    let rho = ratio(2);
    let load = MASS_KG * GRAVITY_MPS2 / 4.0;
    let arm = RADIUS_M - load / stiffness;
    let idle = IDLE_RPM * RAD_S_PER_RPM;
    let span = (LIMITER_RPM - IDLE_RPM) * RAD_S_PER_RPM;
    let effective = MASS_KG + ENGINE_INERTIA_DEFAULT_KG_M2 * rho * rho / (arm * arm);
    let mut expected = 0.0;
    let mut v = in_gear_from;
    for _ in 0..180 {
        let omega = rho * v / arm;
        let braking = ENGINE_BRAKING_DEFAULT_NM * ((omega - idle) / span).clamp(0.0, 1.0);
        expected += DT * braking * rho / arm / effective;
        v -= DT * rolling * GRAVITY_MPS2;
    }
    let _ = coasting_from;
    assert!(
        ((taken + expected) / expected).abs() < 0.15,
        "the engine took off {} m/s, the closed form {expected}",
        -taken
    );
}

/// Brakes the launched car from 15 m/s to a standstill with `input`: how long it took, how
/// far the rear and the front tyres slid above 1 m/s, and how far it yawed.
fn stop_from_15(vehicle: Vehicle, input: VehicleInput) -> (u32, f64, f64, f64) {
    let (mut sim, car) = sim_of(vehicle);
    launch(&mut sim, car, 15.0);
    ticks(&mut sim, 60);
    drive(&mut sim, car, input);
    let mut rear_most = 0.0_f64;
    let mut front_most = 0.0_f64;
    let mut yaw_most = 0.0_f64;
    let mut elapsed = 0u32;
    while speed(&sim, car) > 0.05 {
        sim.step(1);
        elapsed += 1;
        assert!(elapsed < 600, "it never stops");
        let state = sim.vehicle(car).unwrap();
        // Under 1 m/s a braked wheel stops before the car does, as any car's would.
        if state.speed_mps <= 1.0 {
            continue;
        }
        for (index, wheel) in state.wheels.iter().enumerate() {
            if index < 2 {
                front_most = front_most.max(wheel.slip_ratio.abs());
            } else {
                rear_most = rear_most.min(wheel.slip_ratio);
            }
        }
        yaw_most = yaw_most.max(state.yaw_rate_dps.abs());
    }
    (elapsed, rear_most, front_most, yaw_most)
}

#[test]
fn an_even_brake_split_locks_the_rear_and_a_65_bias_keeps_it_rolling() {
    let brakes = |bias: Option<f64>| Vehicle {
        brakes: Some(Brakes {
            bias,
            front_wheels: vec![0, 1],
            ..Brakes::default()
        }),
        ..powered(0.5)
    };
    let pedal = VehicleInput {
        brake: 1.0,
        clutch: 1.0,
        ..VehicleInput::ZERO
    };
    let mut stopping = Vec::new();
    for (bias, rear_locks) in [(Some(0.5), true), (Some(0.65), false), (None, false)] {
        let (elapsed, rear, front, yaw) = stop_from_15(brakes(bias), pedal);
        let share = bias.unwrap_or(0.65);
        assert!(
            front < 0.2,
            "bias {share}: the front tyres hold, short of locking: {front}"
        );
        assert!(
            yaw < 1.0,
            "bias {share}: it stops in a straight line: {yaw} deg/s"
        );
        if rear_locks {
            assert!(rear <= -0.9, "an even split locks the rear: {rear}");
        } else {
            assert!(
                rear > -0.1,
                "bias {share}: the rear tyres keep rolling: {rear}"
            );
        }
        stopping.push(elapsed);
    }
    assert!(
        (f64::from(stopping[1]) / f64::from(stopping[2]) - 1.0).abs() < 0.1,
        "the default is the 0.65 split: {stopping:?} ticks"
    );

    // Each wheel's torque is the split of the block, read back from the brakes.
    let (mut sim, car) = sim_of(brakes(None));
    launch(&mut sim, car, 15.0);
    ticks(&mut sim, 60);
    drive(&mut sim, car, pedal);
    sim.step(1);
    let state = sim.vehicle(car).unwrap();
    for (index, wheel) in state.wheels.iter().enumerate() {
        let expected = if index < 2 {
            900.0
        } else {
            900.0 * 0.35 / 0.65
        };
        assert!(
            (wheel.brake_torque_nm - expected).abs() < 1.0,
            "wheel {index} takes {expected}: {}",
            wheel.brake_torque_nm
        );
    }
}

#[test]
fn the_flywheel_is_mass_in_a_stop_in_gear_and_takes_part_of_a_handbrake() {
    // In gear the flywheel is mass the rear tyres must slow too: with the clutch down the
    // car stops in a few per cent less time.
    let vehicle = Vehicle {
        brakes: Some(Brakes {
            front_wheels: vec![0, 1],
            handbrake_wheels: vec![2, 3],
            ..Brakes::default()
        }),
        ..powered(0.5)
    };
    let (in_gear, rear_in_gear, _, _) = stop_from_15(
        vehicle.clone(),
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let (pedal_down, rear_pedal, _, _) = stop_from_15(
        vehicle.clone(),
        VehicleInput {
            brake: 1.0,
            clutch: 1.0,
            ..VehicleInput::ZERO
        },
    );
    assert!(
        rear_in_gear > -0.1 && rear_pedal > -0.1,
        "{rear_in_gear}, {rear_pedal}"
    );
    assert!(
        in_gear > pedal_down && in_gear <= pedal_down + 10,
        "in gear {in_gear} ticks, the pedal down {pedal_down}"
    );

    let mut rears = Vec::new();
    for handbrake in [0.0, 1.0] {
        let (mut sim, car) = sim_of(vehicle.clone());
        launch(&mut sim, car, 10.0);
        ticks(&mut sim, 15);
        drive(
            &mut sim,
            car,
            VehicleInput {
                steer: 0.3,
                handbrake,
                ..VehicleInput::ZERO
            },
        );
        ticks(&mut sim, 45);
        let state = sim.vehicle(car).unwrap();
        rears.push((state.wheels[2].slip_ratio, state.wheels[3].slip_ratio));
    }
    let (_, plain_outer) = rears[0];
    let (braked_inner, braked_outer) = rears[1];
    assert!(plain_outer.abs() < 0.05, "{rears:?}");
    assert!(
        braked_inner <= -0.9,
        "in gear the handbrake still locks the inner rear: {braked_inner}"
    );
    assert!(
        braked_outer.abs() < 0.1,
        "but the flywheel, spun down through the clutch, holds the outer rear back from sliding: {braked_outer}"
    );
}

#[test]
fn the_handbrake_turn_slides_the_rear_and_swings_the_nose_round() {
    // As a driver does it: the handbrake with the clutch down.
    let mut angles = Vec::new();
    for handbrake in [0.0, 1.0] {
        let (mut sim, car) = sim_of(powered(0.5));
        launch(&mut sim, car, 10.0);
        ticks(&mut sim, 15);
        drive(
            &mut sim,
            car,
            VehicleInput {
                steer: 0.3,
                handbrake,
                clutch: 1.0,
                ..VehicleInput::ZERO
            },
        );
        let mut rear_most = 0.0_f64;
        let mut outer_most = 0.0_f64;
        let mut front_most = 0.0_f64;
        for _ in 0..45 {
            sim.step(1);
        }
        let state = sim.vehicle(car).unwrap();
        for (index, wheel) in state.wheels.iter().enumerate() {
            match index {
                0 | 1 => front_most = front_most.max(wheel.slip_ratio.abs()),
                2 => rear_most = rear_most.min(wheel.slip_ratio),
                _ => outer_most = wheel.slip_ratio.abs(),
            }
        }
        angles.push((slip_angle_deg(&sim, car), front_most, rear_most, outer_most));
    }
    let (plain, braked) = (angles[0], angles[1]);
    assert!(
        plain.1 < 0.05 && plain.3 < 0.05,
        "without the handbrake the front and the outer rear tyre hold: {plain:?}"
    );
    assert!(
        braked.1 < 0.05,
        "with it the front tyres still hold: {braked:?}"
    );
    assert!(
        braked.2 <= -0.15 && braked.3 >= 0.15,
        "and both rear tyres slide: {braked:?}"
    );
    assert!(
        braked.0.abs() >= 1.5 * plain.0.abs(),
        "the tail steps out: {:.1} deg against {:.1} without the handbrake",
        braked.0.abs(),
        plain.0.abs()
    );
}

/// How long the handbrake turn is followed, ticks: two seconds.
const HANDBRAKE_TURN_TICKS: u32 = 120;
/// The speed it is started at, metres per second: 54 km/h, a rally pace into a hairpin.
const HANDBRAKE_TURN_MPS: f64 = 15.0;
/// How much further, degrees, the handbrake turn must swing the car's heading than the
/// same turn without the handbrake, at some moment of the two seconds.
const HANDBRAKE_TURN_SWING_DEG: f64 = 60.0;
/// A hill of a box, ten percent: pitched by this many degrees (`tyre_grip.rs`).
const HILL_DEG: f64 = 5.71;

/// The car's heading, degrees about its own up: left positive.
fn heading_deg(sim: &Sim, car: EntityId) -> f64 {
    sim.world().entity(car).unwrap().rotation_y_deg
}

/// An angle's change, degrees, within half a turn either way.
fn wrap_deg(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

#[test]
fn a_car_at_speed_swings_its_tail_on_the_handbrake_where_the_turn_alone_holds_it() {
    // As a driver does it: the handbrake with the clutch down and the wheel turned a third.
    // The rear wheels lock and their contacts slide as a whole, so the tail comes round: at
    // some moment of the two seconds the car's heading has swung further than the same
    // turn's by more than `HANDBRAKE_TURN_SWING_DEG`.
    let mut runs = Vec::new();
    for handbrake in [0.0, 1.0] {
        let (mut sim, car) = sim_of(powered(0.5));
        launch(&mut sim, car, HANDBRAKE_TURN_MPS);
        ticks(&mut sim, 15);
        drive(
            &mut sim,
            car,
            VehicleInput {
                steer: 0.3,
                handbrake,
                clutch: 1.0,
                ..VehicleInput::ZERO
            },
        );
        let mut heading = heading_deg(&sim, car);
        let mut turned = 0.0;
        let mut headings = Vec::new();
        let (mut rear_slip, mut front_slip) = (0.0_f64, 0.0_f64);
        for tick in 0..HANDBRAKE_TURN_TICKS {
            sim.step(1);
            let now = heading_deg(&sim, car);
            turned += wrap_deg(now - heading);
            heading = now;
            headings.push(turned);
            // The slip as the turn begins, before either car slides of its own accord.
            if tick < 15 {
                let state = sim.vehicle(car).unwrap();
                let (front, rear) = state.wheels.split_at(2);
                rear_slip = rear_slip.min(rear[0].slip_ratio).min(rear[1].slip_ratio);
                front_slip = front_slip
                    .max(front[0].slip_ratio.abs())
                    .max(front[1].slip_ratio.abs());
            }
        }
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        runs.push((headings, rear_slip, front_slip));
    }
    let (plain, braked) = (&runs[0].0, &runs[1].0);
    // The most the handbrake turn leads the plain turn by, over the two seconds.
    let lead = plain
        .iter()
        .zip(braked.iter())
        .map(|(a, b)| (b - a).abs())
        .fold(0.0, f64::max);
    assert!(
        lead > HANDBRAKE_TURN_SWING_DEG,
        "the handbrake turn leads the turn by {lead} deg at most: {plain:?} against {braked:?}"
    );
    // The rear wheels read as locked, at full longitudinal slip, on the handbrake from its
    // first ticks. Without it they are never locked: the engine drags them while the clutch
    // is still opening, and no further.
    assert!(
        runs[1].1 <= -0.9 && runs[0].1 > -0.9,
        "rear slip ratio: {} on the handbrake, {} without",
        runs[1].1,
        runs[0].1
    );
    assert!(
        runs[1].2 < 0.9 && runs[0].2 < 0.9,
        "the front wheels are never locked: {} {}",
        runs[1].2,
        runs[0].2
    );
}

/// The car on a hill of ten percent, as `tyre_grip.rs` makes it: a box pitched under it,
/// the car pitched with it, its handbrake on and six seconds gone by for its tyres to
/// settle.
fn parked_on_the_hill(vehicle: Vehicle) -> (Sim, EntityId) {
    let mut world = common::flat_world(0.0);
    let half = HILL_DEG.to_radians() * 0.5;
    world
        .add_entity(EntityDraft {
            name: "Hill".into(),
            position: [0.0, 0.0, 100.0],
            pitch_deg: HILL_DEG,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [4.0, 0.4, 60.0],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let up = [0.0, half.pcos(), -half.psin()];
    let height = REST_M + RADIUS_M + 0.3;
    let at = [up[0] * height, 0.2 + up[1] * height, 100.0 + up[2] * height];
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: at,
            pitch_deg: HILL_DEG,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: wheels(),
                    ..vehicle
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.set_vehicle_input(
        car,
        VehicleInput {
            handbrake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(360);
    (sim, car)
}

#[test]
fn a_parked_car_holds_on_its_handbrake_to_the_bit_on_the_flat_and_two_runs_agree_on_a_hill() {
    // With the `brakes` block the handbrake is a torque on the rear wheels, without it the
    // force of the brakes on them: a wheel the handbrake holds at a standstill holds as a
    // spring does, and the new sliding of a locked contact is nothing at a standstill.
    let blocked = Vehicle {
        drag: 0.5,
        brakes: Some(Brakes::default()),
        ..Vehicle::default()
    };
    let by_force = Vehicle {
        drag: 0.5,
        ..Vehicle::default()
    };
    for vehicle in [&blocked, &by_force] {
        let (mut sim, car) = sim_of(vehicle.clone());
        drive(
            &mut sim,
            car,
            VehicleInput {
                handbrake: 1.0,
                ..VehicleInput::ZERO
            },
        );
        // Four seconds: it stops on its brake, rests and sleeps (the sleep of its body is
        // in the hash, so the hash is taken once it does: `body_sleep`).
        ticks(&mut sim, 240);
        let before = physics_hash(&sim);
        let state = sim.vehicle(car).unwrap();
        assert!(state.sleeping, "{state:?}");
        assert!(state.speed_mps.abs() < 1.0e-3, "{state:?}");
        for wheel in &state.wheels {
            assert_eq!(wheel.skid, 1.0, "{wheel:?}");
            assert!(wheel.slip_ratio.abs() < 1.0e-6, "{wheel:?}");
        }
        // The hash of the physics alone (the whole state's holds the tick): that of a car at
        // rest is the same ten seconds on, as step 2's is with its brakes on or off.
        ticks(&mut sim, 600);
        assert_eq!(physics_hash(&sim), before, "{:?}", sim.problems());
        // Let go: it wakes, and on the flat it stays where it stood, to the bit, awake and
        // asleep again.
        let stood = sim.physics().pose(car).unwrap();
        drive(&mut sim, car, VehicleInput::ZERO);
        ticks(&mut sim, 1);
        assert!(!sim.vehicle(car).unwrap().sleeping, "let go, it wakes");
        assert!(sim.vehicle(car).unwrap().speed_mps.abs() < 1.0e-3);
        assert_eq!(sim.physics().pose(car).unwrap(), stood);
        ticks(&mut sim, 240);
        let let_go = physics_hash(&sim);
        assert_eq!(sim.physics().pose(car).unwrap(), stood);
        ticks(&mut sim, 120);
        assert_eq!(physics_hash(&sim), let_go);
    }
    // On the hill the pull is 1170 N: the rear wheels' grip is twice that. There the hold
    // catches the car on most ticks, not all, so it is held to a micrometre, not to the
    // bit, and two runs end on the same hash.
    let parked = |vehicle: &Vehicle| {
        let (mut sim, car) = parked_on_the_hill(vehicle.clone());
        let settled = common::pos(&sim, car);
        ticks(&mut sim, 300);
        let now = common::pos(&sim, car);
        let wandered = (0..3)
            .map(|axis| (now[axis] - settled[axis]).abs())
            .fold(0.0, f64::max);
        assert!(wandered < 1.0e-6, "{settled:?} {now:?}");
        let state = sim.vehicle(car).unwrap();
        assert!(state.speed_mps.abs() < 1.0e-3, "{state:?}");
        for wheel in &state.wheels {
            assert!(wheel.contact && wheel.skid == 1.0, "{wheel:?}");
        }
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        sim.state_hash()
    };
    for vehicle in [&blocked, &by_force] {
        assert_eq!(parked(vehicle), parked(vehicle));
    }
}

#[test]
fn the_handbrake_holds_whatever_wheels_are_furthest_back_however_few_there_are() {
    // A vehicle whose wheels all stand as far back as each other has no others: its
    // handbrake holds them all. Two wheels on one axle, or one alone, fall over, and
    // nothing crashes: the run is finite and two of them agree.
    let run = |positions: &[[f64; 3]]| {
        let mut world = common::flat_world(0.0);
        let wheels: Vec<Wheel> = positions
            .iter()
            .map(|position| Wheel {
                tyre_pressure_kpa: Some(220.0),
                ..Wheel::at(*position)
            })
            .collect();
        let count = wheels.len();
        let car = world
            .add_entity(EntityDraft {
                name: "Cart".into(),
                position: [0.0, REST_M + RADIUS_M, 100.0],
                components: vec![
                    Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size: [1.8, 0.6, 4.0],
                        ..Shape::default()
                    }),
                    Component::Body(Body::of_mass(MASS_KG)),
                    Component::Vehicle(Vehicle {
                        wheels,
                        drag: 0.5,
                        ..Vehicle::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        sim.impulse_body(car, [0.0, 0.0, -MASS_KG * 5.0], [0.0; 3], None)
            .unwrap();
        sim.set_vehicle_input(
            car,
            VehicleInput {
                handbrake: 1.0,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
        ticks(&mut sim, 180);
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        let state = sim.vehicle(car).unwrap();
        assert!(state.speed_mps.is_finite(), "{state:?}");
        assert_eq!(state.wheels.len(), count);
        assert!(
            state
                .wheels
                .iter()
                .all(|wheel| wheel.slip_ratio.is_finite() && wheel.lateral_force_n.is_finite()),
            "{state:?}"
        );
        sim.state_hash()
    };
    for positions in [
        vec![[-0.8, 0.0, 0.0], [0.8, 0.0, 0.0]],
        vec![[0.0, 0.0, -1.3], [-0.8, 0.0, 1.3], [0.8, 0.0, 1.3]],
        vec![[0.0, 0.0, 0.0]],
    ] {
        assert_eq!(run(&positions), run(&positions), "{positions:?}");
    }
}

/// The car with a `steering` block of the default rate, `damping_nm_s` of damping and the
/// default inertia, on the powered car.
fn steered_vehicle(damping_nm_s: f64) -> Vehicle {
    Vehicle {
        steering: Some(gamecraft_world::Steering {
            rate_dps: 60.0,
            half_rate_mps: gamecraft_world::limits::STEER_HALF_RATE_DEFAULT_MPS,
            inertia_kg_m2: gamecraft_world::limits::STEER_INERTIA_DEFAULT_KG_M2,
            damping_nm_s,
        }),
        ..powered(0.5)
    }
}

/// The aligning moment of the car's front tyres on its steering, newton-metres.
fn steering_moment(sim: &Sim, car: EntityId) -> f64 {
    let state = sim.vehicle(car).unwrap();
    state.wheels[0].aligning_torque_nm + state.wheels[1].aligning_torque_nm
}

/// The car of `tune` launched at `mps`, the clutch down, `steer` of the lock held for `held`
/// ticks.
fn holding(mps: f64, steer: f64, held: u32, tune: Vehicle) -> (Sim, EntityId) {
    let (mut sim, car) = sim_of(tune);
    launch(&mut sim, car, mps);
    ticks(&mut sim, 15);
    drive(
        &mut sim,
        car,
        VehicleInput {
            steer,
            clutch: 1.0,
            ..VehicleInput::ZERO
        },
    );
    ticks(&mut sim, held);
    (sim, car)
}

#[test]
fn a_steering_let_go_at_10_mps_from_20_deg_is_home_within_six_seconds() {
    // 10 m/s, 20 degrees held, let go. The moment of the tyres' trail brings the wheels back
    // towards straight as the car rolls. At this lock the front tyres are at their peak, where
    // the trail is nothing: the steering stands until the car has slowed a little, and then
    // returns, slower as the slip angle at the front falls with it: home, within two degrees,
    // after six seconds, and there it stays.
    let (mut sim, car) = holding(10.0, 0.44, 60, steered_vehicle(200.0));
    let held = sim.vehicle(car).unwrap().steer_deg;
    assert!((held - 19.8).abs() < 1.0e-9, "20 degrees held: {held}");
    assert!(
        steering_moment(&sim, car) <= 0.0,
        "the tyres never turn it further out: {}",
        steering_moment(&sim, car)
    );
    drive(
        &mut sim,
        car,
        VehicleInput {
            clutch: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let mut after = Vec::new();
    for _ in 0..7 {
        ticks(&mut sim, 60);
        after.push(sim.vehicle(car).unwrap().steer_deg);
    }
    eprintln!("let go at 10 m/s from {held} deg: {after:?}");
    assert!(after[1] < held - 0.5, "two seconds on: {:?}", after);
    assert!(after[5].abs() < 2.0, "home within six seconds: {after:?}");
    assert!(after[6].abs() < 2.0, "and there it stays: {after:?}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_steering_let_go_at_15_mps_weaves_past_the_centre_once_and_settles() {
    // Faster, from less lock, the return is quick, and on the default damping the steering
    // is underdamped: past the centre by a couple of degrees within a second, home within a
    // second and a half, and there it stays.
    let (mut sim, car) = holding(15.0, 0.5, 30, steered_vehicle(200.0));
    let held = sim.vehicle(car).unwrap().steer_deg;
    assert!(
        (9.0..13.0).contains(&held),
        "half the lock at 15 m/s, a quarter of a second: {held}"
    );
    drive(
        &mut sim,
        car,
        VehicleInput {
            clutch: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let (mut least, mut marks) = (held, Vec::new());
    for tick in 1..=90 {
        sim.step(1);
        let now = sim.vehicle(car).unwrap().steer_deg;
        least = least.min(now);
        if tick % 6 == 0 {
            marks.push(format!("{now:.2}"));
        }
    }
    eprintln!("let go at 15 m/s from {held} deg: {marks:?}");
    assert!(
        (-4.0..-1.0).contains(&least),
        "it weaves past the centre once: {least} ({marks:?})"
    );
    let home = sim.vehicle(car).unwrap().steer_deg;
    assert!(home.abs() < 0.5, "home within a second and a half: {home}");
    ticks(&mut sim, 60);
    let stood = sim.vehicle(car).unwrap().steer_deg;
    assert!(stood.abs() < 0.5, "and there it stays: {stood}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn reverse_and_back_again() {
    // A wide flat world: the engine alone takes some 20 s to stop a car rolling backwards
    // at 5 m/s in reverse, a long way.
    let (mut sim, car) = sim_at(
        flat(2048.0, 8.0),
        powered(0.5),
        [0.0, REST_M + RADIUS_M, 0.0],
    );
    // Seven tenths of the throttle, a driver's reverse. Floored from rest, the launch brings
    // the engine to where it pulls most, 130 N.m where it once gave its idle's 95, or 5.1 kN
    // at the wheels, and the driven axle unloads in reverse to 4.8 kN of grip: the car
    // light at the back then spins its wheels.
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: -0.7,
            ..VehicleInput::ZERO
        },
    );
    let mut ticks_to_reverse = None;
    // Fifteen of these ticks go to the launch: under an open throttle the clutch waits for
    // the engine to come up to where it pulls most before it bites.
    let mut reached = None;
    for tick in 1..=600 {
        sim.step(1);
        let drivetrain = gear_box(&sim, car);
        if drivetrain.gear == -1 && drivetrain.shifting.is_none() && ticks_to_reverse.is_none() {
            ticks_to_reverse = Some(tick);
        }
        if speed(&sim, car) < -5.0 && drivetrain.gear == -1 && drivetrain.shifting.is_none() {
            reached = Some(tick);
            break;
        }
    }
    let reached = reached.expect("it never reached 5 m/s backwards");
    assert!(reached <= 240, "{reached} ticks to 5 m/s backwards");
    let ticks_to_reverse = ticks_to_reverse.expect("it never gets into reverse");
    assert!(
        ticks_to_reverse <= 30,
        "{ticks_to_reverse} ticks into reverse"
    );
    assert!(
        speed(&sim, car) < -5.0,
        "{} m/s backwards",
        speed(&sim, car)
    );
    let state = sim.vehicle(car).unwrap();
    let drivetrain = state.drivetrain.as_ref().unwrap();
    assert!(!drivetrain.clutch_slipping, "locked in reverse");
    assert!(
        drivetrain.clutch_torque_nm > 0.0,
        "the engine pushes its side of the clutch"
    );
    assert!(
        drivetrain.engine_rpm > 2.0 * IDLE_RPM,
        "{} rpm",
        drivetrain.engine_rpm
    );
    assert!(drivetrain.engine_torque_nm > 0.0, "the engine makes power");
    for wheel in &state.wheels[2..] {
        assert!(
            wheel.drive_torque_nm < 0.0,
            "the reverse gear turns them backwards"
        );
        assert!(
            wheel.slip_ratio.abs() < 0.1,
            "no wheelspin off the line in reverse: {}",
            wheel.slip_ratio
        );
    }
    assert!(
        common::pos(&sim, car)[2] > 2.0,
        "it went backwards: {:?}",
        common::pos(&sim, car)
    );

    // Forward again: the engine brakes the car first, then first gear takes over.
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let mut braked = false;
    let mut back = None;
    for tick in 1..=3600 {
        sim.step(1);
        let state = sim.vehicle(car).unwrap();
        let drivetrain = state.drivetrain.as_ref().unwrap();
        // Still rolling backwards at speed, once the flywheel's surge after the throttle
        // closed has passed: the engine's closed throttle brakes it. (Near a crawl the
        // rolling resistance slows the car faster than the engine's drag would slow the
        // flywheel, and the clutch torque turns the other way.)
        if tick > 10 && drivetrain.gear == -1 && state.speed_mps < -4.5 {
            braked = true;
            assert!(
                drivetrain.engine_torque_nm < 0.0,
                "no power the wrong way round: {}",
                drivetrain.engine_torque_nm
            );
            assert!(
                drivetrain.clutch_torque_nm < 0.0,
                "the engine brakes the backward roll: {}",
                drivetrain.clutch_torque_nm
            );
        }
        if drivetrain.gear == 1 && state.speed_mps > 2.0 && back.is_none() {
            back = Some(tick);
        }
    }
    assert!(
        braked,
        "it was going backwards in reverse under a forward throttle"
    );
    let back = back.expect("it never drives forward again");
    assert!(
        back <= 2400,
        "{back} ticks to be on its way forwards, in first"
    );
    assert!(
        gear_box(&sim, car).gear >= 1,
        "and it stays in forward gears"
    );
}

#[test]
fn a_manual_changes_gear_on_the_press_and_locks_on_the_toggle() {
    let (mut sim, car) = sim_of(manual(powered(0.5)));
    let gear = |sim: &Sim| gear_box(sim, car).gear;
    // Held for a second: one shift.
    drive(
        &mut sim,
        car,
        VehicleInput {
            gear_up: true,
            ..VehicleInput::ZERO
        },
    );
    ticks(&mut sim, 60);
    assert_eq!(gear(&sim), 2, "held, it shifts once");
    drive(&mut sim, car, VehicleInput::ZERO);
    ticks(&mut sim, 3);
    drive(
        &mut sim,
        car,
        VehicleInput {
            gear_up: true,
            ..VehicleInput::ZERO
        },
    );
    ticks(&mut sim, 20);
    assert_eq!(gear(&sim), 3, "released and pressed again");
    drive(&mut sim, car, VehicleInput::ZERO);
    ticks(&mut sim, 3);
    // Down to neutral: nothing drives, the engine falls to its idle.
    for expected in [2, 1, 0] {
        drive(
            &mut sim,
            car,
            VehicleInput {
                gear_down: true,
                ..VehicleInput::ZERO
            },
        );
        ticks(&mut sim, 20);
        drive(&mut sim, car, VehicleInput::ZERO);
        ticks(&mut sim, 3);
        assert_eq!(gear(&sim), expected);
    }
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    ticks(&mut sim, 30);
    let state = sim.vehicle(car).unwrap();
    assert!(
        state
            .wheels
            .iter()
            .all(|wheel| wheel.drive_torque_nm == 0.0),
        "neutral drives nothing"
    );
    let drivetrain = state.drivetrain.as_ref().unwrap();
    assert!(
        drivetrain.engine_rpm > 3000.0,
        "a free engine revs up: {} rpm",
        drivetrain.engine_rpm
    );
    assert_eq!(drivetrain.clutch_torque_nm, 0.0);
    drive(&mut sim, car, VehicleInput::ZERO);
    ticks(&mut sim, 600);
    let rpm = gear_box(&sim, car).engine_rpm;
    assert!(
        (IDLE_RPM..1200.0).contains(&rpm),
        "a closed throttle brings it back towards its idle: {rpm} rpm"
    );
    // Down once more is reverse, and no further.
    drive(
        &mut sim,
        car,
        VehicleInput {
            gear_down: true,
            ..VehicleInput::ZERO
        },
    );
    ticks(&mut sim, 20);
    drive(&mut sim, car, VehicleInput::ZERO);
    ticks(&mut sim, 3);
    assert_eq!(gear(&sim), -1);
    // The lock button toggles the rear differential.
    let lock = |sim: &mut Sim| {
        drive(
            sim,
            car,
            VehicleInput {
                diff_lock: true,
                ..VehicleInput::ZERO
            },
        );
        sim.step(1);
        drive(sim, car, VehicleInput::ZERO);
        ticks(sim, 2);
        gear_box(sim, car).locked
    };
    assert_eq!(gear_box(&sim, car).locked, [false]);
    assert_eq!(lock(&mut sim), [true]);
    assert_eq!(gear_box(&sim, car).locked, [true], "it stays locked");
    assert_eq!(lock(&mut sim), [false]);
}

#[test]
fn a_press_made_and_taken_back_between_two_ticks_reaches_the_next_tick() {
    let (mut sim, car) = sim_of(manual(powered(0.5)));
    let gear = |sim: &Sim| gear_box(sim, car).gear;
    let (up, off) = (
        VehicleInput {
            gear_up: true,
            ..VehicleInput::ZERO
        },
        VehicleInput::ZERO,
    );
    // Let go and pressed again with no tick in between: the stored input was on at the last
    // tick and is on now, and still the press is made once.
    drive(&mut sim, car, up);
    ticks(&mut sim, 20);
    assert_eq!(gear(&sim), 2);
    drive(&mut sim, car, off);
    drive(&mut sim, car, up);
    ticks(&mut sim, 20);
    assert_eq!(gear(&sim), 3, "a press between two ticks counts");
    // Held on from tick to tick: still one press.
    ticks(&mut sim, 30);
    assert_eq!(gear(&sim), 3, "held, it shifts once");
    // A press never read is not kept: let go for a tick before the next press.
    drive(&mut sim, car, off);
    ticks(&mut sim, 20);
    drive(&mut sim, car, up);
    ticks(&mut sim, 20);
    assert_eq!(gear(&sim), 4);
}

#[test]
fn two_runs_agree_to_the_bit_and_what_the_driver_pressed_counts() {
    let run = |diff_lock: bool, gear_down: bool| -> u64 {
        let (mut sim, car) = sim_of(manual(powered(0.5)));
        let press = |flag: bool| VehicleInput {
            diff_lock: flag && diff_lock,
            gear_down: flag && gear_down,
            ..VehicleInput::ZERO
        };
        drive(
            &mut sim,
            car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::ZERO
            },
        );
        ticks(&mut sim, 90);
        drive(
            &mut sim,
            car,
            VehicleInput {
                throttle: 1.0,
                ..press(true)
            },
        );
        sim.step(1);
        drive(
            &mut sim,
            car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::ZERO
            },
        );
        ticks(&mut sim, 30);
        drive(
            &mut sim,
            car,
            VehicleInput {
                brake: 0.2,
                steer: 0.1,
                ..VehicleInput::ZERO
            },
        );
        ticks(&mut sim, 60);
        drive(
            &mut sim,
            car,
            VehicleInput {
                handbrake: 1.0,
                steer: -0.2,
                ..VehicleInput::ZERO
            },
        );
        ticks(&mut sim, 30);
        sim.state_hash()
    };
    assert_eq!(run(true, false), run(true, false), "the same run twice");
    assert_ne!(
        run(true, false),
        run(false, false),
        "the lock button counts"
    );
    assert_ne!(
        run(false, true),
        run(false, false),
        "the gear button counts"
    );
    assert_ne!(run(true, true), run(false, false));
}

/// The car's component as the simulation hands it to the wheels' model, as the adapter
/// does it.
fn spec_of(vehicle: &Vehicle) -> gamecraft_sim::physics::VehicleSpec {
    let wheel = |wheel: &Wheel| gamecraft_sim::physics::WheelSpec {
        position: wheel.position,
        radius: wheel.radius_m,
        rest_length: wheel.suspension_m,
        stiffness: wheel.stiffness,
        damping: wheel.damping,
        friction_slip: wheel.friction_slip,
        drive: wheel.drive,
        steer: wheel.steer,
        spring_n_per_m: wheel.spring_n_per_m,
        bump_n_s_per_m: wheel.bump_n_s_per_m,
        rebound_n_s_per_m: wheel.rebound_n_s_per_m,
        travel_m: wheel.travel_m,
        bump_stop_m: wheel.bump_stop_m,
        wheel_mass_kg: wheel.wheel_mass_kg,
        tyre_pressure_kpa: wheel.tyre_pressure_kpa,
        tyre_width_m: wheel.tyre_width_m,
        tyre_sidewall_m: wheel.tyre_sidewall_m,
        tyre_damping_n_s_per_m: wheel.tyre_damping_n_s_per_m,
        peak_friction: wheel.peak_friction,
        load_sensitivity: wheel.load_sensitivity,
        reference_load_n: wheel.reference_load_n,
        cornering_stiffness_n_per_rad: wheel.cornering_stiffness_n_per_rad,
        slip_stiffness: wheel.slip_stiffness,
        relaxation_length_m: wheel.relaxation_length_m,
        lateral_shape: wheel.lateral_shape,
        lateral_curvature: wheel.lateral_curvature,
        longitudinal_shape: wheel.longitudinal_shape,
        longitudinal_curvature: wheel.longitudinal_curvature,
        pneumatic_trail_m: wheel.pneumatic_trail_m,
    };
    gamecraft_sim::physics::VehicleSpec {
        wheels: vehicle.wheels.iter().map(wheel).collect(),
        substeps: vehicle.wheel_substeps,
        anti_roll: Vec::new(),
        max_steer: gamecraft_math::deg_to_rad(vehicle.max_steer_deg),
        engine_force_n: vehicle.engine_force_n,
        brake_force_n: vehicle.brake_force_n,
        rolling_resistance: vehicle.rolling_resistance,
        drag: vehicle.drag,
        drivetrain: vehicle.drivetrain.as_ref().map(|given| {
            gamecraft_sim::physics::DrivetrainSpec {
                axles: given.axles_over(&vehicle.wheels).unwrap(),
                given: given.clone(),
            }
        }),
        brakes: vehicle.brakes.clone(),
        steering: vehicle.steering,
        zones: Vec::new(),
        tracks: None,
    }
}

/// The car at `speed_mps` on the flat with the wheel `air` in the air, on a rig: the copy
/// of its chassis is carried along and does not turn, so the test is of the drivetrain.
#[allow(clippy::too_many_arguments)]
fn rigged(
    speed_mps: f64,
    air: Option<usize>,
    kind: DifferentialKind,
) -> (VehicleModel, Dynamics, Chassis, [Option<ContactPlane>; 4]) {
    let mut vehicle = one_gear(powered(0.5), 3.5);
    if let Some(drivetrain) = vehicle.drivetrain.as_mut() {
        drivetrain.axles = Some(vec![Axle {
            wheels: vec![2, 3],
            differential: Differential {
                kind,
                ..Differential::default()
            },
        }]);
    }
    let full = Vehicle {
        wheels: wheels(),
        ..vehicle
    };
    let model = VehicleModel::resolve(&spec_of(&full), MASS_KG).expect("the car resolves");
    let mut state = model.new_state();
    let spin = speed_mps / RADIUS_M;
    for wheel in &mut state.wheels {
        wheel.spin_rad_s = spin;
    }
    if let Some(drivetrain) = state.drivetrain.as_mut() {
        drivetrain.engine_rad_s = model
            .drivetrain
            .as_ref()
            .map_or(0.0, |model| model.ratio(1))
            * spin;
    }
    let chassis = Chassis {
        position: [0.0, REST_M + RADIUS_M - 0.09, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        velocity: [0.0, 0.0, -speed_mps],
        angular: [0.0; 3],
        mass: MASS_KG,
        inverse_inertia: [
            [1.0e-12, 0.0, 0.0],
            [0.0, 1.0e-12, 0.0],
            [0.0, 0.0, 1.0e-12],
        ],
        offset: [0.0; 3],
        load: [0.0; 3],
        gives: None,
        load_torque: [0.0; 3],
    };
    let flat_ground = Some(ContactPlane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let ground = [
        if air == Some(0) { None } else { flat_ground },
        if air == Some(1) { None } else { flat_ground },
        if air == Some(2) { None } else { flat_ground },
        if air == Some(3) { None } else { flat_ground },
    ];
    (model, state, chassis, ground)
}

#[test]
fn one_wheel_in_the_air_an_open_differential_gives_little_and_a_locked_axle_pulls() {
    let mut gained = Vec::new();
    for kind in [DifferentialKind::Open, DifferentialKind::Locked] {
        let (model, mut state, mut chassis, ground) = rigged(8.0, Some(2), kind);
        let asks = [TyreAsk::FREE; 4];
        let gravity = [0.0, -GRAVITY_MPS2, 0.0];
        let mut air_spin = 0.0_f64;
        let mut grounded_slip = 0.0_f64;
        for _ in 0..180 {
            let tick = model
                .step_driven(
                    &mut state,
                    &chassis,
                    &ground,
                    &asks,
                    &Drive {
                        throttle: 1.0,
                        ..Drive::COAST
                    },
                    SteeringAsk::HELD,
                    gravity,
                    DT,
                )
                .expect("the tick solves");
            chassis.position = tick.copy_position;
            chassis.velocity = tick.copy_velocity;
            air_spin = tick.wheels[2].spin_rad_s;
            grounded_slip = tick.wheels[3].slip_ratio;
        }
        gained.push(-chassis.velocity[2] - 8.0);
        if kind == DifferentialKind::Open {
            assert!(
                air_spin * RADIUS_M > 1.5 * -chassis.velocity[2],
                "the wheel in the air runs away from the car: {} against {} m/s",
                air_spin * RADIUS_M,
                -chassis.velocity[2]
            );
            assert!(
                grounded_slip.abs() < 0.05,
                "the wheel on the ground barely slips: {grounded_slip}"
            );
        } else {
            assert!(
                (air_spin * RADIUS_M + chassis.velocity[2]).abs() < 2.0,
                "a locked axle keeps the wheel in the air down with the other: {} against {} m/s",
                air_spin * RADIUS_M,
                -chassis.velocity[2]
            );
        }
    }
    let (open, locked) = (gained[0], gained[1]);
    assert!(open < 1.5, "open, the car gains {open} m/s in 3 s");
    assert!(locked > 5.0, "locked, it gains {locked} m/s");
    assert!(open < 0.3 * locked, "{open} against {locked}");
}

#[test]
fn the_fence_names_the_pedals_it_refuses() {
    let (mut sim, car) = sim_of(powered(0.5));
    let mut error = |input: VehicleInput| {
        sim.set_vehicle_input(car, input)
            .expect_err("the input is refused")
            .to_string()
    };
    assert!(
        error(VehicleInput {
            handbrake: 1.5,
            ..VehicleInput::ZERO
        })
        .contains("handbrake")
    );
    assert!(
        error(VehicleInput {
            handbrake: -0.1,
            ..VehicleInput::ZERO
        })
        .contains("handbrake")
    );
    assert!(
        error(VehicleInput {
            handbrake: f64::NAN,
            ..VehicleInput::ZERO
        })
        .contains("handbrake")
    );
    assert!(
        error(VehicleInput {
            clutch: 1.01,
            ..VehicleInput::ZERO
        })
        .contains("clutch")
    );
    assert!(
        error(VehicleInput {
            clutch: f64::NAN,
            ..VehicleInput::ZERO
        })
        .contains("clutch")
    );
    assert!(
        sim.set_vehicle_input(
            car,
            VehicleInput {
                handbrake: 1.0,
                clutch: 1.0,
                gear_up: true,
                gear_down: true,
                diff_lock: true,
                ..VehicleInput::ZERO
            }
        )
        .is_ok()
    );
}
