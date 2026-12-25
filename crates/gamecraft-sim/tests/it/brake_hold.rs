//! A vehicle on its brakes stands still on its tyres alone
//! (`docs/design/vehicle-dynamics.md`, *A braked tyre holds its place*).
//!
//! A car of 1.2 t, a truck of 12 t and a machine of 28 t, each one body on four tyres,
//! stand along and across slopes of 5, 10 and 20 degrees for a minute, once on the parking
//! brake and once with a foot on the brake and a hand on the handbrake. Whatever is asserted
//! of them, the ground touches nothing but their tyres: a machine that rests on its belly
//! stands still for another reason.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::fmt::Write as _;

use gamecraft_math::{Orientation, Portable};
use gamecraft_sim::{Sim, VehicleInput};
use gamecraft_world::limits::{TYRE_LONGITUDINAL_SHAPE_DEFAULT, TYRE_SLIP_STIFFNESS_DEFAULT};
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

const G: f64 = 9.81;
const TICKS_A_SECOND: u32 = 60;
/// How long a vehicle has to settle on its springs, seconds.
const SETTLE_S: u32 = 2;
/// How long it is watched from when it was set down, seconds.
const WATCHED_S: u32 = 60;
/// How far it may move after it settled, in all, metres.
const MOVED_M: f64 = 0.001;
/// The vehicle, and the house on its ring where there is one.
const VEHICLE: EntityId = EntityId(1);
const HOUSE: EntityId = EntityId(2);

/// A vehicle of the tests: one box on four tyres.
#[derive(Clone, Copy)]
struct Rig {
    name: &'static str,
    mass_kg: f64,
    size: [f64; 3],
    /// Where its wheels hang: to the side, up from the box's base, and along.
    mount: [f64; 3],
    radius_m: f64,
    /// Newtons per metre and newtons per metre a second, for each kilogram of the body.
    spring: f64,
    damper: f64,
    wheel_kg: f64,
    tyre_kpa: f64,
    tyre_width_m: f64,
    cornering_n_per_rad: f64,
    friction: f64,
    /// The lengthways force for each unit of slip and each newton of load.
    slip_stiffness: f64,
    brake_nm: f64,
    substeps: u32,
}

const CAR: Rig = Rig {
    name: "car",
    mass_kg: 1200.0,
    size: [1.8, 0.6, 4.0],
    mount: [0.8, 0.2, 1.3],
    radius_m: 0.35,
    spring: 30.0,
    damper: 3.0,
    wheel_kg: 20.0,
    tyre_kpa: 220.0,
    tyre_width_m: 0.205,
    cornering_n_per_rad: 46_000.0,
    friction: 1.0,
    slip_stiffness: TYRE_SLIP_STIFFNESS_DEFAULT,
    brake_nm: 3000.0,
    substeps: 8,
};
const TRUCK: Rig = Rig {
    name: "truck",
    mass_kg: 12_000.0,
    size: [2.4, 1.0, 6.0],
    mount: [1.1, 0.3, 2.0],
    radius_m: 0.5,
    spring: 30.0,
    damper: 4.0,
    wheel_kg: 120.0,
    tyre_kpa: 700.0,
    tyre_width_m: 0.3,
    cornering_n_per_rad: 250_000.0,
    friction: 1.0,
    slip_stiffness: TYRE_SLIP_STIFFNESS_DEFAULT,
    brake_nm: 30_000.0,
    substeps: 16,
};
const MACHINE: Rig = Rig {
    name: "machine",
    mass_kg: 28_000.0,
    size: [2.6, 1.1, 4.6],
    mount: [1.9, 0.45, 1.8],
    radius_m: 0.5,
    spring: 40.0,
    damper: 5.7,
    wheel_kg: 270.0,
    tyre_kpa: 800.0,
    tyre_width_m: 0.4,
    cornering_n_per_rad: 700_000.0,
    friction: 1.0,
    slip_stiffness: TYRE_SLIP_STIFFNESS_DEFAULT,
    brake_nm: 90_000.0,
    substeps: 16,
};

