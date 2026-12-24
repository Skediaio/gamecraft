//! A heavy 4x4 on a road (`docs/design/vehicle-dynamics.md`, *A heavy 4x4 on a road*): the
//! test vehicle of the vehicle sprint, made of public numbers of a generic heavy utility
//! 4x4, against oracles with tolerances from the public literature. The oracles also go
//! through the pedals of the window's driving keys and the steering rate, and the same runs
//! agree to the bit.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::{Portable, deg_to_rad, wrap_deg_signed};
use gamecraft_sim::{Input, PEDAL_STOP_MPS, Sim, VehicleInput};
use gamecraft_world::{
    Axle, Body, Brakes, Component, Differential, DifferentialKind, Drivetrain, Engine, EntityDraft,
    EntityId, Gearbox, MadeOf, Shape, ShapeKind, Steering, TorquePoint, Vehicle, Wheel, World,
};

/// The vehicle's mass, kilograms, as the public numbers give it (kerb, wheels included).
const MASS_KG: f64 = 5500.0;
/// One wheel with its tyre, kilograms: a 37-inch tyre on a steel wheel.
const WHEEL_KG: f64 = 70.0;
/// The wheelbase and the track, metres.
const WHEELBASE_M: f64 = 3.3;
const TRACK_M: f64 = 1.86;
/// The rolling radius of a 37-inch tyre, metres: half of 37 x 0.0254.
const RADIUS_M: f64 = 0.47;
/// The centre of mass above the ground at rest, metres: a tall utility 4x4's.
const COM_M: f64 = 1.05;
/// The strut's rest length and its travel, metres: a double wishbone's.
const REST_M: f64 = 0.3;
const TRAVEL_M: f64 = 0.25;
/// Where the test vehicle's base stands when its tyres just touch the ground, metres: the
/// mounts are `COM_M - 0.654` above the base, the struts hang at their rest length, and the
/// tyres reach their radius below the wheels' centres. It is set down there to settle.
const ON_WHEELS_M: f64 = COM_M - 0.654 - REST_M + RADIUS_M;
/// The spring of one corner, newtons per metre: a wheel-hop frequency of 1.5 Hz on a
/// quarter of the sprung mass (Millikan & Millikan, *Race Car Vehicle Dynamics*, 1995,
/// table 2.1 gives 1.0 to 1.5 Hz for a passenger car; a heavy off-roader rides at the top).
const SPRING_N_PER_M: f64 = 115_900.0;
/// The dampers, newtons per metre per second: a damping ratio of 0.35 of critical, split
/// 0.6 bump to 1.0 rebound.
const BUMP_N_S_PER_M: f64 = 6000.0;
const REBOUND_N_S_PER_M: f64 = 10_000.0;
/// The drag, newtons per (m/s)^2: half the air's density times a drag coefficient of 0.75
/// on a frontal area of 4 m^2, a tall box with a roof rack (a sporty car's 0.6 m^2 of
/// `drag` x 2; Hucho, *Aerodynamics of Road Vehicles*, gives 0.4 to 0.6 for cars, more for
/// vans and utilities).
const DRAG: f64 = 1.84;
/// The rolling resistance of all-terrain tyres on asphalt: Gillespie (1992), table 4.1 gives
/// 0.01 to 0.015 for radial car tyres and 0.02 to 0.03 for trucks with lug tyres.
const ROLLING: f64 = 0.018;
/// The engine's torque, newton-metres, at `rpm`: a 6.5 L turbo-diesel of 190 hp (142 kW) at
/// 3400 rpm and 520 N.m at 1800 rpm. The last point is the governor's cut-out, 200 rpm above
/// the rated speed, as a diesel's is.
const CURVE: [(f64, f64); 8] = [
    (700.0, 300.0),
    (1000.0, 420.0),
    (1400.0, 495.0),
    (1800.0, 520.0),
    (2200.0, 512.0),
    (2600.0, 495.0),
    (3000.0, 450.0),
    (3400.0, 398.0),
];
const LIMITER_RPM: f64 = 3600.0;
const LIMITER_TORQUE_NM: f64 = 330.0;
/// The four forward gears of a four-speed automatic of a heavier car: 4.08, 2.59, 1.59 and
/// the direct gear, as the makers of four-speed automatics list them for heavy vehicles.
const RATIOS: [f64; 4] = [4.08, 2.59, 1.59, 1.0];
/// The clutch's capacity, newton-metres: above the engine's peak torque, as a converter's
/// lock-up clutch is.
const CLUTCH_NM: f64 = 900.0;
/// The axle ratio: a standard heavy-axle ratio, chosen so that direct gear turns the rated
/// power speed at 120 km/h on the 37-inch tyres (3400 rpm x 2 pi x 0.47 / 5.13 = 32.7 m/s).
const FINAL_DRIVE: f64 = 5.13;
/// A front wheel's brake torque at full brake, newton-metres: with a 0.6 bias it stops the
/// vehicle at 0.6 g, a heavy vehicle's service brake on dry asphalt.
const BRAKE_NM: f64 = 4500.0;
/// The lock of the steering wheels, degrees: a heavy 4x4's wheel cut.
const LOCK_DEG: f64 = 30.0;
/// The steering rate at a standstill, degrees per second: lock to lock in a second.
const STEER_DPS: f64 = 60.0;
/// Metres per second per kilometre per hour.
const MPS_PER_KMH: f64 = 1.0 / 3.6;

