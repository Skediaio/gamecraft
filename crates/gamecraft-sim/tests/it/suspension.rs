//! The suspension and the tyres of step 1 (`docs/design/vehicle-dynamics.md`), in the
//! simulation: a wheel with a tyre is cast as its cylinder, hangs on a spring with a travel
//! and a bump stop, a damper with separate rates in bump and in rebound, an anti-roll bar and
//! a mass of its own, and its tyre is a spring of air whose stiffness follows its pressure,
//! with its rim beyond the sidewall. What the last step left is read back per wheel, and the
//! wheels' state is in the state hash.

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
use gamecraft_sim::{GRAVITY_MPS2, Sim, VehicleInput};
use gamecraft_world::{
    AntiRollBar, Body, Component, EntityDraft, EntityId, Shape, ShapeKind, Vehicle, Wheel,
};

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
/// The springs: the defaults, 30 N per kilogram per metre and 5 per metre per second.
const STIFFNESS: f64 = 30.0;
const WHEELBASE_M: f64 = 2.6;
const MASS_KG: f64 = 1200.0;
/// What each corner carries: a quarter of the body and its wheel, the default 35 kg.
const CORNER_KG: f64 = MASS_KG / 4.0;
const WHEEL_KG: f64 = 35.0;
/// Where a car starts: its wheels just touching the ground (the rest length and the radius
/// above it), so nothing drops.
const START_Y: f64 = GROUND + REST_M + RADIUS_M;
const DEFAULT_KPA: f64 = 220.0;

/// A car: the box with a body of `MASS_KG` and a vehicle whose steering wheels are in front
/// (the entity's -z, its facing) and whose driven wheels are behind, everything else as
/// `tune` leaves it.
fn add_car(
    world: &mut gamecraft_world::World,
    name: &str,
    position: [f64; 3],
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
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A car on flat ground at `position`, its wheels on tyres at `pressure` kilopascals, and a
/// simulation of it, started.
fn sim_at(position: [f64; 3], pressure: f64, tune: impl FnOnce(&mut Vehicle)) -> (Sim, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = add_car(&mut world, "Car", position, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(pressure);
        }
        tune(vehicle);
    });
    let sim = Sim::new(world).unwrap();
    (sim, car)
}

/// A started simulation of a car at rest height, or `lift` metres higher.
fn started(lift: f64, pressure: f64, tune: impl FnOnce(&mut Vehicle)) -> (Sim, EntityId) {
    let (sim, car) = sim_at([0.0, START_Y + lift, 100.0], pressure, tune);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    (sim, car)
}

/// A tyre's radial stiffness, newtons per metre: `2.75 p sqrt(W D) + 33.8e3` with the
/// pressure in kilopascals and the tread `W = (1.03 - 0.004 AR) width` and the diameter in
/// millimetres, for the default tyre.
fn tyre_stiffness(pressure_kpa: f64, radius_m: f64) -> f64 {
    let (width_mm, sidewall_mm) = (205.0, 123.0);
    let aspect = sidewall_mm / width_mm * 100.0;
    let tread = (1.03 - 0.004 * aspect) * width_mm;
    let diameter = 2.0 * radius_m * 1000.0;
    2.75 * pressure_kpa * (tread * diameter).sqrt() + 33.8e3
}

/// How far the body and the wheel of a corner bounce and hop, hertz: the two roots of the
/// quarter car's quartic.
fn quarter_car_frequencies(spring_n_per_m: f64, tyre_n_per_m: f64) -> (f64, f64) {
    let (a, b, c) = (
        CORNER_KG * WHEEL_KG,
        spring_n_per_m * WHEEL_KG + CORNER_KG * (tyre_n_per_m + spring_n_per_m),
        spring_n_per_m * tyre_n_per_m,
    );
    let root = (b * b - 4.0 * a * c).sqrt();
    let (low, high) = ((b - root) / (2.0 * a), (b + root) / (2.0 * a));
    (
        low.sqrt() / core::f64::consts::TAU,
        high.sqrt() / core::f64::consts::TAU,
    )
}