/// How the ground falls away under the vehicle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Along,
    Across,
}

/// What holds the vehicle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    /// Nobody drives it: its parking brake is on.
    ParkingBrake,
    /// Its brake and its handbrake are held.
    Pedals,
}

/// The brake and the handbrake at full.
const PEDALS: VehicleInput = VehicleInput {
    brake: 1.0,
    handbrake: 1.0,
    ..VehicleInput::ZERO
};

impl Rig {
    /// The vehicle's entity, with nothing but its tyres to hold it back, its wheels touching level ground with their springs loose where
    /// its position is `ground_m` over the ground.
    fn entity(&self) -> Value {
        let [x, y, z] = self.mount;
        let wheel = |x: f64, z: f64| {
            json!({"position": [x, y, z], "radius_m": self.radius_m, "stiffness": self.spring,
                "damping": self.damper, "drive": true, "wheel_mass_kg": self.wheel_kg,
                "tyre_pressure_kpa": self.tyre_kpa, "tyre_width_m": self.tyre_width_m,
                "tyre_sidewall_m": 0.4 * self.radius_m, "peak_friction": self.friction,
                "slip_stiffness": self.slip_stiffness,
                "reference_load_n": self.mass_kg * G / 4.0,
                "cornering_stiffness_n_per_rad": self.cornering_n_per_rad})
        };
        json!({"id": 1, "name": self.name, "position": [0.0, 0.0, 0.0], "components": [
            {"type": "shape", "kind": "box", "size": self.size},
            {"type": "body", "mass_kg": self.mass_kg,
             "centre_of_mass_offset_m": [0.0, -0.25 * self.size[1], 0.0]},
            {"type": "vehicle", "wheel_substeps": self.substeps, "rolling_resistance": 0.0, "drag": 0.0,
             "wheels": [wheel(-x, -z), wheel(x, -z), wheel(-x, z), wheel(x, z)],
             "brakes": {"torque_nm": self.brake_nm, "bias": 0.5, "front_wheels": [0, 1],
                        "handbrake_wheels": [2, 3], "handbrake_torque_nm": self.brake_nm}},
        ]})
    }

    /// How high the vehicle's base stands over the ground with its springs loose, metres: the
    /// strut's rest length is the engine's default, 0.3 m.
    fn stands_m(&self) -> f64 {
        0.3 + self.radius_m - self.mount[1]
    }

    /// `parts` set down on a plane that falls `slope_deg` along the vehicle, its nose down
    /// it, or across it, their positions given over level ground.
    fn on_slope(&self, mut parts: Vec<Value>, slope_deg: f64, way: Way) -> World {
        let (pitch, roll) = match way {
            Way::Along => (-slope_deg, 0.0),
            Way::Across => (0.0, slope_deg),
        };
        let turned = Orientation {
            yaw_deg: 0.0,
            pitch_deg: pitch,
            roll_deg: roll,
        };
        let up = turned.turn([0.0, 1.0, 0.0]);
        for part in &mut parts {
            let at: Vec<f64> = serde_json::from_value(part["position"].clone()).unwrap();
            let at = turned.turn([at[0], at[1] + self.stands_m(), at[2]]);
            part["position"] = json!(at);
            part["pitch_deg"] = json!(pitch);
            part["roll_deg"] = json!(roll);
        }
        const CELLS: u32 = 64;
        let side_m = 2.0 * f64::from(CELLS);
        let along = |k: u32| 2.0 * f64::from(k) - side_m / 2.0;
        let heights: Vec<f64> = (0..=CELLS)
            .flat_map(|row| (0..=CELLS).map(move |col| (row, col)))
            .map(|(row, col)| -(up[0] * along(col) + up[2] * along(row)) / up[1])
            .collect();
        let mut document: Value =
            serde_json::from_str(&World::new("brake-hold", 7).to_json().unwrap()).unwrap();
        document["next_entity_id"] = json!(100);
        document["physics"] = json!({"layers": ["machine"]});
        document["entities"] = json!(parts);
        document["terrain"] = json!({"size_m": side_m, "cell_m": 2.0, "source":
            {"kind": "grid", "cols": CELLS + 1, "rows": CELLS + 1, "heights": heights}});
        World::from_json(&document.to_string()).unwrap()
    }
}