/// The test vehicle: the generic heavy 4x4 of the public numbers.
pub(crate) fn vehicle() -> Vehicle {
    let wheel = |x: f64, z: f64| Wheel {
        steer: z < 0.0,
        drive: true,
        radius_m: RADIUS_M,
        suspension_m: REST_M,
        spring_n_per_m: Some(SPRING_N_PER_M),
        bump_n_s_per_m: Some(BUMP_N_S_PER_M),
        rebound_n_s_per_m: Some(REBOUND_N_S_PER_M),
        travel_m: Some(TRAVEL_M),
        wheel_mass_kg: Some(WHEEL_KG),
        tyre_pressure_kpa: Some(300.0),
        tyre_width_m: Some(0.3),
        tyre_sidewall_m: Some(0.25),
        reference_load_n: Some(13_500.0),
        cornering_stiffness_n_per_rad: Some(175_000.0),
        ..Wheel::at([x, COM_M - 0.654, z])
    };
    let mut curve: Vec<TorquePoint> = CURVE
        .iter()
        .map(|&(rpm, torque_nm)| TorquePoint { rpm, torque_nm })
        .collect();
    curve.push(TorquePoint {
        rpm: LIMITER_RPM,
        torque_nm: LIMITER_TORQUE_NM,
    });
    Vehicle {
        wheels: vec![
            wheel(-TRACK_M / 2.0, -WHEELBASE_M / 2.0),
            wheel(TRACK_M / 2.0, -WHEELBASE_M / 2.0),
            wheel(-TRACK_M / 2.0, WHEELBASE_M / 2.0),
            wheel(TRACK_M / 2.0, WHEELBASE_M / 2.0),
        ],
        max_steer_deg: LOCK_DEG,
        rolling_resistance: ROLLING,
        drag: DRAG,
        steering: Some(Steering {
            rate_dps: STEER_DPS,
            half_rate_mps: gamecraft_world::limits::STEER_HALF_RATE_DEFAULT_MPS,
            inertia_kg_m2: gamecraft_world::limits::STEER_INERTIA_DEFAULT_KG_M2,
            damping_nm_s: gamecraft_world::limits::STEER_DAMPING_DEFAULT_NM_S,
        }),
        anti_roll: vec![
            gamecraft_world::AntiRollBar {
                wheels: [0, 1],
                n_per_m: 60_000.0,
            },
            gamecraft_world::AntiRollBar {
                wheels: [2, 3],
                n_per_m: 40_000.0,
            },
        ],
        drivetrain: Some(Drivetrain {
            engine: Engine {
                torque_curve: curve,
                inertia_kg_m2: Some(0.8),
                braking_nm: Some(90.0),
                ..Engine::default()
            },
            clutch: gamecraft_world::Clutch {
                torque_nm: Some(CLUTCH_NM),
            },
            gearbox: Gearbox {
                ratios: RATIOS.to_vec(),
                final_drive: Some(FINAL_DRIVE),
                ..Gearbox::default()
            },
            axles: Some(vec![
                Axle {
                    wheels: vec![0, 1],
                    differential: Differential::default(),
                },
                Axle {
                    wheels: vec![2, 3],
                    differential: Differential::default(),
                },
            ]),
            // A permanent four-wheel drive with a torque-sensing centre differential, as a
            // vehicle made for dirt slopes has: with an open centre the axle on the lighter
            // end spins and the other idles, which is why such vehicles get a lock.
            transfer: Some(Differential {
                kind: DifferentialKind::LimitedSlip,
                bias_ratio: Some(3.0),
                lockable: true,
            }),
        }),
        brakes: Some(Brakes {
            torque_nm: Some(BRAKE_NM),
            bias: Some(0.6),
            front_wheels: vec![0, 1],
            handbrake_wheels: vec![2, 3],
            handbrake_torque_nm: Some(5000.0),
            ..Brakes::default()
        }),
        ..Vehicle::default()
    }
}

/// The test vehicle's seats: a driver, a front passenger, two rear passengers and a gunner
/// on the roof, each with its door to its side, and the driver's and the gunner's eyes.
pub(crate) fn seats() -> Vec<gamecraft_world::Seat> {
    let seat = |id: &str, role: &str, x: f64, y: f64, z: f64, eye_y: f64| {
        let mut seat = gamecraft_world::Seat::at(
            id,
            [x, y - COM_M, z],
            [if x < 0.0 { -1.9 } else { 1.9 }, 0.0, z],
        );
        seat.role = role.to_owned();
        if eye_y.is_finite() {
            seat.eye = Some([x, eye_y - COM_M, z - 0.15]);
        }
        seat
    };
    vec![
        seat("driver", "driver", -0.5, 0.9, -0.9, 1.6),
        seat("front", "passenger", 0.5, 0.9, -0.9, f64::NAN),
        seat("rear_left", "passenger", -0.5, 0.95, 0.7, f64::NAN),
        seat("rear_right", "passenger", 0.5, 0.95, 0.7, f64::NAN),
        seat("gunner", "gunner", 0.0, 1.55, 0.2, 2.3),
    ]
}

/// Adds the test vehicle to `world` at `position`, pitched by `pitch_deg`, and returns it.
pub(crate) fn add_vehicle(world: &mut World, position: [f64; 3], pitch_deg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "4x4".into(),
            position,
            pitch_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [2.05, 1.4, 4.85],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG - 4.0 * WHEEL_KG)),
                Component::Vehicle(vehicle()),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A world with flat asphalt at height 0, 2 km square, and the test vehicle at its middle,
/// settled on its wheels.
fn sim() -> (Sim, EntityId) {
    sim_at(0.0, 0.0)
}

/// Names `material` in the world, as a material a vehicle may stand on (its surface, the
/// grip it leaves a tyre, is the engine's by name).
pub(crate) fn define_material(world: &mut World, material: &str) {
    world.materials.insert(
        material.to_owned(),
        gamecraft_world::Material {
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            spall: None,
            wear: None,
            effect: None,
        },
    );
}

/// The test vehicle set down on flat asphalt at `[0, ON_WHEELS_M + above, 0]`, its tyres on
/// the ground, and settled on its wheels: it sags onto its springs, and nothing more. (Until
/// 2026-12-10 it stood at `COM_M`, 0.82 m in the air: it fell, bottomed out and its chassis
/// struck the ground, which the library does not answer alike on both sides, so three seconds
/// on it still rolled and its tyres held a sideways wind-up; see
/// `a_4x4_settled_on_its_wheels_is_straight_and_its_steering_let_go_of_stays_so`.)
fn sim_at(above: f64, pitch_deg: f64) -> (Sim, EntityId) {
    let mut world = World::new("test", 7);
    // Eight kilometres square, so a run to the top speed stays on it.
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 8192.0,
        cell_m: 64.0,
        material: Some("asphalt".to_owned()),
        ..Default::default()
    });
    define_material(&mut world, "asphalt");
    let car = add_vehicle(&mut world, [0.0, ON_WHEELS_M + above, 0.0], pitch_deg);
    let mut sim = Sim::new(world).unwrap();
    sim.step(180);
    (sim, car)
}