#[test]
fn a_car_on_tyres_rests_at_its_sag_on_tyres_squashed_by_their_load() {
    let (mut sim, car) = started(0.0, DEFAULT_KPA, |_| {});
    assert_eq!(sim.vehicles().collect::<Vec<_>>(), vec![car]);
    sim.step(360);
    let now = sim.vehicle(car).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // At rest on its wheels it sleeps, held up as its last step left it (2026-12-22,
    // `body_sleep`): what it reads is what that step read.
    assert!(now.sleeping, "a car at rest on its wheels sleeps: {now:?}");
    assert!(
        now.speed_mps.abs() < 0.02 && now.yaw_rate_dps.abs() < 0.5,
        "{now:?}"
    );
    assert_eq!(now.substeps, 8);
    assert_eq!(now.problem, None);
    // The springs carry the body: a quarter of its weight each, so each compresses by
    // `g / (4 k)` as before. The tyres carry the springs and the wheels.
    let spring = STIFFNESS * MASS_KG;
    let sag = CORNER_KG * GRAVITY_MPS2 / spring;
    let stiffness = tyre_stiffness(DEFAULT_KPA, RADIUS_M);
    assert!((stiffness - 237_501.8).abs() < 1.0, "{stiffness}");
    let squash = (CORNER_KG + WHEEL_KG) * GRAVITY_MPS2 / stiffness;
    assert_eq!(now.wheels.len(), 4);
    for (n, wheel) in now.wheels.iter().enumerate() {
        assert_eq!(
            wheel.cast,
            gamecraft_sim::Cast::Cylinder,
            "wheel {n}: {wheel:?}"
        );
        assert!(wheel.contact && wheel.on.is_none(), "wheel {n}: {wheel:?}");
        assert!((wheel.normal[1] - 1.0).abs() < 1.0e-6, "{wheel:?}");
        assert!((wheel.point[1] - GROUND).abs() < 1.0e-3, "{wheel:?}");
        assert!(
            (wheel.compression_m - sag).abs() < 5.0e-4,
            "wheel {n} sags {sag} m: {wheel:?}"
        );
        assert!(
            (wheel.suspension_m - (REST_M - sag)).abs() < 5.0e-4,
            "{wheel:?}"
        );
        assert!(wheel.rate_mps.abs() < 1.0e-3, "{wheel:?}");
        assert!(
            (wheel.force_n - CORNER_KG * GRAVITY_MPS2).abs() < 0.01 * CORNER_KG * GRAVITY_MPS2,
            "wheel {n} carries a quarter of the body: {wheel:?}"
        );
        assert!(
            (wheel.spring_force_n - wheel.force_n).abs() < 1.0 && wheel.damper_force_n.abs() < 1.0,
            "{wheel:?}"
        );
        assert!(
            wheel.stop_force_n == 0.0 && wheel.bar_force_n == 0.0,
            "{wheel:?}"
        );
        assert!(
            (wheel.ground_force_n - (CORNER_KG + WHEEL_KG) * GRAVITY_MPS2).abs()
                < 0.01 * wheel.ground_force_n,
            "wheel {n} gives the ground the body's share and its own weight: {wheel:?}"
        );
        assert!(
            ((wheel.tyre_deflection_m - squash) / squash).abs() < 0.01,
            "wheel {n} squashes {squash} m: {wheel:?}"
        );
        assert_eq!(wheel.tyre_pressure_kpa, DEFAULT_KPA);
        assert!(
            (wheel.tyre_stiffness_n_per_m - stiffness).abs() < 1.0e-6 * stiffness,
            "{wheel:?}"
        );
        assert!(wheel.rim_strikes == 0 && !wheel.on_rim, "{wheel:?}");
        assert_eq!(wheel.skid, 1.0);
        assert!(
            wheel.slip_mps.abs() < 0.01 && wheel.steer_deg == 0.0,
            "{wheel:?}"
        );
    }
    // The base rides a rest length and a radius over the ground, less the sag and the squash.
    let base = common::pos(&sim, car);
    assert!(
        ((base[1] - GROUND) - (REST_M + RADIUS_M - sag - squash)).abs() < 1.0e-3,
        "{base:?}"
    );
    assert!(
        (base[2] - 100.0).abs() < 1.0e-3 && base[0].abs() < 1.0e-3,
        "{base:?}"
    );
    // Two runs read the same, and hash the same.
    let (mut again, car_again) = started(0.0, DEFAULT_KPA, |_| {});
    again.step(360);
    assert_eq!(sim.vehicle(car).unwrap(), again.vehicle(car_again).unwrap());
    assert_eq!(sim.state_hash(), again.state_hash());
}

