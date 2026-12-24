//! Vehicles in the simulation (`docs/design/physics.md`, *Vehicles*): a `vehicle` component
//! puts an entity's rigid body on wheels that are data; the input of a vehicle is a record
//! (`throttle`, `steer`, `brake`) that holds until replaced; what a vehicle does is checked
//! against closed forms: it sags by `g / (wheels x stiffness)`, reaches the speed its engine
//! force and its drag predict, turns a circle of the bicycle model's radius and stops within
//! the distance its brakes predict; what the last step left is read back; a change while
//! playing is taken over as a whole take-over is, to the bit; a vehicle goes with its
//! entity and with its body; and one that cannot be made yet is said once and made when it
//! can be.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::Portable;
use gamecraft_sim::vehicle_dynamics::WHEEL_INERTIA_SHARE;
use gamecraft_sim::{DT, GRAVITY_MPS2, Sim, VehicleInput};
use gamecraft_world::limits::WHEEL_MASS_DEFAULT_KG;
use gamecraft_world::{Body, Component, EntityDraft, EntityId, Shape, ShapeKind, Vehicle, Wheel};

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
/// The spring of the tests' wheels: the defaults, 30 N per kilogram per metre and 5 per
/// metre per second, a rest length of 0.3 m and a radius of 0.35 m.
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const STIFFNESS: f64 = 30.0;
/// The wheelbase: the steering wheels 1.3 m before the base's middle, the driven ones 1.3 m
/// behind it.
const WHEELBASE_M: f64 = 2.6;
/// Where a car starts: its wheels just touching the ground (the rest length and the radius
/// above it), so nothing drops.
const START_Y: f64 = GROUND + REST_M + RADIUS_M;
const MASS_KG: f64 = 1200.0;
/// The four wheels' spin as mass: each `0.8 x its mass x (radius over moment arm)^2`, and a
/// wheel without a tyre turns on its radius. A car that speeds up must spin them up too, and
/// one that brakes takes its wheels' spin down: `F / (MASS_KG + SPIN_KG)` is how it
/// accelerates, once the tyres have wound up.
const SPIN_KG: f64 = 4.0 * WHEEL_INERTIA_SHARE * WHEEL_MASS_DEFAULT_KG;

/// A car: the box with a body of `mass_kg` and a vehicle whose steering wheels are in front
/// (the entity's -z, its facing) and whose driven wheels are behind, everything else as
/// `tune` leaves it.
fn car(
    world: &mut gamecraft_world::World,
    name: &str,
    position: [f64; 3],
    mass_kg: f64,
    tune: impl FnOnce(&mut Vehicle),
) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    let mut vehicle = Vehicle::on(vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)]);
    tune(&mut vehicle);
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
                Component::Body(Body::of_mass(mass_kg)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A car on flat ground, and a simulation of it, started.
fn sim_of(tune: impl FnOnce(&mut Vehicle)) -> (Sim, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = car(&mut world, "Car", [0.0, START_Y, 100.0], MASS_KG, tune);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, car)
}

/// How fast the car goes along its facing, metres per second.
fn speed(sim: &Sim, car: EntityId) -> f64 {
    sim.vehicle(car).unwrap().speed_mps
}

/// The mean of `read` over `ticks` ticks, one reading a tick.
fn mean_over(sim: &mut Sim, ticks: u32, mut read: impl FnMut(&Sim) -> f64) -> f64 {
    let mut sum = 0.0;
    for _ in 0..ticks {
        sim.step(1);
        sum += read(sim);
    }
    sum / ticks as f64
}

/// Gives the car `speed_mps` along its facing at once: an impulse at its centre of mass.
fn launch(sim: &mut Sim, car: EntityId, speed_mps: f64) {
    sim.impulse_body(car, [0.0, 0.0, -MASS_KG * speed_mps], [0.0; 3], None)
        .unwrap();
}