fn drive(sim: &mut Sim, car: EntityId, input: VehicleInput) {
    sim.set_vehicle_input(car, input).unwrap();
}

fn launch(sim: &mut Sim, car: EntityId, speed_mps: f64) {
    sim.impulse_body(car, [0.0, 0.0, -MASS_KG * speed_mps], [0.0; 3], None)
        .unwrap();
}

fn speed(sim: &Sim, car: EntityId) -> f64 {
    sim.vehicle(car).unwrap().speed_mps
}

/// Where the vehicle stands, `[x, y, z]`.
fn at(sim: &Sim, car: EntityId) -> [f64; 3] {
    sim.rigid_body(car).unwrap().position
}

/// How far the vehicle leans to a side, degrees: 0 on the level.
fn roll_deg(sim: &Sim, car: EntityId) -> f64 {
    sim.rigid_body(car).unwrap().orientation.roll_deg.abs()
}

/// How far the vehicle noses up (positive) or down, degrees.
fn pitch_deg(sim: &Sim, car: EntityId) -> f64 {
    sim.rigid_body(car).unwrap().orientation.pitch_deg
}

/// Brings the vehicle to `speed_mps` along the flat under its own engine, as a driver
/// would, and lets it settle there for a second: no wheel is left spinning against the
/// road. The ticks it took.
fn accelerate(sim: &mut Sim, car: EntityId, speed_mps: f64) -> u32 {
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    let mut ticks = 0u32;
    while speed(sim, car) < speed_mps && ticks < 2400 {
        sim.step(1);
        ticks += 1;
    }
    assert!(ticks < 2400, "it never reached {speed_mps} m/s");
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 0.3,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(60);
    ticks
}

/// Holds `speed_mps` along the flat with the throttle alone: what a driver's foot does when
/// the vehicle is not faster than wanted.
fn hold(input: &VehicleInput, now: f64, target: f64) -> VehicleInput {
    VehicleInput {
        throttle: (0.4 * (target - now)).clamp(0.0, 1.0),
        ..*input
    }
}