#[test]
fn at_half_the_pressure_a_tyre_squashes_by_the_ratio_and_the_car_rides_lower() {
    let (mut full, car) = started(0.0, DEFAULT_KPA, |_| {});
    let (mut half, car_half) = started(0.0, DEFAULT_KPA / 2.0, |_| {});
    full.step(360);
    half.step(360);
    let (full, half) = (full.vehicle(car).unwrap(), half.vehicle(car_half).unwrap());
    // The springs carry the body as before; the tyre, being softer, squashes by the ratio of
    // the stiffnesses (a little under twice: the carcass's part does not follow the pressure).
    let ratio = full.wheels[0].tyre_stiffness_n_per_m / half.wheels[0].tyre_stiffness_n_per_m;
    assert!(ratio < 1.8 && ratio > 1.6, "{ratio}");
    for (a, b) in full.wheels.iter().zip(half.wheels.iter()) {
        assert!(
            (a.compression_m - b.compression_m).abs() < 1.0e-3,
            "{a:?} {b:?}"
        );
        assert!(((b.tyre_deflection_m / a.tyre_deflection_m) - ratio).abs() < 0.03 * ratio);
        assert!((a.ground_force_n - b.ground_force_n).abs() < 0.02 * a.ground_force_n);
    }
    let lower = half.wheels[0].tyre_deflection_m - full.wheels[0].tyre_deflection_m;
    assert!(lower > 0.01, "{lower}");
    assert_eq!(half.wheels[0].tyre_pressure_kpa, DEFAULT_KPA / 2.0);
}

#[test]
fn a_drop_from_a_metre_lands_on_the_rim_at_a_quarter_of_the_pressure_and_not_at_the_default() {
    for (pressure, strikes) in [(DEFAULT_KPA, 0), (DEFAULT_KPA / 4.0, 1)] {
        let (mut sim, car) = started(1.0, pressure, |_| {});
        let mut seen = 0;
        let mut on_rim = false;
        for _ in 0..300 {
            sim.step(1);
            let wheel = &sim.vehicle(car).unwrap().wheels[0];
            seen = seen.max(wheel.rim_strikes);
            on_rim |= wheel.on_rim;
        }
        // At rest again within five seconds, on its wheels, having struck the rim as many
        // times as the tyre's air decides: never at the default pressure, once at a quarter.
        let now = sim.vehicle(car).unwrap();
        assert!(
            now.speed_mps.abs() < 0.05 && now.yaw_rate_dps.abs() < 0.5,
            "{now:?}"
        );
        assert!(
            now.wheels
                .iter()
                .all(|wheel| wheel.contact && !wheel.on_rim),
            "{now:?}"
        );
        assert_eq!(seen, strikes, "{pressure} kPa: {now:?}");
        assert_eq!(on_rim, strikes > 0);
    }
}

/// How far the base's height swings over the next `ticks`, metres.
fn span(sim: &mut Sim, car: EntityId, ticks: u32) -> f64 {
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    for _ in 0..ticks {
        sim.step(1);
        let y = common::pos(sim, car)[1];
        low = low.min(y);
        high = high.max(y);
    }
    high - low
}

