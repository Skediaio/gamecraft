//! Tracks, step 1 (`docs/design/vehicle-dynamics.md`, *Tracks*): a tracked vehicle stands on
//! two bands, each on the road wheels it names. The oracles, each with its closed form:
//!
//! 1. Its ground pressure: standing on the flat, the stations' loads sum to its weight
//!    within a percent, and their mean pressure is `W / (2 L b)`.
//! 2. It does not pivot under a turning moment below what its bands resist: with uniform
//!    pressure two bands resist `mu W L / 4` (the derivation is at [`resisting_moment_nm`]);
//!    at half of it, brakes on, it turns under 0.2 degrees and moves under 2 cm; at 150
//!    percent it turns.
//! 3. Equal sprocket speeds drive straight: over 50 m the heading drifts under half a degree.
//! 4. A skid turn: one band stopped and the other driven turns it about the stopped band, at
//!    the kinematic `v / B` less the slip, which is measured and reported.
//! 5. On a 20 degree slope the brakes hold it; a 30 degree slope is climbed or refused as the
//!    grip and the engine say.
//! 6. Two runs give the same hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::StateHasher;
use gamecraft_sim::{Sim, VehicleInput};
use gamecraft_world::{
    Band, Body, Component, EntityDraft, EntityId, Shape, ShapeKind, Tracks, Vehicle, Wheel,
};

/// The test vehicle's mass, kilograms: a tracked machine of thirty tonnes.
const MASS_KG: f64 = 30_000.0;
/// Between the two bands' centre lines, metres: the gauge `B`.
const GAUGE_M: f64 = 2.5;
/// A band's length on the ground, metres: `L`.
const LENGTH_M: f64 = 4.2;
/// A band's width, metres: `b`.
const WIDTH_M: f64 = 0.5;
/// The road wheels a side: five, a pitch apart, the band half a pitch beyond each end one.
const STATIONS: usize = 5;
const PITCH_M: f64 = LENGTH_M / STATIONS as f64;
/// Where the road wheels hang, along the vehicle: the middle one under its centre.
fn station_z(index: usize) -> f64 {
    (index as f64 - (STATIONS - 1) as f64 / 2.0) * PITCH_M
}
/// A road wheel's radius and the rest length of its strut, metres.
const RADIUS_M: f64 = 0.3;
const REST_M: f64 = 0.3;
/// The sprocket's radius, metres: the band's speed is its turn times this.
const SPROCKET_M: f64 = 0.3;
/// The band's peak friction on the ground: the default.
const MU: f64 = 0.8;
/// Gravity, metres per second squared.
const G: f64 = 9.81;
/// The vehicle's weight, newtons.
const WEIGHT_N: f64 = MASS_KG * G;
/// The brakes, newtons over the ten stations at full brake: half the weight, so a band
/// holds on a slope of thirty degrees and more.
const BRAKE_N: f64 = 150_000.0;
/// The engine's force at full throttle, newtons: 0.65 of the weight, above the pull of a
/// thirty degree slope (0.5 of it) under a friction of 0.8.
const ENGINE_N: f64 = 195_000.0;

/// The resisting moment of two bands of length `L` under a vehicle of weight `W`, at the
/// friction `mu`, with a uniform pressure `p = W / (2 L b)`:
///
/// ```text
/// M = 2 x integral over one band of p b |x| dx, from -L/2 to L/2
///   = 2 x 2 x p b (L/2)^2 / 2
///   = p b L^2 / 2
///   = (W / (2 L b)) b L^2 / 2
///   = mu W L / 4        (each element slides sideways at full friction: mu p b per metre)
/// ```
///
/// Five stations a side, each a segment of the band a pitch long, give the same within four
/// percent (the middle segment's share is lost): `mu (W / 10) x 2 x (1.68 + 0.84) x 2 sides`.
fn resisting_moment_nm() -> f64 {
    MU * WEIGHT_N * LENGTH_M / 4.0
}