#[test]
fn the_vehicle_stands_on_its_wheels_at_the_heights_its_numbers_say() {
    // At rest each spring carries a quarter of the weight and sags by load over rate: 13.5 kN
    // over 116 kN/m is 0.116 m, and the tyre squashes a few centimetres. Each mount then
    // stands the strut's length plus the tyre's over the ground, and the centre of mass
    // (the box's middle) 0.396 m above the mounts: 1.05 m, as designed.
    let (sim, car) = sim();
    let state = sim.vehicle(car).unwrap();
    let mut com_m = 0.0;
    for wheel in &state.wheels {
        let mount_m = wheel.suspension_m + RADIUS_M - wheel.tyre_deflection_m;
        com_m += (mount_m + 0.396) / 4.0;
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    assert!(state.wheels.iter().all(|wheel| wheel.contact), "{state:?}");
    assert!(
        (1.02..=1.08).contains(&com_m),
        "centre of mass at {com_m:.3} m"
    );
    for wheel in &state.wheels {
        assert!((0.09..=0.13).contains(&wheel.compression_m), "{wheel:?}");
        assert!(wheel.tyre_deflection_m < 0.06, "{wheel:?}");
        assert_eq!(wheel.surface.as_deref(), Some("asphalt"));
    }
    assert_eq!(state.steer_deg, 0.0);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// How far the vehicle stands beside its line on flat ground (x, metres), how far it is
/// rolled and how far it is turned, degrees.
fn off_line(sim: &Sim, car: EntityId) -> (f64, f64, f64) {
    let body = sim.rigid_body(car).unwrap();
    (
        body.position[0],
        body.orientation.roll_deg,
        wrap_deg_signed(body.orientation.yaw_deg),
    )
}

#[test]
fn a_4x4_settled_on_its_wheels_is_straight_and_its_steering_let_go_of_stays_so() {
    // What the steering tests take for granted, said once: the car `sim` settles is straight,
    // and a straight car with its steering let go of has no net self-aligning moment. Until
    // 2026-12-10 the car was dropped from `COM_M` instead of set down on its wheels: it
    // bottomed out, the box of its chassis struck the ground, and the library's contact with
    // the triangulated ground is not the same on both sides. Three seconds on the car still
    // rolled at 0.76 deg/s and stood 2.7 mm beside its line, its front tyres held -65 N and
    // +317 N of sideways wind-up, and from walking pace its released steering turned 0.2
    // degrees and stopped wherever the moment fell within the stiction: +0.006 or -0.018
    // degrees, by the order of the step's loops.
    let (mut sim, car) = sim();
    let mut wrong: Vec<String> = Vec::new();
    let (x, roll, yaw) = off_line(&sim, car);
    if x.abs() >= 1.0e-6 {
        wrong.push(format!("settled: {x} m beside its line"));
    }
    if roll.abs() >= 1.0e-4 {
        wrong.push(format!("settled: rolled {roll} deg"));
    }
    if yaw.abs() >= 1.0e-4 {
        wrong.push(format!("settled: turned {yaw} deg"));
    }
    let state = sim.vehicle(car).unwrap();
    for wheel in &state.wheels {
        if wheel.lateral_force_n.abs() >= 0.01 {
            wrong.push(format!(
                "settled: a tyre wound up sideways, {} N",
                wheel.lateral_force_n
            ));
        }
        if wheel.aligning_torque_nm.abs() >= 1.0e-3 {
            wrong.push(format!(
                "settled: {} newton-metres on a wheel's steering axis",
                wheel.aligning_torque_nm
            ));
        }
    }
    if state.steer_deg != 0.0 {
        wrong.push(format!("settled: {} deg of steering", state.steer_deg));
    }
    // Let go of (steer 0), from rest to 20 m/s under full throttle: not a bit of steering.
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    let mut ticks = 0u32;
    while speed(&sim, car) < 20.0 && ticks < 2400 {
        sim.step(1);
        ticks += 1;
        let steer = sim.vehicle(car).unwrap().steer_deg;
        if steer != 0.0 {
            wrong.push(format!(
                "tick {ticks}: the steering let go of turned to {steer} deg"
            ));
            break;
        }
    }
    if ticks >= 2400 {
        wrong.push("it never reached 20 m/s".to_owned());
    } else {
        let (x, _, _) = off_line(&sim, car);
        if x.abs() >= 1.0e-4 {
            wrong.push(format!("at 20 m/s: {x} m beside its line"));
        }
    }
    eprintln!(
        "20 m/s after {ticks} ticks, {} m beside its line",
        off_line(&sim, car).0
    );
    // And a second on a lighter pedal at 20 m/s.
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 0.3,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    for _ in 0..60 {
        sim.step(1);
        ticks += 1;
        let steer = sim.vehicle(car).unwrap().steer_deg;
        if steer != 0.0 {
            wrong.push(format!(
                "tick {ticks}: the steering let go of turned to {steer} deg"
            ));
            break;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn from_0_to_100_kmh_on_dry_asphalt() {
    // Oracle: 15 to 25 s, the sprint's brief for a 5.5 t 4x4 of 190 hp. The bound beneath
    // it: the kinetic energy of 5500 kg at 27.8 m/s is 2.1 MJ; at the engine's rated 142 kW
    // with nothing lost that is 15 s, and the engine gives its rated power only from its
    // peak-torque speed up, so a real run is longer than that.
    let (mut sim, car) = sim();
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let mut ticks = 0u32;
    let mut gears = Vec::new();
    while speed(&sim, car) < 100.0 * MPS_PER_KMH && ticks < 60 * 60 {
        sim.step(1);
        ticks += 1;
        let gear = sim.vehicle(car).unwrap().drivetrain.as_ref().unwrap().gear;
        if gears.last() != Some(&gear) {
            gears.push(gear);
        }
    }
    let seconds = f64::from(ticks) / 60.0;
    eprintln!("0-100 km/h in {seconds:.2} s through gears {gears:?}");
    assert_eq!(
        gears,
        vec![1, 2, 3, 4],
        "it shifts up through its four gears"
    );
    assert!(
        (15.0..=25.0).contains(&seconds),
        "0-100 km/h in {seconds:.2} s"
    );
    let state = sim.vehicle(car).unwrap();
    for wheel in &state.wheels {
        assert!(wheel.skid > 0.9, "no wheelspin on dry asphalt: {wheel:?}");
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn the_top_speed_is_the_governor_s_in_direct_gear() {
    // Oracle: 110 to 125 km/h. With the axle ratio above, direct gear reaches the governor's
    // 3600 rpm at 3600 / 60 x 2 pi x 0.47 / 5.13 = 34.6 m/s, 124.5 km/h, on the tyre's
    // rolling radius; the air and the tyres ask 110 kW there, under the engine's 125 kW, so
    // the governor, not the drag, ends the acceleration.
    let (mut sim, car) = sim();
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let mut top: f64 = 0.0;
    for _ in 0..100 * 60 {
        sim.step(1);
        top = top.max(speed(&sim, car));
    }
    let kmh = top * 3.6;
    let state = sim.vehicle(car).unwrap();
    let drivetrain = state.drivetrain.as_ref().unwrap();
    eprintln!(
        "top speed {kmh:.1} km/h in gear {} at {} rpm",
        drivetrain.gear, drivetrain.engine_rpm
    );
    assert_eq!(drivetrain.gear, 4, "in direct gear: {:?}", drivetrain);
    assert!((110.0..=125.0).contains(&kmh), "top speed {kmh:.1} km/h");
    assert!(
        drivetrain.engine_rpm >= LIMITER_RPM - 60.0,
        "at the governor: {}",
        drivetrain.engine_rpm
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn from_80_kmh_to_rest_on_the_service_brakes() {
    // Oracle: 30 to 45 m. A heavy vehicle's service brake stops it at about 0.6 g on dry
    // asphalt (the UN's regulation 13 asks 5.8 m/s^2 of a passenger car; a lorry's service
    // brake gives 0.5 to 0.6 g), and v^2 / (2 a) is 41 m at 0.6 g. The back pedal of the
    // keys is used, as the window sends it: a brake and a reverse throttle, which is the
    // brake while the vehicle still goes forward.
    let (mut sim, car) = sim();
    accelerate(&mut sim, car, 80.0 * MPS_PER_KMH);
    let start = at(&sim, car);
    let from = speed(&sim, car);
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: -1.0,
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let mut ticks = 0u32;
    let mut locked = 0u32;
    let mut brake_nm = Vec::new();
    while speed(&sim, car) > 0.2 && ticks < 600 {
        sim.step(1);
        ticks += 1;
        let state = sim.vehicle(car).unwrap();
        if state.speed_mps > 2.0 && state.wheels.iter().any(|wheel| wheel.skid < 0.5) {
            locked += 1;
        }
        if ticks == 6 {
            brake_nm = state
                .wheels
                .iter()
                .map(|wheel| wheel.brake_torque_nm)
                .collect();
        }
    }
    let stop = at(&sim, car);
    let (dx, dz) = (stop[0] - start[0], stop[2] - start[2]);
    let metres = (dx * dx + dz * dz).sqrt();
    let decel = from * from / (2.0 * metres) / 9.81;
    eprintln!(
        "from {from:.2} m/s to rest in {metres:.1} m at {decel:.2} g in {ticks} ticks, {locked} ticks with a sliding wheel, brake torques {brake_nm:?}"
    );
    for (given, expected) in brake_nm.iter().zip([
        BRAKE_NM,
        BRAKE_NM,
        BRAKE_NM * 0.4 / 0.6,
        BRAKE_NM * 0.4 / 0.6,
    ]) {
        assert!(
            (given - expected).abs() < 1.0e-6,
            "brake torques {brake_nm:?}"
        );
    }
    assert!((30.0..=45.0).contains(&metres), "stopped in {metres:.1} m");
    assert!(
        locked == 0,
        "the wheels keep rolling under the service brake"
    );
    assert!(
        pitch_deg(&sim, car).abs() < 6.0,
        "nose down by {} degrees",
        pitch_deg(&sim, car)
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn the_turning_circle_at_a_walking_pace() {
    // Oracle: 14 to 17 m, kerb to kerb: the circle of the outer front wheel. A wheelbase of
    // 3.3 m at a 30-degree lock turns the rear axle's middle on 3.3 / tan 30 = 5.7 m, and
    // the outer front wheel on sqrt((5.7 + 0.93)^2 + 3.3^2) = 7.4 m (Gillespie 1992,
    // chapter 6, the low-speed turn).
    let (mut sim, car) = sim();
    launch(&mut sim, car, 1.5);
    drive(
        &mut sim,
        car,
        VehicleInput {
            steer: 1.0,
            ..VehicleInput::ZERO
        },
    );
    // A second and a half for the wheels to reach the lock and the turn to settle, at a
    // pace the tyres hardly slip at.
    sim.step(90);
    let state = sim.vehicle(car).unwrap();
    let radius = state.speed_mps / deg_to_rad(state.yaw_rate_dps.abs().max(1.0e-9));
    let outer = {
        let sweep = radius + TRACK_M / 2.0;
        (sweep * sweep + WHEELBASE_M * WHEELBASE_M).sqrt()
    };
    eprintln!(
        "turning circle {:.1} m at {:.2} m/s and {:.0} deg/s, lock {:.1} deg",
        2.0 * outer,
        state.speed_mps,
        state.yaw_rate_dps,
        state.steer_deg
    );
    assert!(state.speed_mps > 0.8, "still walking: {}", state.speed_mps);
    assert!(
        (state.steer_deg - LOCK_DEG).abs() < 0.5,
        "{}",
        state.steer_deg
    );
    assert!(
        (14.0..=17.0).contains(&(2.0 * outer)),
        "circle {:.1}",
        2.0 * outer
    );
}

#[test]
fn a_lane_change_at_60_kmh_keeps_it_on_its_wheels() {
    // Oracle: no roll-over. The static stability factor of the track over twice the centre
    // of mass's height is 1.86 / 2.1 = 0.89, so the tyres give way (0.9 to 1 of the grip)
    // before the vehicle tips, as Gillespie (1992), chapter 6 asks of a car; a single lane
    // change asks a fraction of that. A lane change of 3.5 m in two seconds is a lateral
    // acceleration of about 2 m/s^2 (0.2 g): in the bicycle model the lock for it is the
    // lateral acceleration times the wheelbase over the speed squared, under a degree and
    // a half; the rate of the steering takes a tenth of a second to get there.
    let (mut sim, car) = sim();
    accelerate(&mut sim, car, 60.0 * MPS_PER_KMH);
    let start = at(&sim, car);
    let yaw_start = sim.world().entity(car).unwrap().rotation_y_deg;
    let mut input = VehicleInput::ZERO;
    let mut worst_roll = 0.0f64;
    let mut least_load = f64::MAX;
    let mut airborne = 0u32;
    for tick in 0..300 {
        // Right for a second, left for a second, straight for the rest: one lane to the
        // right.
        input.steer = match tick {
            0..=59 => -0.05,
            60..=119 => 0.05,
            _ => 0.0,
        };
        let now = speed(&sim, car);
        drive(&mut sim, car, hold(&input, now, 60.0 * MPS_PER_KMH));
        sim.step(1);
        let state = sim.vehicle(car).unwrap();
        worst_roll = worst_roll.max(roll_deg(&sim, car));
        for wheel in &state.wheels {
            least_load = least_load.min(wheel.force_n);
        }
        if state.wheels.iter().any(|wheel| !wheel.contact) {
            airborne += 1;
        }
    }
    let end = at(&sim, car);
    let yaw_end = sim.world().entity(car).unwrap().rotation_y_deg;
    // The heading comes round to where it started, to within the oracle's five degrees:
    // read the short way round, as a car that ended a degree to the right of north reads
    // 359, not 359 degrees of a turn (it read 0 to 358.9 once the car began straight).
    let turned = wrap_deg_signed(yaw_end - yaw_start);
    let sideways = end[0] - start[0];
    eprintln!(
        "lane change: {sideways:.1} m sideways, heading {:.1} to {:.1}, worst roll \
         {worst_roll:.1} deg, least wheel load {least_load:.0} N, {airborne} ticks with a \
         wheel off the ground",
        yaw_start, yaw_end
    );
    assert!(
        sideways > 2.0 && sideways < 8.0,
        "one lane: {sideways:.1} m"
    );
    assert!(
        turned.abs() < 5.0,
        "going the same way at the end: {yaw_start} {yaw_end}"
    );
    assert!(worst_roll < 6.0, "rolled {worst_roll:.1} degrees");
    assert!(
        least_load > 1000.0,
        "no wheel near leaving the road: {least_load}"
    );
    assert!(
        airborne == 0,
        "{airborne} ticks with a wheel off the ground"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn it_climbs_a_20_degree_dirt_slope() {
    // Oracle: it climbs. A 20-degree slope pulls 5500 x 9.81 x sin 20 = 18.5 kN along it,
    // and the dirt's rolling resistance (the engine's firm `gravel` surface, 0.025) another
    // 1.3 kN; the surface holds 0.6 of the grip, 30 kN. From rest the engine pulls its peak,
    // 520 N.m at 1800 rpm, and first gear puts that at the wheels as 520 x 4.08 x 5.13 /
    // 0.47 = 23.1 kN, above the slope's pull: a 4x4's first gear is chosen for a
    // gradeability of at least 35 percent (Wong, *Theory of Ground Vehicles*, 2008, chapter
    // 1), and tan 20 is 36.
    // The start is a driver's on a hill: foot on the brake while the engine comes against
    // the clutch, then let go.
    let mut world = World::new("test", 7);
    // Ground everywhere under the slope too, so nothing that leaves it falls off the world.
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 8192.0,
        cell_m: 64.0,
        ..Default::default()
    });
    define_material(&mut world, "gravel");
    let slope = 20.0;
    let angle = deg_to_rad(slope);
    // Up the slope is towards -z: the slope rises as z falls. Its box stands whole above
    // the ground, so only its own surface is under the wheels.
    let up = [0.0, angle.psin(), -angle.pcos()];
    let over = [0.0, angle.pcos(), angle.psin()];
    let centre = [0.0, 60.0, 200.0];
    world
        .add_entity(EntityDraft {
            name: "Slope".into(),
            position: centre,
            pitch_deg: slope,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [12.0, 0.4, 240.0],
                    ..Shape::default()
                }),
                Component::Material(MadeOf {
                    material: "gravel".to_owned(),
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    // Sixty metres down from the middle (56 m above the slope's low end), the centre of
    // mass just over its surface, on the line down the middle.
    let reach = 0.2 + COM_M + 0.1;
    let start_at = [
        centre[0],
        centre[1] - 60.0 * up[1] + reach * over[1],
        centre[2] - 60.0 * up[2] + reach * over[2],
    ];
    let car = add_vehicle(&mut world, start_at, slope);
    let mut sim = Sim::new(world).unwrap();
    // Parked on the brake from the first tick, so it does not roll while it settles.
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(180);
    let before = at(&sim, car);
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    );
    sim.step(60);
    let held = at(&sim, car);
    let (dy, dz) = (held[1] - before[1], held[2] - before[2]);
    let crept = (dy * dy + dz * dz).sqrt();
    assert!(
        crept < 0.5,
        "the brake holds it on the slope: {before:?} {held:?}"
    );
    // The driver locks the centre differential for the slope, as such a vehicle's handbook
    // says: open to a bias, the lighter front axle spins on the gravel and the rear idles.
    drive(
        &mut sim,
        car,
        VehicleInput {
            diff_lock: true,
            ..VehicleInput::ZERO
        },
    );
    sim.step(1);
    assert!(
        sim.vehicle(car)
            .unwrap()
            .drivetrain
            .as_ref()
            .unwrap()
            .locked[2],
        "the centre differential is locked"
    );
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    );
    let mut metres = 0.0f64;
    for _ in 0..30 * 60 {
        sim.step(1);
        let now = at(&sim, car);
        metres = metres.max((now[1] - before[1]) * up[1] + (now[2] - before[2]) * up[2]);
    }
    let state = sim.vehicle(car).unwrap();
    eprintln!(
        "climbed {metres:.1} m up the slope in 30 s, now at {:.2} m/s, gear {}, {:.0} rpm, \
         surface {:?}, pitch {:.1} deg",
        state.speed_mps,
        state.drivetrain.as_ref().unwrap().gear,
        state.drivetrain.as_ref().unwrap().engine_rpm,
        state.wheels[0].surface,
        pitch_deg(&sim, car)
    );
    assert!(metres > 10.0, "climbed {metres:.1} m in 30 s");
    assert!(
        pitch_deg(&sim, car) > 19.0,
        "still on the slope, not rolled"
    );
    assert!(
        roll_deg(&sim, car) < 3.0,
        "straight up: {}",
        roll_deg(&sim, car)
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn the_back_pedal_brakes_then_reverses_once_stopped() {
    // The rule of the window's keys: the back pedal is sent as a brake and a reverse
    // throttle together. From 60 km/h the brake holds and the engine gives nothing; once the
    // vehicle is all but stopped (0.5 m/s) the throttle has its way and the brake lets go.
    // A reverse throttle alone is the engine's drag, as before.
    let (mut sim, car) = sim();
    accelerate(&mut sim, car, 60.0 * MPS_PER_KMH);
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: -1.0,
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    );
    sim.step(30);
    let state = sim.vehicle(car).unwrap();
    assert!(state.speed_mps < 14.5, "it slows: {}", state.speed_mps);
    for wheel in &state.wheels {
        assert!(wheel.brake_torque_nm > 0.0, "the brakes are on: {wheel:?}");
        assert!(
            wheel.drive_torque_nm < 100.0,
            "the engine gives less than a hundredth of its full push forward: {wheel:?}"
        );
    }
    let mut ticks = 0u32;
    while speed(&sim, car) > -1.0 && ticks < 300 {
        sim.step(1);
        ticks += 1;
    }
    let state = sim.vehicle(car).unwrap();
    eprintln!(
        "stopped and reversed to {:.2} m/s in gear {} after {:.1} s",
        state.speed_mps,
        state.drivetrain.as_ref().unwrap().gear,
        f64::from(ticks) / 60.0
    );
    assert!(
        state.speed_mps < -1.0,
        "going backwards: {}",
        state.speed_mps
    );
    assert_eq!(state.drivetrain.as_ref().unwrap().gear, -1);
    sim.step(60);
    // The forward pedal while it backs is the brake in its turn, then forward again.
    drive(
        &mut sim,
        car,
        VehicleInput {
            throttle: 1.0,
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    );
    sim.step(20);
    let state = sim.vehicle(car).unwrap();
    assert!(
        state.speed_mps < -0.2,
        "still backing under the brake: {}",
        state.speed_mps
    );
    assert!(
        state.wheels.iter().all(|wheel| wheel.brake_torque_nm > 0.0),
        "{state:?}"
    );
}

/// The test vehicle on flat asphalt, set down on its wheels as `sim` does and settled on them,
/// its steering block changed by `steering`.
fn sim_steering(steering: impl FnOnce(&mut Steering)) -> (Sim, EntityId) {
    let mut world = World::new("test", 7);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 8192.0,
        cell_m: 64.0,
        material: Some("asphalt".to_owned()),
        ..Default::default()
    });
    define_material(&mut world, "asphalt");
    let mut vehicle = vehicle();
    steering(vehicle.steering.as_mut().unwrap());
    let car = world
        .add_entity(EntityDraft {
            name: "4x4".into(),
            position: [0.0, ON_WHEELS_M, 0.0],
            pitch_deg: 0.0,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [2.05, 1.4, 4.85],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG - 4.0 * WHEEL_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(180);
    (sim, car)
}

#[test]
fn the_steering_wheels_turn_at_their_rate_and_fall_with_speed() {
    // With a `steering` block the wheels take the lock in a second from the centre, and as
    // long to cross to the other lock; let go at a standstill they stay where they are, for
    // all the world that a tyre which does not roll gives no moment. At twice the
    // half-rate speed (20 m/s) the rate is a fifth: 6 degrees in half a second, and the lock
    // in two and a half.
    fn steer(sim: &mut Sim, car: EntityId, share: f64) {
        drive(
            sim,
            car,
            VehicleInput {
                steer: share,
                ..VehicleInput::ZERO
            },
        );
    }
    {
        let (mut sim, car) = sim();
        steer(&mut sim, car, 1.0);
        sim.step(15);
        let quarter = sim.vehicle(car).unwrap().steer_deg;
        sim.step(15);
        let half = sim.vehicle(car).unwrap().steer_deg;
        eprintln!("after a quarter of a second {quarter:.1} deg, after half {half:.1} deg");
        assert!((quarter - LOCK_DEG / 2.0).abs() < 0.6, "{quarter}");
        assert!((half - LOCK_DEG).abs() < 0.6, "{half}");
        steer(&mut sim, car, -1.0);
        sim.step(60);
        let across = sim.vehicle(car).unwrap().steer_deg;
        assert!(
            (across + LOCK_DEG).abs() < 0.6,
            "lock to lock in a second: {across}"
        );
        steer(&mut sim, car, 0.0);
        sim.step(30);
        let back = sim.vehicle(car).unwrap().steer_deg;
        assert!(
            (back + LOCK_DEG).abs() < 0.6,
            "let go at a standstill, the steering stays: {back}"
        );
    }
    // From rest, straight, with the steering let go of: it stays straight.
    let (mut sim, car) = sim();
    accelerate(&mut sim, car, 20.0);
    let straight = sim.vehicle(car).unwrap().steer_deg;
    assert!(
        straight.abs() < 0.01,
        "rolling straight with the steering let go of: {straight}"
    );
    steer(&mut sim, car, 1.0);
    sim.step(30);
    let fast = sim.vehicle(car).unwrap().steer_deg;
    sim.step(120);
    let still = sim.vehicle(car).unwrap().steer_deg;
    eprintln!("at 20 m/s: {fast:.1} deg in half a second, {still:.1} deg in 2.5 s");
    // A fifth of 60 deg/s is 12: 6 degrees in half a second, 30 in 2.5.
    assert!((fast - 6.0).abs() < 1.0, "{fast}");
    assert!(still > LOCK_DEG - 0.6, "{still}");
}

#[test]
fn a_steering_let_go_at_speed_comes_back_by_its_tyres_and_stand() {
    // 8 m/s, half a lock held until the vehicle turns, then let go. The moment of the
    // tyres' trail brings the wheels back towards straight as it rolls. It falls with the
    // slip angle at the front, and that falls with the steering, so the return eases off:
    // home, within two degrees, after a second and a half, without weaving past the centre
    // on this damping; and there it stands.
    let (mut sim, car) = sim_steering(|_| {});
    accelerate(&mut sim, car, 8.0);
    drive(
        &mut sim,
        car,
        VehicleInput {
            steer: 0.5,
            ..VehicleInput::ZERO
        },
    );
    sim.step(30);
    let held = sim.vehicle(car).unwrap().steer_deg;
    assert!((held - 15.0).abs() < 0.6, "half the lock: {held}");
    let state = sim.vehicle(car).unwrap();
    let moment = |state: &gamecraft_sim::physics::VehicleState| {
        state.wheels[0].aligning_torque_nm + state.wheels[1].aligning_torque_nm
    };
    assert!(
        moment(&state) < -100.0,
        "the tyres turn the steering back: {} newton-metres",
        moment(&state)
    );
    drive(&mut sim, car, VehicleInput::ZERO);
    let (mut least, mut first) = (held, f64::NAN);
    let mut marks = Vec::new();
    for tick in 1..=90 {
        sim.step(1);
        let now = sim.vehicle(car).unwrap().steer_deg;
        if tick == 1 {
            first = now;
        }
        least = least.min(now);
        if tick % 15 == 0 {
            marks.push(format!("{now:.2}"));
        }
    }
    eprintln!("let go at 8 m/s from {held} deg: {marks:?}");
    assert!(
        first < held - 0.1,
        "it starts back at once: {first} from {held}"
    );
    let home = sim.vehicle(car).unwrap().steer_deg;
    assert!(
        home.abs() < 2.0,
        "home within a second and a half: {home} ({marks:?})"
    );
    assert!(
        least > -0.5,
        "no weave past the centre on this damping: {least}"
    );
    // And there it stands: two seconds on it is still within two degrees of the centre.
    sim.step(120);
    let state = sim.vehicle(car).unwrap();
    assert!(state.steer_deg.abs() < 2.0, "{state:?}");
    assert!(state.speed_mps > 4.0, "{state:?}");
}

#[test]
fn a_steering_let_go_turns_back_at_the_moment_of_its_tyres_over_its_damping() {
    // The same, with the damping at 1000 N·m·s, five times the default: the inertia counts
    // for little, and the wheels turn back at the tyres' moment over the damping, tick by
    // tick, as long as they have more than a few degrees to go: within five degrees after
    // a second.
    let (mut sim, car) = sim_steering(|steering| steering.damping_nm_s = 1000.0);
    accelerate(&mut sim, car, 8.0);
    drive(
        &mut sim,
        car,
        VehicleInput {
            steer: 0.5,
            ..VehicleInput::ZERO
        },
    );
    sim.step(30);
    drive(&mut sim, car, VehicleInput::ZERO);
    let mut previous = sim.vehicle(car).unwrap().steer_deg;
    let mut checked = 0;
    for tick in 1..=60 {
        sim.step(1);
        let state = sim.vehicle(car).unwrap();
        let now = state.steer_deg;
        if (3.0..12.0).contains(&now) {
            let back_dps = (previous - now) * 60.0;
            let moment = state.wheels[0].aligning_torque_nm + state.wheels[1].aligning_torque_nm;
            let expected = -gamecraft_math::rad_to_deg(moment) / 1000.0;
            assert!(
                (back_dps - expected).abs() < 0.15 * expected,
                "tick {tick}: {back_dps} deg/s back against the moment over the damping, \
                 {expected} ({moment} newton-metres)"
            );
            checked += 1;
        }
        previous = now;
    }
    assert!(checked >= 10, "{checked} ticks on the way back");
    assert!(
        sim.vehicle(car).unwrap().steer_deg < 5.0,
        "back within five degrees after a second: {}",
        sim.vehicle(car).unwrap().steer_deg
    );
}

#[test]
fn the_pedals_of_the_keys_are_a_function_of_speed_alone() {
    // The rule in closed form: a brake and a reverse throttle at 1 m/s forward is the brake
    // alone; at 0.4 m/s it is the throttle alone; the forward way while it backs is the
    // same; a throttle asked alone is untouched, whatever the speed.
    let back_pedal = VehicleInput {
        throttle: -1.0,
        brake: 1.0,
        ..VehicleInput::ZERO
    };
    assert_eq!(
        gamecraft_sim::pedals(back_pedal, 1.0),
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        }
    );
    assert_eq!(
        gamecraft_sim::pedals(back_pedal, 0.4),
        VehicleInput {
            throttle: -1.0,
            ..VehicleInput::ZERO
        }
    );
    assert_eq!(
        gamecraft_sim::pedals(back_pedal, -2.0),
        VehicleInput {
            throttle: -1.0,
            ..VehicleInput::ZERO
        },
        "the brake lets the reverse throttle go on"
    );
    assert_eq!(
        gamecraft_sim::pedals(
            VehicleInput {
                throttle: 0.5,
                brake: 0.25,
                ..VehicleInput::ZERO
            },
            -2.0
        ),
        VehicleInput {
            brake: 0.25,
            ..VehicleInput::ZERO
        }
    );
    // A forward throttle with the brake is the brake alone, going forward, standing still or
    // backing: a car asked to drive and to brake from speed brakes (the engine seats test of
    // the commands found the opposite on 2026-12-08), and a brake held at a standstill holds.
    let forward_with_brake = VehicleInput {
        throttle: 0.5,
        brake: 0.25,
        ..VehicleInput::ZERO
    };
    for speed in [10.0, 0.3, 0.0, -0.3] {
        assert_eq!(
            gamecraft_sim::pedals(forward_with_brake, speed),
            VehicleInput {
                brake: 0.25,
                ..VehicleInput::ZERO
            },
            "at {speed} m/s"
        );
    }
    assert_eq!(
        gamecraft_sim::pedals(
            VehicleInput {
                throttle: -0.5,
                ..VehicleInput::ZERO
            },
            10.0
        ),
        VehicleInput {
            throttle: -0.5,
            ..VehicleInput::ZERO
        },
        "a reverse throttle alone is the engine's drag, as before"
    );
    assert_eq!(PEDAL_STOP_MPS, 0.5);
}

#[test]
fn two_runs_of_the_sprint_agree_to_the_bit() {
    let run = || {
        let (mut sim, car) = sim();
        launch(&mut sim, car, 5.0);
        drive(
            &mut sim,
            car,
            VehicleInput {
                throttle: 0.8,
                steer: 0.3,
                ..VehicleInput::ZERO
            },
        );
        sim.step(600);
        drive(
            &mut sim,
            car,
            VehicleInput {
                throttle: -1.0,
                steer: -0.6,
                handbrake: 0.5,
                ..VehicleInput::ZERO
            },
        );
        sim.step(600);
        (sim.state_hash(), at(&sim, car), speed(&sim, car))
    };
    assert_eq!(run(), run());
}

#[test]
fn a_seated_character_changes_seats_on_the_button_once_a_press() {
    // `seat_next` moves the seated character to the next free seat round the list, `seat_previous`
    // to the one before; held, the button does nothing more until it is let go and pressed
    // again. A character on foot is refused by name.
    let mut world = World::new("test", 7);
    let mut component = vehicle();
    component.seats = seats();
    let car = world
        .add_entity(EntityDraft {
            name: "4x4".into(),
            position: [0.0, COM_M, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [2.05, 1.4, 4.85],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG - 4.0 * WHEEL_KG)),
                Component::Vehicle(component),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let driver = common::add_character(&mut world, [-2.2, 0.0, -0.9]);
    let rider = common::add_character(&mut world, [2.2, 0.0, -0.9]);
    let walker = common::add_character(&mut world, [6.0, 0.0, 6.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(180);
    assert_eq!(sim.enter(driver, car, Some("driver")).unwrap(), 0);
    assert_eq!(
        sim.enter(rider, car, None).unwrap(),
        1,
        "the nearest free seat"
    );
    let seated =
        |sim: &Sim, who: EntityId| sim.seat_of(sim.seated(who).unwrap()).unwrap().1.id.clone();
    sim.set_input(
        driver,
        Input {
            seat_next: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(seated(&sim, driver), "rear_left");
    sim.step(30);
    assert_eq!(
        seated(&sim, driver),
        "rear_left",
        "held on, the button moves it no further"
    );
    sim.set_input(driver, Input::default()).unwrap();
    sim.step(1);
    sim.set_input(
        driver,
        Input {
            seat_previous: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(
        seated(&sim, driver),
        "driver",
        "and back on the other button"
    );
    assert_eq!(
        seated(&sim, rider),
        "front",
        "the other rider is where it was"
    );
    let refused = sim.set_input(
        walker,
        Input {
            seat_next: true,
            ..Input::default()
        },
    );
    let why = refused.unwrap_err().to_string();
    assert!(
        why.contains("seat_next") && why.contains("sits in no seat"),
        "{why}"
    );
}

#[test]
fn the_handbrake_holds_the_rear_wheels_and_the_vehicle_stops_in_a_line() {
    let (mut sim, car) = sim();
    accelerate(&mut sim, car, 10.0);
    let before = at(&sim, car);
    drive(
        &mut sim,
        car,
        VehicleInput {
            handbrake: 1.0,
            ..VehicleInput::ZERO
        },
    );
    sim.step(2);
    let state = sim.vehicle(car).unwrap();
    assert_eq!(state.wheels[0].brake_torque_nm, 0.0);
    assert_eq!(state.wheels[2].brake_torque_nm, 5000.0);
    let mut ticks = 0u32;
    while speed(&sim, car) > 0.2 && ticks < 1200 {
        sim.step(1);
        ticks += 1;
    }
    let after = at(&sim, car);
    assert!(
        (after[0] - before[0]).abs() < 0.3,
        "straight: {:?} {:?}",
        before,
        after
    );
    assert!(
        ticks > 120,
        "the handbrake alone is a parking brake: {ticks}"
    );
}