/// `world`'s vehicle, held `by` its brakes from before the first tick.
fn braked(world: World, by: By) -> Sim {
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    match by {
        By::ParkingBrake => sim.set_parking_brake(VEHICLE, true).unwrap(),
        By::Pedals => sim.set_vehicle_input(VEHICLE, PEDALS).unwrap(),
    }
    sim
}

/// What of the vehicle touches the ground beside its tyres: its body, or a wheel in the air.
fn off_its_tyres(sim: &Sim) -> bool {
    sim.physics()
        .touching()
        .iter()
        .any(|touch| touch.b.is_none())
        || !sim
            .vehicle(VEHICLE)
            .unwrap()
            .wheels
            .iter()
            .all(|wheel| wheel.contact)
}

fn position(sim: &Sim) -> [f64; 3] {
    sim.physics().pose(VEHICLE).unwrap().position
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f64>()
        .sqrt()
}

/// What a vehicle did over [`WATCHED_S`].
struct Stood {
    /// The farthest it was from where it had settled, metres.
    moved_m: f64,
    /// The largest range of its position, metres, in the first five seconds after it had
    /// settled and in the last five.
    rocked_m: [f64; 2],
    off_its_tyres: u32,
    asleep: bool,
}

fn watch(sim: &mut Sim) -> Stood {
    sim.step(SETTLE_S * TICKS_A_SECOND);
    let settled = position(sim);
    let mut stood = Stood {
        moved_m: 0.0,
        rocked_m: [0.0; 2],
        off_its_tyres: 0,
        asleep: false,
    };
    let ticks = (WATCHED_S - SETTLE_S) * TICKS_A_SECOND;
    let window = 5 * TICKS_A_SECOND;
    let mut ranges = [[(f64::INFINITY, f64::NEG_INFINITY); 3]; 2];
    for tick in 0..ticks {
        sim.step(1);
        let now = position(sim);
        stood.moved_m = stood.moved_m.max(far(now, settled));
        stood.off_its_tyres += u32::from(off_its_tyres(sim));
        for (at, seen) in [(0, tick < window), (1, tick + window >= ticks)] {
            if seen {
                for (range, now) in ranges[at].iter_mut().zip(now) {
                    *range = (range.0.min(now), range.1.max(now));
                }
            }
        }
    }
    stood.rocked_m = ranges.map(|range| range.iter().map(|(a, b)| b - a).fold(0.0, f64::max));
    stood.asleep = sim.physics().is_sleeping(VEHICLE).unwrap();
    stood
}