#[test]
fn with_no_damping_at_all_a_bounce_keeps_its_swing_and_swings_at_the_quarter_car_s_frequency() {
    // The wheel model steps a copy of the body and holds the mean of its force on the
    // library's body; a landing lent for the step makes the body end where the copy did. A
    // vehicle without any damping shows that the hold and the landing neither lose nor add:
    // its bounce swings at the quarter car's frequency and keeps most of its swing for
    // fifty periods (below says how much, and why not all). (Fifty, not five hundred: so.
    // The model itself keeps a bounce for a thousand periods: its own test says so.)
    let (body_hz, _) =
        quarter_car_frequencies(STIFFNESS * MASS_KG, tyre_stiffness(DEFAULT_KPA, RADIUS_M));
    let (mut sim, car) = started(0.02, DEFAULT_KPA, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.damping = 0.0;
            wheel.tyre_damping_n_s_per_m = Some(0.0);
        }
    });
    let period = (1.0 / body_hz / gamecraft_sim::DT).round() as u32;
    assert_eq!(period, 37, "{body_hz} Hz");
    // The body swings at its frequency: how often the base rises through its middle, from
    // the first crossing to the last.
    let mut heights = Vec::new();
    for _ in 0..20 * period {
        sim.step(1);
        heights.push(common::pos(&sim, car)[1]);
    }
    let middle = (heights.iter().copied().fold(f64::MAX, f64::min)
        + heights.iter().copied().fold(f64::MIN, f64::max))
        / 2.0;
    let mut crossings = Vec::new();
    for (t, pair) in heights.windows(2).enumerate() {
        if pair[0] < middle && pair[1] >= middle {
            crossings.push(t as f64 + (middle - pair[0]) / (pair[1] - pair[0]));
        }
    }
    let measured = (crossings.len() - 1) as f64
        / ((crossings[crossings.len() - 1] - crossings[0]) * gamecraft_sim::DT);
    assert!(
        (measured - body_hz).abs() < 0.03 * body_hz,
        "{measured} Hz vs {body_hz}"
    );
    // The swing's envelope: the whole range of the base's height over the first five
    // periods and over the five after forty more.
    let envelope = |sim: &mut Sim| span(sim, car, 5 * period);
    let first = envelope(&mut sim);
    for _ in 0..7 {
        envelope(&mut sim);
    }
    let last = envelope(&mut sim);
    assert!(first > 0.2, "{first}");
    // More than half of it is still there fifty periods on. Until step 2 this band was two
    // percent, and the library's grip held it there: it pinned each contact sideways and
    // kept the swing in its heave. That grip is retired, and a tyre grips from its slip
    // alone. This bounce takes off every period (it starts with its springs unloaded and
    // swings past its rest height), and in the loop the engine runs a car that lands from a
    // swing lands with the least roll and pitch, which then grows: with no grip at all the
    // heave loses a fifth of its swing to it in fifty periods, and the tyres' own spring and
    // damping of that pitch spend a tenth more. (The copy alone keeps the whole of it: its
    // own test says so.) The default dampers end such a swing in a few periods, as the next
    // test says.
    assert!(
        last > 0.6 * first,
        "first {first}, forty periods later {last}"
    );
}

#[test]
fn the_dampers_calm_the_bounce_as_the_quarter_car_says() {
    // A settled car is pushed up for half a period, a swing of a few millimetres of its body
    // (a push that slow leaves the wheels' hop alone). With the default dampers, 6000 newtons
    // per metre per second at each wheel, the quarter car is overdamped: its own equation
    // has a slowest root of -12.8 per second, so the body's range over 37 ticks shrinks to
    // 0.00037 of itself, swing after swing. (The one-mass estimate of the research, a damper
    // between the body and the ground, gives 0.0021: there the damper acts between the body
    // and the wheel.)
    let (mut sim, car) = started(0.0, DEFAULT_KPA, |_| {});
    sim.step(300);
    let before = common::pos(&sim, car)[1];
    for t in 1..18u32 {
        let push = 600.0 * (core::f64::consts::PI * t as f64 / 18.0).psin() * gamecraft_sim::DT;
        sim.impulse_body(car, [0.0, push, 0.0], [0.0; 3], None)
            .unwrap();
        sim.step(1);
    }
    let first = span(&mut sim, car, 37);
    let second = span(&mut sim, car, 37);
    let third = span(&mut sim, car, 37);
    assert!(first > 0.002 && first < 0.01, "{first}");
    let ratio = second / first;
    assert!(
        (ratio / 3.7e-4 - 1.0).abs() < 0.18,
        "{first} {second} {third}: {ratio}"
    );
    // The second swing moves under a micrometre a second: that is rest, which the physics
    // holds still, so the third has nothing left.
    assert!(third < 1e-9, "{third}");
    assert!(((common::pos(&sim, car)[1] - before).abs()) < 0.001);
}