#[test]
fn a_car_rests_on_its_springs_at_the_predicted_sag() {
    let (mut sim, car) = sim_of(|_| {});
    assert_eq!(sim.vehicles().collect::<Vec<_>>(), vec![car]);
    // Nothing asked: it settles on its four springs. Each carries a quarter of the weight,
    // and a spring of `k` newtons per kilogram per metre compresses by `g / (4 k)`.
    let sag = GRAVITY_MPS2 / (4.0 * STIFFNESS);
    sim.step(360);
    let now = sim.vehicle(car).unwrap();
    // At rest on its wheels it sleeps, held up as its last step left it (2026-12-22,
    // `body_sleep`): what it reads is what that step read.
    assert!(now.sleeping, "a car at rest on its wheels sleeps: {now:?}");
    assert!(now.speed_mps.abs() < 0.05, "{now:?}");
    assert!(now.yaw_rate_dps.abs() < 0.5, "{now:?}");
    assert_eq!(now.wheels.len(), 4);
    for (n, wheel) in now.wheels.iter().enumerate() {
        assert!(wheel.contact, "wheel {n} is on the ground: {wheel:?}");
        assert!(
            wheel.on.is_none(),
            "wheel {n} stands on the terrain: {wheel:?}"
        );
        assert!(
            (wheel.suspension_m - (REST_M - sag)).abs() < 0.005,
            "wheel {n} sags {sag} m: {wheel:?}"
        );
        assert!(
            (wheel.force_n - MASS_KG * GRAVITY_MPS2 / 4.0).abs() < MASS_KG * GRAVITY_MPS2 / 40.0,
            "wheel {n} carries a quarter of the weight: {wheel:?}"
        );
        assert!(wheel.normal[1] > 0.999, "{wheel:?}");
        assert!(wheel.slip_mps.abs() < 0.05, "{wheel:?}");
        assert!(wheel.steer_deg == 0.0, "{wheel:?}");
    }
    // The base rides a rest length and a radius over the ground, less the sag.
    let base = common::pos(&sim, car);
    assert!(
        ((base[1] - GROUND) - (REST_M + RADIUS_M - sag)).abs() < 0.005,
        "{base:?}"
    );
    assert!(
        (base[2] - 100.0).abs() < 0.01 && base[0].abs() < 0.01,
        "{base:?}"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // Two runs read the same.
    let again = sim.vehicle(car).unwrap();
    assert_eq!(now, again);
}

#[test]
fn full_throttle_reaches_the_speed_its_engine_force_and_its_drag_predict() {
    // Engine 4000 N, drag 40 N per (m/s)^2, rolling resistance the default (0.015): the
    // speed settles where the engine's force equals the rolling resistance and the drag,
    // `v = sqrt((F - c m g) / drag)`, and rises towards it as
    // `v inf tanh(drag v inf t / (m + the wheels' spin))`, a twentieth slower at first while
    // the tyres wind up.
    let engine = 4000.0;
    let drag = 40.0;
    let rolling = 0.015;
    let (mut sim, car) = sim_of(|v| {
        v.engine_force_n = engine;
        v.drag = drag;
        v.rolling_resistance = rolling;
    });
    let v_inf = ((engine - rolling * MASS_KG * GRAVITY_MPS2) / drag).sqrt();
    sim.set_vehicle_input(car, VehicleInput::default()).unwrap();
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    assert_eq!(
        sim.vehicle_input(car),
        Some(&VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        })
    );
    // After a second: the closed form, within a tenth.
    sim.step(60);
    let after_a_second = v_inf * (drag * v_inf * 1.0 / (MASS_KG + SPIN_KG)).ptanh();
    let now = speed(&sim, car);
    assert!(
        (now - after_a_second).abs() < 0.1 * after_a_second,
        "{now} against {after_a_second}"
    );
    // After nine seconds more: the steady speed, within five percent, measured as the mean
    // over the tenth second.
    sim.step(540);
    let steady = mean_over(&mut sim, 60, |sim| speed(sim, car));
    assert!(
        (steady - v_inf).abs() < 0.05 * v_inf,
        "{steady} against {v_inf}"
    );
    // In a straight line: north, the way it faced, on its wheels.
    let state = sim.vehicle(car).unwrap();
    let base = common::pos(&sim, car);
    assert!(base[0].abs() < 0.05, "{base:?}");
    assert!(
        base[1] > GROUND + 0.4 && base[1] < GROUND + 0.75,
        "{base:?}"
    );
    assert!(state.wheels.iter().all(|wheel| wheel.contact), "{state:?}");
    let facing = sim.world().entity(car).unwrap().rotation_y_deg;
    assert!(facing.abs() < 0.5 || facing > 359.5, "{facing}");
    assert!(base[2] < 100.0 - 50.0, "it travelled north: {base:?}");
    // The driven wheels carry the whole engine force, whatever the speed: the resistance
    // is the adapter's own, apart.
    let driven: f64 = state
        .wheels
        .iter()
        .map(|wheel| wheel.forward_impulse_ns)
        .sum();
    assert!((driven - engine * DT).abs() < 1.0, "{driven}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn full_throttle_without_drag_or_resistance_accelerates_at_the_closed_form() {
    // Nothing holds it back but its wheels' spin: `a = F / (m + the wheels' spin)`. From a
    // standstill the first sixth of a second spins the wheels up and winds the tyres up, a
    // lag of a few hundredths of a metre per second that is not made up; what comes after
    // follows the closed form.
    let engine = 3600.0;
    let (mut sim, car) = sim_of(|v| {
        v.engine_force_n = engine;
        v.drag = 0.0;
        v.rolling_resistance = 0.0;
    });
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    let a = engine / (MASS_KG + SPIN_KG);
    sim.step(12);
    let sixth = speed(&sim, car);
    sim.step(48);
    let now = speed(&sim, car);
    assert!((now - a).abs() < 0.05 * a, "{now} against {a}");
    assert!(
        (now - sixth - 0.8 * a).abs() < 0.02 * a,
        "{now} {sixth}: {} against {}",
        now - sixth,
        0.8 * a
    );
    // Reverse: a second of it brings it to a standstill (within a tenth of a metre per
    // second: near the stop the tyres' slip relaxes slowly, so the last of the speed goes
    // less firmly), and the second after backs it up at nearly the closed form's rate.
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: -1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    sim.step(60);
    let stood = speed(&sim, car);
    assert!(stood.abs() < 0.1, "{stood}");
    sim.step(60);
    let now = speed(&sim, car);
    assert!(now < -0.9 * a && now > -1.1 * a, "{now} against {}", -a);
    // On the same line.
    let base = common::pos(&sim, car);
    assert!(base[0].abs() < 0.05, "{base:?}");
    // The wheels that roll undriven give nothing back: a free wheel that rolls with the car
    // reads no slip.
    let state = sim.vehicle(car).unwrap();
    assert!(state.wheels[0].slip_ratio.abs() < 0.01, "{state:?}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_fixed_steer_at_low_speed_turns_a_circle_of_the_bicycle_radius() {
    // A lock of 20 degrees at full steer: the bicycle model puts the rear axle on a circle
    // of `wheelbase / tan(steer)`; the car's turn rate is its speed over that radius.
    let steer_deg = 20.0;
    let (mut sim, car) = sim_of(|v| {
        v.max_steer_deg = steer_deg;
        v.drag = 0.0;
        v.rolling_resistance = 0.0;
        v.engine_force_n = 0.0;
    });
    sim.step(120);
    launch(&mut sim, car, 5.0);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            steer: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    // The first second takes the turn; the three after are steady. Left: the yaw grows.
    sim.step(60);
    let before = sim.world().entity(car).unwrap().rotation_y_deg;
    let mean_speed = mean_over(&mut sim, 180, |sim| speed(sim, car));
    let after = turned(sim.world().entity(car).unwrap().rotation_y_deg, before);
    let radius = WHEELBASE_M / steer_deg.to_radians().ptan();
    // Turning 3 seconds at `v / R` radians per second: 180 / pi degrees a second.
    let expected_deg = mean_speed / radius * 3.0 * 180.0 / core::f64::consts::PI;
    assert!(
        (after - expected_deg).abs() < 0.12 * expected_deg,
        "{after} against {expected_deg} (v {mean_speed}, R {radius})"
    );
    // Positive steer is a left turn, as a positive yaw: the heading grew.
    assert!(after > 0.0, "{after}");
    let state = sim.vehicle(car).unwrap();
    assert!(
        (state.wheels[0].steer_deg - steer_deg).abs() < 1e-9
            && (state.wheels[1].steer_deg - steer_deg).abs() < 1e-9,
        "{state:?}"
    );
    assert!(state.wheels[2].steer_deg == 0.0, "{state:?}");
    assert!(state.wheels.iter().all(|wheel| wheel.contact), "{state:?}");
    assert!(state.yaw_rate_dps > 0.5 * expected_deg / 3.0, "{state:?}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// How far a heading turned from `before` to `after` on the circle of the compass, degrees
/// from 0 upwards.
fn turned(after: f64, before: f64) -> f64 {
    let mut turned = after - before;
    while turned < 0.0 {
        turned += 360.0;
    }
    turned
}

#[test]
fn full_brake_from_a_known_speed_stops_within_the_distance_its_force_predicts() {
    // Brakes of 6000 N on 1200 kg and its wheels' spin: 4.57 m/s^2, so 10 m/s stops in
    // `v^2 / (2 a)`: the brake takes the wheels' spin down as well as the car's.
    let brake = 6000.0;
    let (mut sim, car) = sim_of(|v| {
        v.brake_force_n = brake;
        v.drag = 0.0;
        v.rolling_resistance = 0.0;
    });
    sim.step(120);
    launch(&mut sim, car, 10.0);
    sim.step(10);
    let v0 = speed(&sim, car);
    let from = common::pos(&sim, car);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    let mut ticks = 0;
    let mut mid = None;
    while speed(&sim, car) > 0.03 && ticks < 300 {
        sim.step(1);
        ticks += 1;
        if ticks == 30 {
            mid = Some(sim.vehicle(car).unwrap());
        }
    }
    let stopped = common::pos(&sim, car);
    let distance = from[2] - stopped[2];
    let predicted = v0 * v0 * (MASS_KG + SPIN_KG) / (2.0 * brake);
    // Within the predicted distance, and not a metre short of it: one tick of 10 m/s is
    // 17 cm, the last tick's brake cancels what is left.
    assert!(
        distance <= predicted + 0.2 && distance > predicted - 1.0,
        "{distance} against {predicted} (from {v0} m/s in {ticks} ticks)"
    );
    assert!(ticks > 100 && ticks < 130, "{ticks} ticks from {v0} m/s");
    assert!(stopped[0].abs() < 0.05, "{stopped:?}");
    // The wheels held: nothing slid. Half-way through the stop each braked wheel reads a
    // small slip under the brakes, and kept its grip.
    let state = sim.vehicle(car).unwrap();
    assert!(state.speed_mps.abs() < 0.03, "{state:?}");
    let mid = mid.unwrap();
    for wheel in &mid.wheels {
        assert!(
            wheel.slip_ratio > -0.06 && wheel.slip_ratio < -0.005 && wheel.skid > 0.99,
            "{wheel:?}"
        );
        assert!(wheel.longitudinal_force_n < -0.9 * brake / 4.0, "{wheel:?}");
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // Held on the brakes, it stays where it stopped, to within a hand's width: the braked
    // wheels pin their contact points, and while the nose dive of the stop recovers the body
    // pitching about its centre of mass drags them a few centimetres backwards.
    sim.step(60);
    let held = common::pos(&sim, car);
    assert!(
        (held[2] - stopped[2]).abs() < 0.05,
        "{held:?} against {stopped:?}"
    );
    assert!(held[0].abs() < 0.05, "{held:?}");
}

#[test]
fn the_input_of_a_vehicle_is_checked_by_name_and_is_in_the_hash() {
    let (mut sim, car) = sim_of(|_| {});
    assert!(
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: f64::NAN,
                ..VehicleInput::default()
            }
        )
        .is_err()
    );
    for (input, field) in [
        (
            VehicleInput {
                throttle: 1.5,
                ..VehicleInput::default()
            },
            "throttle",
        ),
        (
            VehicleInput {
                steer: -2.0,
                ..VehicleInput::default()
            },
            "steer",
        ),
        (
            VehicleInput {
                brake: -0.1,
                ..VehicleInput::default()
            },
            "brake",
        ),
    ] {
        let e = sim.set_vehicle_input(car, input).unwrap_err().to_string();
        assert!(e.contains(&format!("`{field}`")), "{e}");
        assert!(sim.vehicle_input(car).is_none(), "nothing changed: {e}");
    }
    assert!(sim.vehicle_input(car).is_none());
    // A world where a vehicle was never given an input, and one where it was given nothing
    // to do: the second is hashed, the first is not. Same world, same tick, same hash.
    let hash = sim.state_hash();
    let (mut other, other_car) = sim_of(|_| {});
    assert_eq!(other.state_hash(), hash, "the same world, the same hash");
    other
        .set_vehicle_input(other_car, VehicleInput::default())
        .unwrap();
    other.step(1);
    sim.step(1);
    assert_ne!(other.state_hash(), sim.state_hash());
    assert_eq!(sim.vehicles().collect::<Vec<_>>(), vec![car]);
}

#[test]
fn a_vehicle_changed_or_removed_while_playing_is_taken_over_as_a_whole_take_over_is() {
    let make = || {
        let mut world = common::flat_world(GROUND);
        let car = car(&mut world, "Car", [0.0, START_Y, 100.0], MASS_KG, |v| {
            v.drag = 40.0
        });
        (world, car)
    };
    let (world, car) = make();
    let mut listed = Sim::new(world.clone()).unwrap();
    let mut whole = Sim::new(world).unwrap();
    for sim in [&mut listed, &mut whole] {
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::default()
            },
        )
        .unwrap();
        sim.step(90);
    }
    agree(&listed, &whole, "driving");
    assert!(speed(&listed, car) > 1.0, "{}", speed(&listed, car));
    // The lock changes while it drives: made again, and both paths agree, now and later.
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(car)
                .unwrap()
                .vehicle_mut()
                .unwrap()
                .max_steer_deg = 30.0;
        },
        "the lock changed",
        |sim| {
            let state = sim.vehicle(car).unwrap();
            assert!(state.wheels[0].steer_deg.abs() < 1e-9, "{state:?}");
        },
    );
    // Steering now turns it, by the new lock.
    for sim in [&mut listed, &mut whole] {
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 0.5,
                steer: 1.0,
                ..VehicleInput::default()
            },
        )
        .unwrap();
    }
    listed.step(60);
    whole.step(60);
    agree(&listed, &whole, "steering");
    let state = listed.vehicle(car).unwrap();
    assert!((state.wheels[0].steer_deg - 30.0).abs() < 1e-9, "{state:?}");
    assert!(state.yaw_rate_dps > 1.0, "{state:?}");
    // Taken off: a free body, and it slows by nothing but its collisions; the component is
    // gone from both worlds alike.
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(car).unwrap().remove_component("vehicle");
        },
        "the vehicle removed",
        |sim| {
            assert_eq!(sim.vehicles().count(), 0);
            assert!(sim.vehicle(car).is_err());
        },
    );
    assert!(
        listed.vehicle_input(car).is_none(),
        "its input went with it"
    );
    // Its body goes on: it still moves, on its wheels' absence, as a box on the ground.
    assert!(listed.rigid_body(car).is_some());
}