/// `rig` on every slope, held `by` its brakes: what is wrong with how it stands.
fn stands_on_every_slope(rig: Rig, by: By) {
    let mut wrong = String::new();
    for slope_deg in [5.0, 10.0, 20.0] {
        for way in [Way::Along, Way::Across] {
            let mut sim = braked(rig.on_slope(vec![rig.entity()], slope_deg, way), by);
            let stood = watch(&mut sim);
            println!(
                "{} {slope_deg} deg {way:?} {by:?}: moved {:.4} mm, rocked {:.6} then {:.6} mm, \
                 off its tyres {} ticks, asleep {}",
                rig.name,
                stood.moved_m * 1000.0,
                stood.rocked_m[0] * 1000.0,
                stood.rocked_m[1] * 1000.0,
                stood.off_its_tyres,
                stood.asleep
            );
            let mut say = |what: String| {
                writeln!(wrong, "{} on {slope_deg} deg {way:?}: {what}", rig.name).unwrap();
            };
            if stood.off_its_tyres > 0 {
                say(format!("off its tyres in {} ticks", stood.off_its_tyres));
            }
            if stood.moved_m >= MOVED_M {
                say(format!("moved {} m", stood.moved_m));
            }
            // It dies out: less than a micrometre is left of it.
            if stood.rocked_m[1] > 1.0e-6 {
                say(format!("still rocks by {} m", stood.rocked_m[1]));
            }
            // A foot on the pedal keeps a vehicle awake: `body_sleep.rs`.
            if by == By::ParkingBrake && !stood.asleep {
                say("never slept".into());
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

#[test]
fn a_parked_car_stands_still_on_a_slope() {
    stands_on_every_slope(CAR, By::ParkingBrake);
}

#[test]
fn a_parked_truck_stands_still_on_a_slope() {
    stands_on_every_slope(TRUCK, By::ParkingBrake);
}

#[test]
fn a_parked_machine_stands_still_on_a_slope() {
    stands_on_every_slope(MACHINE, By::ParkingBrake);
}

#[test]
fn a_car_on_its_pedals_stands_still_on_a_slope() {
    stands_on_every_slope(CAR, By::Pedals);
}

#[test]
fn a_truck_on_its_pedals_stands_still_on_a_slope() {
    stands_on_every_slope(TRUCK, By::Pedals);
}

#[test]
fn a_machine_on_its_pedals_stands_still_on_a_slope() {
    stands_on_every_slope(MACHINE, By::Pedals);
}

/// The share of its peak a tyre of friction `mu` keeps in a slide with its wheel locked: its
/// lengthways curve at a slip of -1.
fn slide_share(mu: f64) -> f64 {
    let shape = TYRE_LONGITUDINAL_SHAPE_DEFAULT;
    let stiffness = TYRE_SLIP_STIFFNESS_DEFAULT / (shape * mu);
    (shape * stiffness.patan()).psin()
}

/// How fast the vehicle goes after `ticks`, and in how many of them it was off its tyres.
fn speed_after(sim: &mut Sim, ticks: u32) -> (f64, u32) {
    let mut off = 0;
    for _ in 0..ticks {
        sim.step(1);
        off += u32::from(off_its_tyres(sim));
    }
    let v = sim.rigid_body(VEHICLE).unwrap().velocity_mps;
    ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(), off)
}

#[test]
fn past_its_friction_a_braked_vehicle_slides_as_the_closed_form_says() {
    const MU: f64 = 0.3;
    const SLOPE_DEG: f64 = 20.0;
    let angle = SLOPE_DEG.to_radians();
    let mut wrong = String::new();
    for rig in [CAR, TRUCK, MACHINE] {
        // The weight of the wheels presses on their tyres, and neither pulls nor is moved
        // along the ground in the wheel model: the tyres hold that much more.
        let pressed = 1.0 + 4.0 * rig.wheel_kg / rig.mass_kg;
        let form = G * (angle.psin() - pressed * slide_share(MU) * MU * angle.pcos());
        for by in [By::ParkingBrake, By::Pedals] {
            let rig = Rig {
                friction: MU,
                ..rig
            };
            let mut sim = braked(rig.on_slope(vec![rig.entity()], SLOPE_DEG, Way::Along), by);
            // From where its slip is a slide's: a tyre reads its slip against a metre a
            // second below that.
            let (before, _) = speed_after(&mut sim, 120);
            let (after, off) = speed_after(&mut sim, 60);
            let slid = after - before;
            println!(
                "{} {by:?} slides at {slid:.4} m/s2 from {before:.3} m/s, {form:.4} by the \
                 closed form, off its tyres {off}",
                rig.name
            );
            if (slid / form - 1.0).abs() > 0.02 || before < 1.0 || off > 0 {
                writeln!(wrong, "{} {by:?}: {slid} for {form}, off {off}", rig.name).unwrap();
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The machine's undercarriage with a mass of 5 t on a ring over it, 1.5 m out, driven with
/// 150 kN m.
fn with_a_house(slope_deg: f64) -> World {
    let rig = Rig {
        mass_kg: 12_000.0,
        spring: 40.0 * 28.0 / 12.0,
        damper: 5.7 * 28.0 / 12.0,
        ..MACHINE
    };
    let mut under = rig.entity();
    under["components"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "collision", "layer": "machine", "collides_with": ["default"]}));
    let house = json!({"id": 2, "name": "House", "position": [0.0, rig.size[1], 0.0],
        "components": [
        {"type": "shape", "kind": "box", "size": [2.6, 1.0, 3.4]},
        {"type": "body", "mass_kg": 5000.0, "centre_of_mass_offset_m": [0.0, 0.0, 1.5]},
        {"type": "collision", "layer": "machine", "collides_with": []},
        {"type": "joint", "kind": "revolute", "axis": [0.0, 1.0, 0.0],
         "limits_deg": [-180.0, 180.0],
         "actuator": {"speed_dps": 40.0, "max_torque_nm": 150_000.0},
         "other": 1, "anchor": [0.0, 0.0, 0.0], "other_anchor": [0.0, rig.size[1], 0.0]},
    ]});
    rig.on_slope(vec![under, house], slope_deg, Way::Across)
}

/// Which way the undercarriage is turned about its own up from `from`, degrees.
fn turned_deg(sim: &Sim, from: [f64; 4]) -> f64 {
    let [x, y, z, w] = sim.physics().pose(VEHICLE).unwrap().rotation;
    let [a, b, c, d] = from;
    // The y and w of `from` inverse times now.
    let turn_y = d * y - b * w - (c * x - a * z);
    let turn_w = d * w + a * x + b * y + c * z;
    2.0 * turn_y.patan2(turn_w).to_degrees()
}

#[test]
fn a_braked_undercarriage_gives_under_a_swinging_house_and_comes_back() {
    let mut wrong = String::new();
    for slope_deg in [0.0, 5.0] {
        for by in [By::ParkingBrake, By::Pedals] {
            let mut sim = braked(with_a_house(slope_deg), by);
            sim.step(300);
            let stood = sim.physics().pose(VEHICLE).unwrap();
            let (mut most, mut stops, mut off) = (0.0_f64, 0, 0);
            let mut before = [stood.rotation; 2];
            for target in [90.0, 0.0] {
                sim.set_actuator_targets(VEHICLE, [(HOUSE, target)].into())
                    .unwrap();
                for _ in 0..300 {
                    sim.step(1);
                    let now = sim.physics().pose(VEHICLE).unwrap().rotation;
                    most = most.max(turned_deg(&sim, stood.rotation).abs());
                    // Held and let go: still to the bit for a tick right after one in which
                    // it moved, while the house still swings.
                    let house = sim.actuator(HOUSE).unwrap();
                    let swings = (house.position - house.target).abs() > 5.0;
                    stops += u32::from(swings && now == before[1] && before[1] != before[0]);
                    before = [before[1], now];
                    off += u32::from(off_its_tyres(&sim));
                }
            }
            sim.step(300);
            let left = turned_deg(&sim, stood.rotation);
            let moved = far(position(&sim), stood.position);
            println!(
                "house at {slope_deg} deg {by:?}: turned {most:.5} deg at most, {left:.6} left, \
                 moved {:.4} mm, held and let go {stops} times, off its tyres {off}, asleep {}",
                moved * 1000.0,
                sim.physics().is_sleeping(VEHICLE).unwrap()
            );
            // The tyres give a little and never slide: 150 kN m on the least of what they
            // hold, their springs across alone, 1.8 m from the ring, is 0.05 deg.
            if !(1.0e-4..0.1).contains(&most)
                || left.abs() > 0.005
                || moved > MOVED_M
                || stops > 0
                || off > 0
            {
                writeln!(
                    wrong,
                    "{slope_deg} deg {by:?}: turned {most}, left {left}, moved {moved}, held and \
                     let go {stops}, off {off}"
                )
                .unwrap();
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Fifty machines in a row across the slope, on the parking brake or on their pedals: how
/// many ticks a second the simulation makes while they stand awake, and once they sleep.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn measure_fifty_braked_machines() {
    for by in [By::ParkingBrake, By::Pedals] {
        let machine = MACHINE.entity();
        let machines = (0..50_u32)
            .map(|k| {
                let mut machine = machine.clone();
                machine["id"] = json!(k + 1);
                machine["position"] = json!([
                    f64::from(k % 5) * 8.0 - 16.0,
                    0.0,
                    f64::from(k / 5) * 8.0 - 36.0
                ]);
                machine
            })
            .collect();
        let world = MACHINE.on_slope(machines, 5.0, Way::Across);
        let mut sim = braked(world, by);
        for k in 2..=50 {
            match by {
                By::ParkingBrake => sim.set_parking_brake(EntityId(k), true).unwrap(),
                By::Pedals => sim.set_vehicle_input(EntityId(k), PEDALS).unwrap(),
            }
        }
        for what in ["settling", "after 10 s"] {
            let start = std::time::Instant::now();
            sim.step(600);
            println!(
                "FIFTY {by:?} {what}: {:.0} ticks a second, {} bodies awake",
                600.0 / start.elapsed().as_secs_f64(),
                sim.tick_work().physics.awake_bodies
            );
        }
    }
}

/// The measurement that found why a heavy vehicle rocked and crept: how the machine stands
/// for other slip springs and substeps, and what it does tick by tick.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn measure_what_a_braked_machine_does() {
    for slip_stiffness in [2.5, 5.0, 10.0, 20.0] {
        for substeps in [8, 16, 32] {
            let rig = Rig {
                slip_stiffness,
                substeps,
                ..MACHINE
            };
            let k = slip_stiffness * rig.mass_kg * G / 4.0 / 0.05;
            let world = rig.on_slope(vec![rig.entity()], 10.0, Way::Along);
            let Ok(sim) = Sim::new(world) else { continue };
            drop(sim);
            let world = rig.on_slope(vec![rig.entity()], 10.0, Way::Along);
            let stood = watch(&mut braked(world, By::Pedals));
            println!(
                "MEASURE slip stiffness {slip_stiffness}, {substeps} substeps: spring times \
                 substep {:.0} N s/m, moved {:.3} mm, rocked {:.5} then {:.5} mm, off {}",
                k / 60.0 / f64::from(substeps),
                stood.moved_m * 1000.0,
                stood.rocked_m[0] * 1000.0,
                stood.rocked_m[1] * 1000.0,
                stood.off_its_tyres
            );
        }
    }
    let mut sim = braked(
        MACHINE.on_slope(vec![MACHINE.entity()], 10.0, Way::Along),
        By::Pedals,
    );
    for tick in 0..660_u32 {
        sim.step(1);
        if !(40..620).contains(&tick) {
            let v = sim.rigid_body(VEHICLE).unwrap().velocity_mps;
            let state = sim.vehicle(VEHICLE).unwrap();
            let [x, y, z] = position(&sim);
            print!(
                "TRACE {tick} at {x:.6} {y:.6} {z:.6} v {:.6} {:.6}",
                v[1], v[2]
            );
            for wheel in &state.wheels {
                print!(
                    " | {:.0} N, {:.0} N along, spin {:.5}",
                    wheel.ground_force_n, wheel.longitudinal_force_n, wheel.spin_rad_s
                );
            }
            println!();
        }
    }
}