#[test]
fn what_is_too_stiff_for_the_wheels_steps_is_refused_by_name_with_the_way_out() {
    // A spring ten thousand times the default on the default wheel: the wheel itself is too
    // light for the hop it would make, and the sentence names the wheel's mass and the least
    // that would do. The same spring is too much for the body's corner at the end of its bump
    // stop, so the way out in substeps satisfies both bounds, and sixteen make the vehicle.
    let stiff = |substeps: u32, wheel_mass_kg: Option<f64>| {
        let mut world = common::flat_world(GROUND);
        add_car(&mut world, "Car", [0.0, START_Y, 100.0], |vehicle| {
            vehicle.wheel_substeps = substeps;
            for wheel in &mut vehicle.wheels {
                wheel.tyre_pressure_kpa = Some(DEFAULT_KPA);
                wheel.stiffness = 10_000.0;
                wheel.wheel_mass_kg = wheel_mass_kg;
            }
        });
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        let made = sim.vehicles().count() == 1;
        (sim.problems().join("\n"), made)
    };
    let (problems, made) = stiff(8, None);
    assert!(!made, "{problems}");
    assert!(problems.contains("wheels[0].wheel_mass_kg"), "{problems}");
    assert!(problems.contains("give at least 53.12 kg"), "{problems}");
    assert!(
        problems.contains("or wheel_substeps 16 or more"),
        "{problems}"
    );
    let (problems, made) = stiff(16, None);
    assert!(made, "{problems}");
    // A wheel heavy enough for its spring: the body's corner is too light for it, and the
    // spring's field is named, with the most it may be.
    let (problems, made) = stiff(8, Some(400.0));
    assert!(!made, "{problems}");
    assert!(problems.contains("wheels[0].stiffness"), "{problems}");
    assert!(
        problems.contains("give at most 2742.9 for each kilogram of the body"),
        "{problems}"
    );
    assert!(
        problems.contains("or wheel_substeps 16 or more"),
        "{problems}"
    );
    let (problems, made) = stiff(16, Some(400.0));
    assert!(made, "{problems}");
}

#[test]
fn an_anti_roll_bar_keeps_the_body_level_over_a_step_under_one_wheel() {
    // A step under the front-left wheel: without a bar the body settles tilted over it, its
    // two front springs compressed by 15 mm differently. A bar across each axle of 60 kN/m,
    // as stiff as the springs' own 36, cuts the difference by a fifth; one of 300 kN/m by
    // more than half. All three settle at different hashes.
    let settle = |bar_n_per_m: f64| {
        let mut world = common::flat_world(GROUND);
        common::add_shape(
            &mut world,
            ShapeKind::Box,
            [0.6, 0.04, 0.6],
            [-0.8, 0.0, 100.0 - WHEELBASE_M / 2.0],
            0.0,
            true,
        );
        let car = add_car(&mut world, "Car", [0.0, START_Y, 100.0], |vehicle| {
            for wheel in &mut vehicle.wheels {
                wheel.tyre_pressure_kpa = Some(DEFAULT_KPA);
            }
            if bar_n_per_m > 0.0 {
                vehicle.anti_roll = vec![
                    AntiRollBar {
                        wheels: [0, 1],
                        n_per_m: bar_n_per_m,
                    },
                    AntiRollBar {
                        wheels: [2, 3],
                        n_per_m: bar_n_per_m,
                    },
                ];
            }
        });
        let mut sim = Sim::new(world).unwrap();
        sim.step(360);
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        let now = sim.vehicle(car).unwrap();
        assert!(now.wheels[0].contact && now.wheels[1].contact, "{now:?}");
        (
            now.wheels[0].compression_m - now.wheels[1].compression_m,
            sim.state_hash(),
        )
    };
    let (free, hash_free) = settle(0.0);
    let (soft, hash_soft) = settle(60_000.0);
    let (hard, hash_hard) = settle(300_000.0);
    assert!(free > 0.01 && free < 0.02, "{free}");
    assert!(
        soft < 0.9 * free && soft > 0.4 * free,
        "free {free}, soft {soft}"
    );
    assert!(hard < 0.5 * free && hard > 0.0, "free {free}, hard {hard}");
    assert!(hard < soft, "soft {soft}, hard {hard}");
    assert_ne!(hash_free, hash_soft);
    assert_ne!(hash_free, hash_hard);
    assert_ne!(hash_soft, hash_hard);
}

