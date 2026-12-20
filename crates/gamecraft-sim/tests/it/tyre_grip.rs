//! The tyre's grip from its slip (`docs/design/vehicle-dynamics.md`, step 2): a parked car
//! holds to the bit on the flat, and on a hill until its brakes are let go; a car in a
//! steady turn balances its cornering force with its slip angles, as the bicycle model
//! gives; locked brakes slide to a stop in the distance the curve's friction predicts, and
//! the default brakes stop short of locking; an engine that overruns its tyres reads as
//! wheelspin; and two runs of it agree, to the bit. The grip per surface: on ice the same
//! locked stop is about eight times longer and a spun wheel reads a slip ratio near one, and
//! rain takes a share of the road's grip.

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
use gamecraft_sim::{Sim, VehicleInput};
use gamecraft_world::Material;
use gamecraft_world::limits::{VEHICLE_MAX_STEER_DEFAULT_DEG, WHEEL_MASS_DEFAULT_KG};
use gamecraft_world::{Body, Component, EntityDraft, EntityId, Shape, ShapeKind, Vehicle, Wheel};

const MASS_KG: f64 = 1200.0;
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const WHEELBASE_M: f64 = 2.6;
/// A hill of a box, ten percent: pitched by this many degrees.
const HILL_DEG: f64 = 5.71;
/// The default car's brakes, newtons over its four wheels.
const DEFAULT_BRAKE_N: f64 = 10_000.0;

/// The car of `vehicles.rs`, as an entity: the box with a body of `MASS_KG` and a vehicle
/// whose steering wheels are in front (the entity's -z, its facing) and whose driven
/// wheels are behind.
fn car(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    pitch_deg: f64,
    brake_force_n: f64,
) -> EntityId {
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
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position,
            pitch_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    brake_force_n,
                    ..Vehicle::on(vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)])
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A car on flat ground, and a simulation of it, started.
fn sim_of(brake_force_n: f64) -> (Sim, EntityId) {
    let mut world = common::flat_world(0.0);
    let car = car(
        &mut world,
        [0.0, REST_M + RADIUS_M, 100.0],
        0.0,
        brake_force_n,
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, car)
}

/// The state hash of the physics, as a replay is checked with.
fn hash(sim: &Sim) -> u64 {
    let mut hasher = StateHasher::new();
    sim.physics().write_state(&mut hasher);
    hasher.finish()
}

/// Gives the car `speed_mps` along its facing at once: an impulse at its centre of mass.
fn launch(sim: &mut Sim, car: EntityId, speed_mps: f64) {
    sim.impulse_body(car, [0.0, 0.0, -MASS_KG * speed_mps], [0.0; 3], None)
        .unwrap();
}

/// The input of a car that neither accelerates nor brakes, steered by `steer`.
fn coasting(steer: f64) -> VehicleInput {
    VehicleInput {
        steer,
        ..VehicleInput::ZERO
    }
}