/// Adds the tracked vehicle to `world` at `position`, pitched by `pitch_deg`: a box of
/// `MASS_KG` on ten road wheels, the left band's 0 to 4 and the right band's 5 to 9, with
/// the default band. `driven` says which bands the engine drives (left, right).
#[allow(clippy::too_many_arguments)]
fn add_tracked(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    pitch_deg: f64,
    box_size: [f64; 3],
    wheel_y_m: f64,
    driven: [bool; 2],
) -> EntityId {
    let mut wheels = Vec::new();
    for (side, x) in [-GAUGE_M / 2.0, GAUGE_M / 2.0].into_iter().enumerate() {
        for index in 0..STATIONS {
            wheels.push(Wheel {
                drive: driven[side],
                ..Wheel::at([x, wheel_y_m, station_z(index)])
            });
        }
    }
    let band = |first: usize| Band {
        wheels: (first..first + STATIONS).collect(),
        ..Band::default()
    };
    let mut vehicle = Vehicle {
        tracks: Some(Tracks {
            left: band(0),
            right: band(STATIONS),
        }),
        ..Vehicle::on(wheels)
    };
    vehicle.engine_force_n = ENGINE_N;
    vehicle.brake_force_n = BRAKE_N;
    world
        .add_entity(EntityDraft {
            name: "Tracked".into(),
            position,
            pitch_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: box_size,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The tracked vehicle on flat ground, its road wheels just touching, and a simulation of
/// it, settled for a tick: both bands driven.
fn sim_of(driven: [bool; 2]) -> (Sim, EntityId) {
    let mut world = common::flat_world(0.0);
    let on_wheels = REST_M + RADIUS_M;
    let tracked = add_tracked(
        &mut world,
        [0.0, on_wheels, 100.0],
        0.0,
        [3.0, 1.0, 5.0],
        0.0,
        driven,
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    // The physics carries it as a vehicle on its bands, with nothing to complain about.
    assert!(
        sim.problems().is_empty(),
        "the tracked vehicle was refused: {:?}",
        sim.problems()
    );
    let state = sim
        .vehicle(tracked)
        .expect("the physics carries the tracked vehicle");
    assert!(state.problem.is_none(), "{:?}", state.problem);
    (sim, tracked)
}

/// The state hash of the physics, as a replay is checked with.
fn hash(sim: &Sim) -> u64 {
    let mut hasher = StateHasher::new();
    sim.physics().write_state(&mut hasher);
    hasher.finish()
}

/// The vehicle's heading, degrees: its yaw in the world, read the short way from 0.
fn heading_deg(sim: &Sim, tracked: EntityId) -> f64 {
    sim.rigid_body(tracked).unwrap().orientation.yaw_deg
}

/// The ground pressure a station of the default band puts on the ground, pascals: its share
/// of the weight over its share of the band, `W / (2 L b)` for an even split.
fn mean_pressure_pa() -> f64 {
    WEIGHT_N / (2.0 * LENGTH_M * WIDTH_M)
}

/// Gives the vehicle a turning moment of `torque_nm` about its up for one tick: a torque
/// impulse over the tick, as a swing of an arm reacts on its undercarriage.
fn yaw_torque(sim: &mut Sim, tracked: EntityId, torque_nm: f64) {
    sim.impulse_body(tracked, [0.0; 3], [0.0, torque_nm / 60.0, 0.0], None)
        .unwrap();
}

#[test]
fn a_tracked_vehicle_stands_on_its_bands_at_the_pressure_its_weight_gives() {
    // Oracle 1. Standing on the flat, the ten stations carry the vehicle: their loads sum to
    // its weight within a percent, each pair under a band carries half, and the pressure
    // each reads is `W / (2 L b)`: 294.3 kN over 4.2 m^2, 70.1 kPa.
    let (mut sim, tracked) = sim_of([true, true]);
    sim.step(120);
    let state = sim.vehicle(tracked).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    assert!(state.wheels.iter().all(|wheel| wheel.contact), "{state:?}");
    let carried: f64 = state.wheels.iter().map(|wheel| wheel.ground_force_n).sum();
    assert!(
        ((carried - WEIGHT_N) / WEIGHT_N).abs() < 0.01,
        "carried {carried} of {WEIGHT_N}"
    );
    let left: f64 = state.wheels[..STATIONS]
        .iter()
        .map(|wheel| wheel.ground_force_n)
        .sum();
    assert!(
        ((left - WEIGHT_N / 2.0) / WEIGHT_N).abs() < 0.01,
        "left {left}"
    );
    let expected = mean_pressure_pa();
    for wheel in &state.wheels {
        assert!(
            ((wheel.ground_pressure_pa - expected) / expected).abs() < 0.01,
            "{} of {expected}",
            wheel.ground_pressure_pa
        );
    }
    // It holds still, to the bit.
    let before = hash(&sim);
    sim.step(120);
    assert_eq!(hash(&sim), before);
}

#[test]
fn a_tracked_vehicle_does_not_pivot_under_half_the_moment_its_bands_resist() {
    // Oracle 2. The two bands resist a turning moment with friction over their whole
    // length: `mu W L / 4` at a uniform pressure, 247 kN.m here. An excavator swinging its
    // arm reacts on its undercarriage with such a moment. At half of it, with the brakes
    // on, for ten seconds, the vehicle turns under 0.2 degrees and its centre moves under
    // 2 cm: the bands' shear builds over millimetres and holds.
    let (mut sim, tracked) = sim_of([true, true]);
    sim.set_vehicle_input(
        tracked,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(120);
    let before = sim.rigid_body(tracked).unwrap().position;
    let heading = heading_deg(&sim, tracked);
    for _ in 0..600 {
        yaw_torque(&mut sim, tracked, 0.5 * resisting_moment_nm());
        sim.step(1);
    }
    let after = sim.rigid_body(tracked).unwrap().position;
    let turned = (heading_deg(&sim, tracked) - heading).abs();
    let moved = (0..3)
        .map(|axis| (after[axis] - before[axis]) * (after[axis] - before[axis]))
        .sum::<f64>()
        .sqrt();
    assert!(
        turned < 0.2,
        "turned {turned} degrees under half the resistance"
    );
    assert!(moved < 0.02, "moved {moved} m under half the resistance");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_tracked_vehicle_turns_under_a_moment_over_what_its_bands_resist() {
    // Oracle 2, the other side of it. At 150 percent of `mu W L / 4` the bands slide: the
    // excess, 371 - 237 kN.m, turns 85 000 kg.m^2 at 1.6 rad/s^2, so in a second it has
    // turned by tens of degrees, where at half it turned by a tenth of one.
    let (mut sim, tracked) = sim_of([true, true]);
    sim.set_vehicle_input(
        tracked,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(120);
    let heading = heading_deg(&sim, tracked);
    for _ in 0..60 {
        yaw_torque(&mut sim, tracked, 1.5 * resisting_moment_nm());
        sim.step(1);
    }
    let turned = (heading_deg(&sim, tracked) - heading).abs();
    assert!(
        turned > 10.0,
        "turned {turned} degrees in a second at 150 percent"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn equal_sprocket_speeds_drive_a_tracked_vehicle_straight() {
    // Oracle 3. Both bands driven alike, the steering asking nothing: the vehicle goes
    // straight. Over 50 m the heading drifts under half a degree. (The engine's 195 kN
    // less the rolling resistance, 4.4 kN, bring it there at 13.6 m/s.)
    let (mut sim, tracked) = sim_of([true, true]);
    sim.set_vehicle_input(
        tracked,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    let start = sim.rigid_body(tracked).unwrap().position;
    let mut ticks = 0;
    loop {
        sim.step(1);
        ticks += 1;
        let now = sim.rigid_body(tracked).unwrap().position;
        if (now[2] - start[2]).abs() >= 50.0 || ticks > 1800 {
            break;
        }
    }
    let now = sim.rigid_body(tracked).unwrap().position;
    assert!(
        (now[2] - start[2]).abs() >= 50.0,
        "went {:?} in {ticks} ticks",
        now[2] - start[2]
    );
    let drifted = heading_deg(&sim, tracked).abs();
    assert!(drifted < 0.5, "drifted {drifted} degrees");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// Within how much of the kinematic turn rate a skid turn must agree: the share of the
/// driven band's sprocket speed it loses to slip. Measured before this was pinned: 2.9
/// percent over the first two seconds of the turn (below, printed by the test).
const SKID_TURN_SLIP_MAX: f64 = 0.10;

#[test]
fn a_skid_turn_swings_about_the_stopped_band_at_v_over_b() {
    // Oracle 4. Only the right band is driven; the steering asks for a full turn left, which
    // brakes the left band. The vehicle turns about the stopped band: the kinematic rate is
    // the driven band's speed over the gauge, `v / B`, and the sprocket's speed over the
    // gauge less the band's slip gives the rate measured.
    let (mut sim, tracked) = sim_of([false, true]);
    sim.set_vehicle_input(
        tracked,
        VehicleInput {
            throttle: 1.0,
            steer: 1.0,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(30);
    // Two seconds of the turn, read every tick: the turning rate, each band's sprocket
    // speed and where the vehicle's centre goes.
    let sprocket = |wheels: &[gamecraft_sim::WheelState]| -> f64 {
        wheels
            .iter()
            .map(|wheel| wheel.spin_rad_s * SPROCKET_M)
            .sum::<f64>()
            / wheels.len() as f64
    };
    let (mut rates, mut slips, mut still, mut centres) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for _ in 0..120 {
        sim.step(1);
        let state = sim.vehicle(tracked).unwrap();
        let rate = state.yaw_rate_dps.to_radians();
        let driven = sprocket(&state.wheels[STATIONS..]);
        rates.push(rate);
        slips.push(1.0 - rate * GAUGE_M / driven);
        still.push(sprocket(&state.wheels[..STATIONS]));
        centres.push(state.speed_mps);
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let rate = mean(&rates);
    let slip = mean(&slips);
    eprintln!(
        "skid turn: rate {rate} rad/s; the driven band's sprocket {} m/s and {} m/s over the \
         ground; slip {slip}; the stopped band's sprocket {} m/s; the centre {} m/s",
        rate * GAUGE_M / (1.0 - slip),
        rate * GAUGE_M,
        mean(&still),
        mean(&centres)
    );
    assert!(rate > 0.0, "it did not turn: {rate} rad/s");
    assert!(
        slip < SKID_TURN_SLIP_MAX && slip > -0.02,
        "the turn rate is {rate} rad/s: slip {slip}"
    );
    // It turns about the stopped band: its centre moves at the kinematic rate over half the
    // gauge, `rate x B / 2`, and the stopped band's sprocket stands still.
    let state = sim.vehicle(tracked).unwrap();
    let centre = state.speed_mps;
    assert!(
        (centre - rate * GAUGE_M / 2.0).abs() < 0.3 * rate * GAUGE_M / 2.0,
        "centre {centre} m/s against {}",
        rate * GAUGE_M / 2.0
    );
    for wheel in &state.wheels[..STATIONS] {
        assert!(
            wheel.spin_rad_s.abs() < 0.05,
            "the stopped band turns: {wheel:?}"
        );
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn two_runs_of_a_tracked_vehicle_give_the_same_hash() {
    // Oracle 6. Drive, skid-steer and brake: two runs end on the same hash, tick by tick.
    let run = || {
        let (mut sim, tracked) = sim_of([true, true]);
        sim.set_vehicle_input(
            tracked,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
        let mut seen = Vec::new();
        for step in 0..240 {
            if step == 120 {
                sim.set_vehicle_input(
                    tracked,
                    VehicleInput {
                        throttle: 0.5,
                        steer: 0.6,
                        ..VehicleInput::ZERO
                    },
                )
                .unwrap();
            }
            if step == 180 {
                sim.set_vehicle_input(
                    tracked,
                    VehicleInput {
                        throttle: 0.0,
                        brake: 1.0,
                        steer: 0.0,
                        ..VehicleInput::ZERO
                    },
                )
                .unwrap();
            }
            sim.step(1);
            seen.push(hash(&sim));
        }
        seen
    };
    assert_eq!(run(), run());
}