/// A settled car on tyres at `pressure` kilopascals, launched at 8 m/s towards a strip 5 cm
/// high and 20 cm long across its way: the greatest and the least upward acceleration of its
/// body over the next two seconds, m/s^2, from its velocity as each tick leaves it.
fn over_a_strip(pressure: f64) -> (f64, f64) {
    let mut world = common::flat_world(GROUND);
    common::add_shape(
        &mut world,
        ShapeKind::Box,
        [2.4, 0.05, 0.2],
        [0.0, 0.0, 90.0],
        0.0,
        true,
    );
    let car = add_car(&mut world, "Car", [0.0, START_Y, 100.0], |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(pressure);
        }
    });
    let mut sim = Sim::new(world).unwrap();
    sim.step(240);
    sim.impulse_body(car, [0.0, 0.0, -MASS_KG * 8.0], [0.0; 3], None)
        .unwrap();
    let (mut most, mut least) = (0.0f64, 0.0f64);
    let mut was = sim.physics().velocity(car).unwrap().linear[1];
    for _ in 0..120 {
        sim.step(1);
        let now = sim.physics().velocity(car).unwrap().linear[1];
        let acceleration = (now - was) / gamecraft_sim::DT;
        most = most.max(acceleration);
        least = least.min(acceleration);
        was = now;
    }
    (most, least)
}

#[test]
fn a_bump_at_speed_shakes_the_body_less_on_soft_tyres_than_on_hard() {
    // The same strip, the same speed: a tyre at twice the pressure is nearly twice as stiff
    // and passes more of the strip to the body.
    let (soft_up, soft_down) = over_a_strip(DEFAULT_KPA);
    let (hard_up, hard_down) = over_a_strip(2.0 * DEFAULT_KPA);
    eprintln!("soft {soft_up:.2} {soft_down:.2}; hard {hard_up:.2} {hard_down:.2}");
    assert!(soft_up > 5.0, "the strip is felt: {soft_up}");
    // A quarter less of the push, measured; the rebound is the damper's more than the tyre's.
    assert!(soft_up < 0.85 * hard_up, "{soft_up} vs {hard_up}");
    assert!(
        soft_down.abs() <= hard_down.abs(),
        "{soft_down} vs {hard_down}"
    );
}

/// A hash of the physics alone: every body's pose, velocity and sleeping flag, and what the
/// wheels keep. The simulation's state hash counts the tick, so it never holds still.
fn physics_hash(sim: &Sim) -> u64 {
    let mut hasher = StateHasher::new();
    sim.physics().write_state(&mut hasher);
    hasher.finish()
}

#[test]
fn a_car_at_rest_on_its_tyres_stays_bit_identical() {
    let (mut sim, car) = started(0.0, DEFAULT_KPA, |_| {});
    sim.step(600);
    let (hash, before) = (physics_hash(&sim), sim.vehicle(car).unwrap());
    assert!(
        before.wheels.iter().all(|wheel| wheel.contact),
        "{before:?}"
    );
    // The work of a tick, counted: a cast per wheel, whatever the substeps.
    assert_eq!(before.casts, 4, "{before:?}");
    assert_eq!(before.substeps, 8, "{before:?}");
    sim.step(600);
    let after = sim.vehicle(car).unwrap();
    assert_eq!(physics_hash(&sim), hash, "{before:?} {after:?}");
    for (was, is) in before.wheels.iter().zip(&after.wheels) {
        assert_eq!(is.compression_m.to_bits(), was.compression_m.to_bits());
        assert_eq!(is.rate_mps, 0.0, "{after:?}");
    }
    assert_eq!(sim.physics().velocity(car).unwrap().linear, [0.0; 3]);
    // A push is not rest: the car goes.
    sim.impulse_body(car, [0.0, 0.0, -MASS_KG * 2.0], [0.0; 3], None)
        .unwrap();
    sim.step(1);
    let going = sim.vehicle(car).unwrap();
    assert!(going.speed_mps > 1.9 && going.speed_mps < 2.1, "{going:?}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_car_held_at_rest_on_its_tyres_takes_the_throttle_and_goes() {
    // The engine pushes in the wheel step, after the library's step: a car held at rest must
    // still take it.
    let (mut sim, car) = started(0.0, DEFAULT_KPA, |_| {});
    sim.step(240);
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    sim.step(120);
    let going = sim.vehicle(car).unwrap();
    assert!(going.speed_mps > 2.0, "{going:?}");
}