/// Everything two simulations must agree on after the same take-over.
fn agree(listed: &Sim, whole: &Sim, what: &str) {
    assert_eq!(listed.tick(), whole.tick(), "{what}: the tick");
    assert_eq!(
        listed.state_hash(),
        whole.state_hash(),
        "{what}: the state hash"
    );
    let vehicles = |sim: &Sim| {
        sim.vehicles()
            .map(|id| (id, sim.vehicle(id).unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(vehicles(listed), vehicles(whole), "{what}: the vehicles");
    assert_eq!(listed.problems(), whole.problems(), "{what}: the problems");
}

/// Both take `next` over (the one as the change it is, the other whole), agree, run
/// `just_after` on the one that took the change over as what it touched, and still agree
/// after the same ticks.
fn both_with(
    listed: &mut Sim,
    whole: &mut Sim,
    change: impl FnOnce(&mut gamecraft_world::World),
    what: &str,
    just_after: impl FnOnce(&Sim),
) {
    let mut next = listed.world().clone();
    change(&mut next);
    listed
        .replace_world(next.clone())
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    whole
        .replace_world_whole(next)
        .unwrap_or_else(|e| panic!("{what}, whole: {e}"));
    agree(listed, whole, what);
    just_after(listed);
    listed.step(30);
    whole.step(30);
    agree(listed, whole, &format!("{what}, after ticks"));
}

#[test]
fn a_vehicle_goes_with_its_entity() {
    let (mut sim, car) = sim_of(|_| {});
    sim.step(5);
    // The entity out: nothing is left of the vehicle.
    let mut next = sim.world().clone();
    next.remove_entity(car);
    sim.replace_world(next).unwrap();
    assert_eq!(sim.vehicles().count(), 0);
    assert!(sim.rigid_body(car).is_none());
}

#[test]
fn two_runs_of_a_driven_car_agree_on_their_hashes_and_readings() {
    let run = || {
        let (mut sim, car) = sim_of(|v| v.drag = 40.0);
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::default()
            },
        )
        .unwrap();
        let mut readings = Vec::new();
        let mut hashes = Vec::new();
        for _ in 0..120 {
            sim.step(1);
            readings.push(sim.vehicle(car).unwrap());
            hashes.push(sim.state_hash());
        }
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 0.0,
                steer: 1.0,
                ..VehicleInput::default()
            },
        )
        .unwrap();
        for _ in 0..60 {
            sim.step(1);
            readings.push(sim.vehicle(car).unwrap());
            hashes.push(sim.state_hash());
        }
        (readings, hashes)
    };
    assert_eq!(run(), run());
}