#[test]
fn a_parked_car_holds_to_the_bit_with_its_brakes_on_and_without_them() {
    // On the flat a car at rest on its tyres is the same car after ten more seconds,
    // whether its brakes are on or off: the tyres hold it from their slip, and the
    // round-off of a tick is not a slip.
    for brake in [0.0, 1.0] {
        let (mut sim, car) = sim_of(DEFAULT_BRAKE_N);
        sim.set_vehicle_input(
            car,
            VehicleInput {
                brake,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
        sim.step(120);
        let before = hash(&sim);
        let state = sim.vehicle(car).unwrap();
        assert!(state.speed_mps.abs() < 1.0e-3, "{state:?}");
        for wheel in &state.wheels {
            assert_eq!(wheel.skid, 1.0, "{wheel:?}");
            assert!(wheel.slip_ratio.abs() < 1.0e-6, "{wheel:?}");
            assert!(wheel.slip_angle.abs() < 1.0e-6, "{wheel:?}");
            assert!(wheel.lateral_force_n.abs() < 0.1, "{wheel:?}");
        }
        sim.step(600);
        assert_eq!(hash(&sim), before, "brake {brake}");
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
}

#[test]
fn a_car_parked_on_a_hill_holds_until_its_brakes_are_let_go() {
    // A hill of ten percent: its pull along the slope is 1160 N on this car. With the
    // brakes on the tyres hold it from the slip they store: after settling it stays where
    // it is to within a micrometre for five seconds (on the flat the rest hold keeps it to
    // the bit; on a slope the hold catches it on most ticks, not all, and it creeps by
    // hundredths of a micrometre a second). Let go, it rolls down the hill, gripping.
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
                color: [0.4, 0.3, 0.2],
                visible: true,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let up = [0.0, half.pcos(), -half.psin()];
    let base = [0.0, 0.2, 0.0];
    let at = [
        base[0] + up[0] * (REST_M + RADIUS_M + 0.3),
        base[1] + up[1] * (REST_M + RADIUS_M + 0.3),
        100.0 + base[2] + up[2] * (REST_M + RADIUS_M + 0.3),
    ];
    let car = car(&mut world, at, HILL_DEG, DEFAULT_BRAKE_N);
    let mut sim = Sim::new(world).unwrap();
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    // Six seconds for the spring of the stored slip to settle in (a light damping: a
    // thirteenth of critical), then five more in which it stays where it is.
    sim.step(360);
    let settled = common::pos(&sim, car);
    assert!(
        (settled[2] - at[2]).abs() < 0.5,
        "crept to {settled:?} from {at:?}"
    );
    sim.step(300);
    let now = common::pos(&sim, car);
    let wandered = (0..3)
        .map(|axis| (now[axis] - settled[axis]).abs())
        .fold(0.0, f64::max);
    assert!(wandered < 1.0e-6, "{settled:?} {now:?}");
    let state = sim.vehicle(car).unwrap();
    assert!(state.wheels.iter().all(|wheel| wheel.contact), "{state:?}");
    assert!(state.speed_mps.abs() < 1.0e-3, "{state:?}");
    for wheel in &state.wheels {
        assert_eq!(wheel.skid, 1.0, "{wheel:?}");
        assert!(wheel.spin_rad_s == 0.0, "{wheel:?}");
    }
    // Let go: it rolls down, and keeps its grip while it does.
    sim.set_vehicle_input(car, VehicleInput::ZERO).unwrap();
    for _ in 0..180 {
        sim.step(1);
    }
    let rolled = common::pos(&sim, car);
    let down = rolled[2] - settled[2];
    let drop = settled[1] - rolled[1];
    assert!(down > 2.0 && drop > 0.2, "{settled:?} {rolled:?}");
    assert!(
        (drop / down - 0.1).abs() < 0.02,
        "grade {} for {down}",
        drop / down
    );
    assert!(rolled[0].abs() < 0.3, "drifted sideways: {rolled:?}");
    let state = sim.vehicle(car).unwrap();
    assert!(state.speed_mps < -1.8, "it backs down the hill: {state:?}");
    for wheel in &state.wheels {
        assert!(wheel.contact && wheel.skid > 0.9, "{wheel:?}");
        assert!(wheel.slip_ratio.abs() < 0.05, "{wheel:?}");
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_car_in_a_steady_turn_balances_its_cornering_force_with_its_slip_angles() {
    // Coast at 8 m/s with the steering wheels at a small angle: after two seconds the
    // turn is steady: its path bends at the same rate for its speed in one second as in
    // the next. What bends it is the sum of its tyres' sideways forces, `m v (turning
    // rate)`, to five percent; the tyres slip toward the outside of the turn by the angles
    // the bicycle model gives; and every tyre holds.
    let (mut sim, car) = sim_of(DEFAULT_BRAKE_N);
    launch(&mut sim, car, 8.0);
    sim.set_vehicle_input(car, coasting(0.08)).unwrap();
    sim.step(120);
    // One second's means, twice: speed, turning rate, the sum of the sideways forces, and
    // the slip angles of a front and a rear tyre.
    let mut windows = [[0.0; 5]; 2];
    for window in &mut windows {
        for _ in 0..60 {
            sim.step(1);
            let state = sim.vehicle(car).unwrap();
            let side: f64 = state.wheels.iter().map(|wheel| wheel.lateral_force_n).sum();
            *window = [
                window[0] + state.speed_mps,
                window[1] + state.yaw_rate_dps,
                window[2] + side,
                window[3] + state.wheels[0].slip_angle,
                window[4] + state.wheels[2].slip_angle,
            ];
        }
    }
    let [before, after] = windows.map(|window| window.map(|sum| sum / 60.0));
    let [v, yaw, side, front, rear] = after;
    assert!(yaw > 0.2 && yaw < 20.0, "yaw {yaw}");
    assert!(v > 6.5 && v < 8.5, "{v}");
    // Steady: the same turn in both seconds, for the speed it has.
    assert!(
        ((before[1] / before[0]) / (yaw / v) - 1.0).abs() < 0.03,
        "{before:?} {after:?}"
    );
    let bends = MASS_KG * v * yaw.to_radians();
    assert!((side / bends - 1.0).abs() < 0.05, "{side} against {bends}");
    assert!(
        side > 0.0 && front < 0.0 && rear < 0.0,
        "{side} {front} {rear}"
    );
    // The bicycle model's geometry: the steering angle is the wheelbase over the radius
    // plus the front tyres' slip angle less the rear's. This car has as much grip behind
    // as in front, so both slip about as much.
    let steered = 0.08 * VEHICLE_MAX_STEER_DEFAULT_DEG.to_radians();
    let radius = v / yaw.to_radians();
    let by_geometry = WHEELBASE_M / radius + front.abs() - rear.abs();
    assert!(
        (by_geometry / steered - 1.0).abs() < 0.1,
        "{by_geometry} against {steered} (radius {radius})"
    );
    assert!(
        front.abs() > rear.abs() * 0.7 && front.abs() < rear.abs() * 1.4,
        "{front} {rear}"
    );
    assert!(front.abs() > 0.002 && front.abs() < 0.1, "{front}");
    let state = sim.vehicle(car).unwrap();
    for wheel in &state.wheels {
        assert!(wheel.skid > 0.9, "{wheel:?}");
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn locked_brakes_slide_in_a_straight_line_to_the_distance_the_curve_gives() {
    // Brakes of 40 kN are three times what locks a wheel on this car: at 20 m/s they lock
    // within a quarter of a second and the tyres slide, each at a slip ratio of -1, giving
    // what its curve gives there, 0.63 of its peak. The car stops in the distance
    // `v^2 m / (2 F)` for that force, to five percent, along its own line.
    let (mut sim, car) = sim_of(40_000.0);
    launch(&mut sim, car, 20.0);
    sim.step(30);
    let v0 = sim.vehicle(car).unwrap().speed_mps;
    let start = common::pos(&sim, car);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    let mut force = 0.0;
    let mut ticks = 0;
    let mut sliding = 0;
    while sim.vehicle(car).unwrap().speed_mps > 0.5 && ticks < 300 {
        sim.step(1);
        ticks += 1;
        let state = sim.vehicle(car).unwrap();
        let along: f64 = state
            .wheels
            .iter()
            .map(|wheel| wheel.longitudinal_force_n)
            .sum();
        if state.speed_mps > 1.5 && ticks > 20 {
            force += along;
            sliding += 1;
            for wheel in &state.wheels {
                let brief = format!(
                    "t {ticks} kappa {} skid {} spin {} Fx {}",
                    wheel.slip_ratio, wheel.skid, wheel.spin_rad_s, wheel.longitudinal_force_n
                );
                assert!(wheel.slip_ratio < -0.9, "{brief}");
                assert!((wheel.skid - 0.63).abs() < 0.02, "{brief}");
                assert!(wheel.lateral_force_n.abs() < 20.0, "{brief}");
            }
        }
    }
    force /= f64::from(sliding.max(1));
    let stop = common::pos(&sim, car);
    let slid = (start[2] - stop[2]).abs();
    assert!(stop[0].abs() < 0.05, "{stop:?}");
    // The friction the sliding tyres give is 0.63 of their peak, and their peak is about
    // the friction over the weight on them, the car's and its wheels'.
    let weight = (MASS_KG + 4.0 * WHEEL_MASS_DEFAULT_KG) * 9.81;
    let mu_slide = -force / weight;
    assert!(mu_slide > 0.60 && mu_slide < 0.66, "{mu_slide}");
    let predicted = v0 * v0 * MASS_KG / (2.0 * -force);
    assert!(
        (slid / predicted - 1.0).abs() < 0.05,
        "{slid} against {predicted} (mu {mu_slide})"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn the_default_brakes_keep_the_front_wheels_turning_and_stop_the_car_near_their_force() {
    // The default brakes, 10 kN over four wheels, ask each tyre for 2500 N. Under braking
    // the car pitches forward: the front tyres, heavy, have the peak for it and take what
    // is asked with a slip ratio in the adhesion range, never locking; the rear tyres,
    // light, have a peak below it and slide at that. The car stops straight, in a longer
    // distance than a brake of that force would give with tyres that held it all: a third
    // longer, since a locked tyre slides at 0.63 of its peak. (Brakes sized and
    // proportioned for these tyres are a decision still open.)
    let (mut sim, car) = sim_of(DEFAULT_BRAKE_N);
    launch(&mut sim, car, 20.0);
    // A second and a half for the wheels to roll with the car (a launch moves the body,
    // not the wheels' spin).
    sim.step(90);
    let v0 = sim.vehicle(car).unwrap().speed_mps;
    let braked_from = common::pos(&sim, car);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    let mut ticks = 0;
    while sim.vehicle(car).unwrap().speed_mps > 0.5 && ticks < 300 {
        sim.step(1);
        ticks += 1;
        if ticks > 20 && sim.vehicle(car).unwrap().speed_mps > 1.5 {
            let state = sim.vehicle(car).unwrap();
            for (index, wheel) in state.wheels.iter().enumerate() {
                let brief = format!(
                    "t {ticks} wheel {index} kappa {} skid {} spin {} Fx {} load {}",
                    wheel.slip_ratio,
                    wheel.skid,
                    wheel.spin_rad_s,
                    wheel.longitudinal_force_n,
                    wheel.force_n
                );
                assert!(wheel.lateral_force_n.abs() < 20.0, "{brief}");
                if index < 2 {
                    assert!(wheel.spin_rad_s > 0.5, "{brief}");
                    assert!(
                        wheel.slip_ratio > -0.1 && wheel.slip_ratio < -0.01,
                        "{brief}"
                    );
                    assert!(wheel.skid > 0.9, "{brief}");
                }
            }
        }
    }
    let stop = common::pos(&sim, car);
    assert!(stop[0].abs() < 0.05, "{stop:?}");
    let slid = (braked_from[2] - stop[2]).abs();
    let predicted = v0 * v0 * MASS_KG / (2.0 * DEFAULT_BRAKE_N);
    assert!(
        slid > predicted && slid < 1.45 * predicted,
        "{slid} against {predicted}"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn an_engine_that_overruns_its_tyres_reads_as_wheelspin_and_two_runs_agree() {
    // Full throttle from a standstill: the driven wheels turn faster than they travel and
    // their tyres read a slip ratio in the adhesion range, giving most of what the engine
    // asks; the free wheels in front read no slip. Two runs of it agree, to the bit.
    let run = || {
        let (mut sim, car) = sim_of(DEFAULT_BRAKE_N);
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
        let mut least = f64::MAX;
        let mut most = 0.0f64;
        for tick in 1..=60 {
            sim.step(1);
            let state = sim.vehicle(car).unwrap();
            for wheel in &state.wheels[2..] {
                let brief = format!(
                    "t {tick} u {} kappa {} skid {} spin {} Fx {}",
                    state.speed_mps,
                    wheel.slip_ratio,
                    wheel.skid,
                    wheel.spin_rad_s,
                    wheel.longitudinal_force_n
                );
                // The wheels wind up in the first sixth of a second; from then each driven
                // tyre gives most of what the engine asks of it, and once the car rolls the
                // slip settles into the adhesion range.
                if tick > 10 {
                    assert!(wheel.longitudinal_force_n > 300.0, "{brief}");
                }
                if tick > 30 {
                    least = least.min(wheel.slip_ratio);
                    most = most.max(wheel.slip_ratio);
                    assert!(wheel.skid > 0.8, "{brief}");
                }
            }
            for wheel in &state.wheels[..2] {
                assert!(
                    wheel.slip_ratio.abs() < 0.02,
                    "t {tick} front kappa {} spin {} Fx {}",
                    wheel.slip_ratio,
                    wheel.spin_rad_s,
                    wheel.longitudinal_force_n
                );
            }
        }
        (hash(&sim), sim.vehicle(car).unwrap().speed_mps, least, most)
    };
    let (hash, speed, least, most) = run();
    assert!(least > 0.005 && most < 0.2, "{least} {most}");
    // The default engine, 5000 N, on the car and its wheels' spin: 3.8 m/s^2, less the
    // wind-up.
    assert!(speed > 3.0 && speed < 4.0, "{speed}");
    let again = run();
    assert_eq!(again, (hash, speed, least, most));
}

/// A flat world whose ground is made of `material`, which it defines.
fn world_of(material: &str) -> gamecraft_world::World {
    let mut world = common::flat_world(0.0);
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.material = Some(material.to_owned());
    }
    world.materials.insert(
        material.to_owned(),
        Material {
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
    world
}

/// The car on a flat world of `material`, launched to `speed_mps` with its wheels rolling,
/// then stopped on brakes of 40 kN, locked: how far it slid, and its wheels' readings while
/// they slid.
fn locked_stop(material: &str, rain: f64, speed_mps: f64) -> (f64, Option<String>, f64, f64) {
    let mut world = world_of(material);
    world.environment.rain = rain;
    // The rain wets the ground here; it does not pond: the water layer's own rain is all but
    // turned off, so a stop reads the wetness's share of the grip alone, whatever a long
    // stop's standing water would cost (since 2026-12-20 the rain also ponds where the ground
    // cannot take it: `runoff.rs` has the standing water's share).
    world.runoff = Some(gamecraft_world::Runoff {
        rain_m_per_s: Some(1.0e-12),
        ..gamecraft_world::Runoff::default()
    });
    let car = car(&mut world, [0.0, REST_M + RADIUS_M, 100.0], 0.0, 40_000.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    launch(&mut sim, car, speed_mps);
    sim.step(90);
    let start = common::pos(&sim, car);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    let (mut skid, mut read) = (0.0, 0);
    let mut ticks = 0;
    while sim.vehicle(car).unwrap().speed_mps > 0.3 && ticks < 6000 {
        sim.step(1);
        ticks += 1;
        let state = sim.vehicle(car).unwrap();
        if ticks > 12 && state.speed_mps > 1.0 {
            for wheel in &state.wheels {
                skid += wheel.skid;
                read += 1;
                assert_eq!(wheel.surface.as_deref(), Some(material));
                assert!(
                    wheel.slip_ratio < -0.9,
                    "t {ticks} kappa {}",
                    wheel.slip_ratio
                );
            }
        }
    }
    let stop = common::pos(&sim, car);
    let distance = (start[2] - stop[2]).abs();
    assert!(read > 8, "the wheels slid for {read} readings only");
    let grip = sim.vehicle(car).unwrap().wheels[0].grip;
    (
        distance,
        sim.vehicle(car).unwrap().wheels[0].surface.clone(),
        skid / read.max(1) as f64,
        grip,
    )
}

#[test]
fn on_ice_the_same_locked_stop_is_about_eight_times_longer_and_the_tyres_read_the_ice() {
    // Brakes of 40 kN lock the wheels on any surface, and a locked tyre slides at 0.63 of
    // its peak. Ice leaves a tyre a tenth of its grip, so at 5 m/s, where the air's drag is
    // a small part of what stops the car, the same stop is about eight times longer: the
    // research's table (Gillespie 1992; Wong 2008). Every wheel reads the ice and the share
    // of its grip it leaves, and slides as on asphalt, at 0.63 of the smaller peak.
    let (dry, dry_surface, dry_skid, dry_grip) = locked_stop("asphalt", 0.0, 5.0);
    let (ice, ice_surface, ice_skid, ice_grip) = locked_stop("ice", 0.0, 5.0);
    assert_eq!(dry_surface.as_deref(), Some("asphalt"));
    assert_eq!(ice_surface.as_deref(), Some("ice"));
    assert!((dry_grip - 1.0).abs() < 1e-12, "{dry_grip}");
    assert!((ice_grip - 0.1).abs() < 1e-12, "{ice_grip}");
    assert!(
        (dry_skid - 0.63).abs() < 0.02 && (ice_skid - 0.63).abs() < 0.02,
        "{dry_skid} {ice_skid}"
    );
    let times = ice / dry;
    assert!(
        (6.0..=10.0).contains(&times),
        "ice {ice} m against asphalt {dry} m: {times} times"
    );
}

#[test]
fn rain_takes_a_share_of_the_road_s_grip() {
    // Under full rain a surface keeps 0.7 of its grip, so the same locked stop is a seventh
    // longer again: 1 over 0.7 is 1.43.
    let (dry, _, _, dry_grip) = locked_stop("asphalt", 0.0, 5.0);
    let (wet, _, _, wet_grip) = locked_stop("asphalt", 1.0, 5.0);
    assert!((wet_grip - 0.7).abs() < 1e-12, "{wet_grip}");
    assert!((dry_grip - 1.0).abs() < 1e-12, "{dry_grip}");
    let times = wet / dry;
    assert!(
        (1.3..=1.6).contains(&times),
        "wet {wet} m against dry {dry} m: {times} times"
    );
    // A world's own entry replaces the engine's surface: this ice is grippier than asphalt.
    let mut world = world_of("ice");
    world
        .surfaces
        .insert("ice".into(), gamecraft_world::Surface::grip(1.2));
    let car = car(
        &mut world,
        [0.0, REST_M + RADIUS_M, 100.0],
        0.0,
        DEFAULT_BRAKE_N,
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let wheel = &sim.vehicle(car).unwrap().wheels[0];
    assert_eq!(wheel.surface.as_deref(), Some("ice"));
    assert!((wheel.grip - 1.2).abs() < 1e-12, "{}", wheel.grip);
}

#[test]
fn a_wheel_spun_on_ice_reports_a_slip_ratio_near_one_and_the_car_hardly_moves() {
    // Full throttle on ice: the engine's 4000 N is far over what the rear tyres' tenth of
    // their grip holds (about 600 N a tyre), so they spin, their rims running away from
    // the contact: a slip ratio near one, the 0.63 of the small peak given back. That is
    // 380 N for the car against 129 N of rolling resistance: in a second it has reached a
    // fifth of a metre per second, where on asphalt it does 3.6.
    let mut world = world_of("ice");
    let car = car(
        &mut world,
        [0.0, REST_M + RADIUS_M, 100.0],
        0.0,
        DEFAULT_BRAKE_N,
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    let mut least = f64::MAX;
    for tick in 1..=60 {
        sim.step(1);
        let state = sim.vehicle(car).unwrap();
        if tick > 15 {
            for wheel in &state.wheels[2..] {
                least = least.min(wheel.slip_ratio);
                assert!(wheel.skid < 0.7, "t {tick} skid {}", wheel.skid);
            }
        }
    }
    let state = sim.vehicle(car).unwrap();
    assert!(least > 0.9, "the least slip ratio of a spun wheel {least}");
    assert!(
        state.speed_mps > 0.1 && state.speed_mps < 0.4,
        "{} m/s after a second on ice",
        state.speed_mps
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}
