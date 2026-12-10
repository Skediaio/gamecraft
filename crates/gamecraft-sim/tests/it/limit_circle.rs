//! The limit circle as an oracle (`docs/design/vehicle-dynamics.md`, step 2, *Oracles*): the
//! whole car stays inside what its tyres' peaks allow, and how far a skid pad takes it is
//! measured against the closed form of those peaks.
//!
//! The car is towed: a controller pushes it along the way it goes, as a cable would, so that
//! no tyre force is spent on gaining speed and the lateral grip is the tyres' alone. What a
//! tick measures of the body comes from its velocity, less the push, the air's drag and the
//! ground's rolling resistance: the tyres' own.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::VecDeque;

use crate::common;
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_sim::vehicle_dynamics::SLIP_SPEED_MIN_MPS;
use gamecraft_sim::{DT, GRAVITY_MPS2, Sim, VehicleInput};
use gamecraft_world::limits::{
    TYRE_LOAD_SENSITIVITY_DEFAULT, TYRE_PEAK_FRICTION_DEFAULT, TYRE_REFERENCE_LOAD_DEFAULT_N,
    VEHICLE_DRAG_DEFAULT, VEHICLE_MAX_STEER_DEFAULT_DEG, WHEEL_MASS_DEFAULT_KG,
};
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Material, Shape, ShapeKind, Surface, Vehicle, Wheel,
};

const TRACE: bool = false;

const MASS_KG: f64 = 1200.0;
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const WHEELBASE_M: f64 = 2.6;
const TRACK_M: f64 = 1.6;
/// A wheel as light as the model's fence takes (the stored slip of its tyre would ring on
/// one under about 6.4 kg at the vehicle's substeps). What the step makes of the wheels' own
/// weight shows in the difference between this and the default.
const LIGHT_WHEEL_KG: f64 = 8.0;
const DEFAULT_BRAKE_N: f64 = 10_000.0;
const LOCKING_BRAKE_N: f64 = 40_000.0;
const STEER_DEG: f64 = 5.0;
const WINDOW: u32 = 60;
const RAMP_SPEED_SHARE: f64 = 0.02;
const APPROACH_MPS2: f64 = 0.5;
const TOW_MAX_MPS2: f64 = 2.0;
/// How far the path's radius may leave the one the car held where its tyres hardly slipped.
const WIDE: f64 = 0.05;
const TIGHT: f64 = 0.05;
const MAX_TICKS: u32 = 40_000;

/// How far a skid pad's limit may lie from the closed form of its tyres' limit.
const WITHIN: f64 = 0.10;
/// The most any tick's acceleration may ask of the circle of the loads it carried.
const OVER_CIRCLE: f64 = 0.05;
/// How far the radius a skid pad holds may lie from the one its steering gives.
const KEPT_RADIUS: f64 = 0.02;
/// How much less of the turn the strongest brake keeps than a gentle one, at least.
const DROPS: f64 = 0.02;
/// The lowest lateral acceleration, m/s^2, whose steady second counts in a turn: below it
/// the load moved is under a hundred newtons, and the few newtons the form leaves out
/// (the body's roll is small, but not nothing) weigh more in it.
const TURN_READS_FROM_MPS2: f64 = 0.3;
/// How far the load a steady turn moves to its outer wheels may lie from the closed form.
const OFF_CLOSED_FORM: f64 = 0.03;

fn car(world: &mut gamecraft_world::World, brake_force_n: f64, wheel_mass_kg: f64) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        tyre_pressure_kpa: Some(220.0),
        wheel_mass_kg: Some(wheel_mass_kg),
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        tyre_pressure_kpa: Some(220.0),
        wheel_mass_kg: Some(wheel_mass_kg),
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, REST_M + RADIUS_M, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    brake_force_n,
                    drag: VEHICLE_DRAG_DEFAULT,
                    ..Vehicle::on(vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)])
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn world_of(material: &str) -> (gamecraft_world::World, Surface) {
    let mut world = common::flat_world(0.0);
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.material = Some(material.to_owned());
    }
    let surface = Surface::named(material).unwrap();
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
    (world, surface)
}

/// A tyre's peak at a load, from the tyre's data: its peak friction at the reference load,
/// less its load sensitivity for each unit the load is over the reference, times the load;
/// on a surface, the share it leaves of it.
fn peak_n(load_n: f64, share: f64) -> f64 {
    let over = load_n / TYRE_REFERENCE_LOAD_DEFAULT_N - 1.0;
    share * TYRE_PEAK_FRICTION_DEFAULT * (1.0 - TYRE_LOAD_SENSITIVITY_DEFAULT * over) * load_n
}

/// The car's circle at the loads its wheels carry: the four tyres' peaks over the mass their
/// forces move, the body's.
fn circle_mps2(loads: [f64; 4], share: f64) -> f64 {
    loads.iter().map(|&load| peak_n(load, share)).sum::<f64>() / MASS_KG
}

/// The load each outer wheel gains, and each inner one loses, in a steady turn, by the closed
/// form: the body's mass at its lateral acceleration `a`, at the height of its centre of mass,
/// and its weight leaning as the body rolls `roll` radians, over the two sides of the track.
/// The body leans over its tyres' contacts, where its tyres' grip enters it, so its centre of
/// mass stands `h sin(roll)` outboard of them. The body's mass only: the wheels hang from it,
/// and their weight is in what they carry at rest.
fn load_moved_n(a: f64, roll_rad: f64, com_height_m: f64) -> f64 {
    MASS_KG * com_height_m * (a + GRAVITY_MPS2 * roll_rad.psin()) / (2.0 * TRACK_M)
}

/// The radius the steering gives, where the tyres do not slip: the wheelbase over the
/// tangent of the steer.
fn steering_radius_m() -> f64 {
    WHEELBASE_M / deg_to_rad(STEER_DEG).ptan()
}

/// What one tick of the car measured.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    speed_mps: f64,
    /// The way the body goes, radians: 0 along the z axis it starts on, growing to its left.
    heading_rad: f64,
    /// The body's horizontal acceleration over the tick, from its velocity, less the push,
    /// the air's drag and the ground's rolling resistance: the tyres' alone, on the world
    /// axes (x, z).
    accel: [f64; 2],
    /// What the tyres' peaks at the loads they carried the tick before allowed, m/s^2.
    circle_mps2: f64,
    /// The sum of what the four tyres gave, whatever their directions, over the body's mass.
    forces_mps2: f64,
    /// The same acceleration along the car's facing and towards its left before the step.
    long_mps2: f64,
    side_mps2: f64,
    /// How far the body rolls off the vertical, radians, whichever way.
    roll_rad: f64,
}

/// The default car on a flat pad of `material`, stepped tick by tick.
struct Run {
    sim: Sim,
    car: EntityId,
    velocity: [f64; 3],
    heading_rad: f64,
    /// Where the body's centre of mass was after the step before.
    centre_before: [f64; 3],
    /// The air's drag of the vehicle's spec and the rolling resistance of the surface under
    /// its wheels: what the step holds the body back with outside its tyres.
    drag: f64,
    rolling_resistance: f64,
    circle_mps2: f64,
    /// The circle of the wheels' loads at rest.
    rest_circle_mps2: f64,
    share: f64,
    mass_kg: f64,
    com_height_m: f64,
    /// The most the body's horizontal acceleration asked of the circle, a share of it, over
    /// the ticks the car rolled at.
    most_of_circle: f64,
}

impl Run {
    fn new(material: &str, brake_force_n: f64, wheel_mass_kg: f64) -> Run {
        let (mut world, surface) = world_of(material);
        let car = car(&mut world, brake_force_n, wheel_mass_kg);
        let mut sim = Sim::new(world).unwrap();
        sim.step(180);
        let state = sim.vehicle(car).unwrap();
        let loads: [f64; 4] = std::array::from_fn(|i| state.wheels[i].ground_force_n);
        let share = state.wheels[0].grip;
        assert!(
            state
                .wheels
                .iter()
                .all(|wheel| wheel.contact && (wheel.grip - share).abs() < 1.0e-12),
            "{state:?}"
        );
        let rigid = sim.rigid_body(car).unwrap();
        let rest_circle_mps2 = circle_mps2(loads, share);
        Run {
            sim,
            car,
            velocity: rigid.velocity_mps,
            heading_rad: 0.0,
            centre_before: rigid.centre_of_mass,
            drag: VEHICLE_DRAG_DEFAULT,
            rolling_resistance: surface.rolling_resistance.unwrap(),
            circle_mps2: rest_circle_mps2,
            rest_circle_mps2,
            share,
            mass_kg: rigid.mass_kg,
            com_height_m: rigid.centre_of_mass[1],
            most_of_circle: 0.0,
        }
    }

    /// The steering of the skid pad, and the brake as a share of the vehicle's force.
    fn input(&mut self, brake: f64) {
        self.sim
            .set_vehicle_input(
                self.car,
                VehicleInput {
                    steer: STEER_DEG / VEHICLE_MAX_STEER_DEFAULT_DEG,
                    brake,
                    ..VehicleInput::ZERO
                },
            )
            .unwrap();
    }

    /// The car's facing and its left, level with the ground.
    fn axes(&self) -> ([f64; 3], [f64; 3], [f64; 3]) {
        let orientation = self.sim.rigid_body(self.car).unwrap().orientation;
        let level = |v: [f64; 3]| {
            let length = (v[0] * v[0] + v[2] * v[2]).sqrt();
            [v[0] / length, 0.0, v[2] / length]
        };
        (
            level(orientation.turn([0.0, 0.0, -1.0])),
            level(orientation.turn([-1.0, 0.0, 0.0])),
            orientation.turn([0.0, 1.0, 0.0]),
        )
    }

    fn speed_of(v: [f64; 3]) -> f64 {
        (v[0] * v[0] + v[2] * v[2]).sqrt()
    }

    fn speed(&self) -> f64 {
        Self::speed_of(self.sim.rigid_body(self.car).unwrap().velocity_mps)
    }

    /// The way it goes, level with the ground: its facing from a standstill.
    fn direction(&self) -> [f64; 3] {
        let velocity = self.sim.rigid_body(self.car).unwrap().velocity_mps;
        let speed = Self::speed_of(velocity);
        if speed > 0.05 {
            [velocity[0] / speed, 0.0, velocity[2] / speed]
        } else {
            self.axes().0
        }
    }

    /// A push at the centre of mass, given as an acceleration over the tick, then a step.
    fn step(&mut self, push_mps2: [f64; 3]) -> Sample {
        if push_mps2 != [0.0; 3] {
            self.sim
                .impulse_body(
                    self.car,
                    [
                        push_mps2[0] * self.mass_kg * DT,
                        0.0,
                        push_mps2[2] * self.mass_kg * DT,
                    ],
                    [0.0; 3],
                    None,
                )
                .unwrap();
        }
        self.sim.step(1);
        let rigid = self.sim.rigid_body(self.car).unwrap();
        let state = self.sim.vehicle(self.car).unwrap();
        let (facing, left, up) = self.axes();
        // What the step held the body back with outside its tyres goes back out: the air's
        // drag against the way it moved, over the speed squared, and the rolling resistance
        // of its wheels against the way it rolls. Each as the step gives it: one impulse
        // that never stops the motion it is against.
        let centre = rigid.centre_of_mass;
        let moved = [
            (centre[0] - self.centre_before[0]) / DT,
            0.0,
            (centre[2] - self.centre_before[2]) / DT,
        ];
        self.centre_before = centre;
        let moved_speed = Self::speed_of(moved);
        let mut resisting = [0.0; 2];
        if moved_speed > 0.0 {
            let drag = (self.drag * moved_speed * moved_speed / self.mass_kg).min(moved_speed / DT);
            resisting[0] -= drag * moved[0] / moved_speed;
            resisting[1] -= drag * moved[2] / moved_speed;
            if state.wheels.iter().any(|wheel| wheel.contact) && self.rolling_resistance > 0.0 {
                let along = moved[0] * facing[0] + moved[2] * facing[2];
                if along != 0.0 {
                    let rolling = (self.rolling_resistance * GRAVITY_MPS2).min(along.abs() / DT);
                    resisting[0] -= rolling * along.signum() * facing[0];
                    resisting[1] -= rolling * along.signum() * facing[2];
                }
            }
        }
        let mut accel = [0.0; 2];
        for (slot, axis) in [0, 2].into_iter().enumerate() {
            accel[slot] = (rigid.velocity_mps[axis] - self.velocity[axis]) / DT
                - push_mps2[axis]
                - resisting[slot];
        }
        // The way it goes, kept from wrapping: a tick turns it by much less than half a turn.
        let heading = (-rigid.velocity_mps[0]).patan2(-rigid.velocity_mps[2]);
        let mut turn = heading - self.heading_rad.rem_euclid(std::f64::consts::TAU);
        if turn > std::f64::consts::PI {
            turn -= std::f64::consts::TAU;
        } else if turn < -std::f64::consts::PI {
            turn += std::f64::consts::TAU;
        }
        self.heading_rad += turn;
        let total = (accel[0] * accel[0] + accel[1] * accel[1]).sqrt();
        // A tyre reads its slip at no less than a metre a second, so slower than that its
        // forces are not the circle's: the oracle is for the car at speed.
        if Self::speed_of(rigid.velocity_mps) >= SLIP_SPEED_MIN_MPS {
            self.most_of_circle = self.most_of_circle.max(total / self.circle_mps2);
        }
        let forces_mps2 = state
            .wheels
            .iter()
            .map(|wheel| {
                (wheel.longitudinal_force_n * wheel.longitudinal_force_n
                    + wheel.lateral_force_n * wheel.lateral_force_n)
                    .sqrt()
            })
            .sum::<f64>()
            / self.mass_kg;
        let loads: [f64; 4] = std::array::from_fn(|i| state.wheels[i].ground_force_n);
        self.circle_mps2 = circle_mps2(loads, self.share);
        self.velocity = rigid.velocity_mps;
        Sample {
            speed_mps: Self::speed_of(rigid.velocity_mps),
            heading_rad: self.heading_rad,
            accel,
            circle_mps2: self.circle_mps2,
            forces_mps2,
            long_mps2: accel[0] * facing[0] + accel[1] * facing[2],
            side_mps2: accel[0] * left[0] + accel[1] * left[2],
            roll_rad: (up[0] * left[0] + up[1] * left[1] + up[2] * left[2])
                .abs()
                .pasin(),
        }
    }

    /// The wheels' loads and what their tyres gave, a line each.
    fn wheels(&self) -> String {
        self.sim
            .vehicle(self.car)
            .unwrap()
            .wheels
            .iter()
            .enumerate()
            .map(|(index, wheel)| {
                format!(
                    "  w{index}: load {:.0} Fx {:.0} Fy {:.0} kappa {:.3} alpha {:.1} deg skid {:.3} spin {:.1}",
                    wheel.ground_force_n,
                    wheel.longitudinal_force_n,
                    wheel.lateral_force_n,
                    wheel.slip_ratio,
                    wheel.slip_angle.to_degrees(),
                    wheel.skid,
                    wheel.spin_rad_s,
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The lightest load of its two inside wheels (the first and the third), a share of what
    /// each wheel carries at rest: 0 is a wheel in the air.
    fn inside_share(&self, static_load_n: f64) -> f64 {
        let wheels = &self.sim.vehicle(self.car).unwrap().wheels;
        wheels[0].ground_force_n.min(wheels[2].ground_force_n) / static_load_n
    }
}

/// A tow along the car's path, as a cable would pull it: whatever brings its speed to the
/// target, at most [`TOW_MAX_MPS2`]. The tyre forces are not asked for it, so the lateral
/// grip is the tyres' alone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Tow {
    integral: f64,
}

impl Tow {
    fn push(&mut self, run: &Run, target_mps: f64) -> [f64; 3] {
        let error = target_mps - run.speed();
        let wanted = error + self.integral;
        let along = wanted.clamp(-TOW_MAX_MPS2, TOW_MAX_MPS2);
        // No wind-up: the integral only grows while the push is under its limit, and never
        // past what the air and the ground hold the car back with.
        if wanted.abs() < TOW_MAX_MPS2 {
            self.integral = (self.integral + error * DT).clamp(-1.0, 1.0);
        }
        let [x, _, z] = run.direction();
        [x * along, 0.0, z * along]
    }
}

/// What a skid pad measured.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pad {
    /// Its highest steady lateral acceleration: the greatest `v^2/r` of a second that held
    /// the radius, m/s^2.
    limit_mps2: f64,
    /// The speed and the radius of that second.
    speed_mps: f64,
    radius_m: f64,
    /// The radius it held at a tenth of its circle, where the tyres hardly slip.
    held_m: f64,
    /// When it lost the radius, seconds into the run.
    lost_after_s: f64,
    rest_circle_mps2: f64,
    /// The most any tick's acceleration asked of the circle over the whole run.
    most_of_circle: f64,
    /// The lightest load of its two inside wheels when it lost the radius, a share of what
    /// each wheel carries at rest.
    inside_share_at_loss: f64,
    com_height_m: f64,
    /// How far its body rolled per metre per second squared of lateral acceleration, radians,
    /// over the second of its limit.
    roll_gradient: f64,
    /// What each wheel carries at rest, its own weight included.
    static_load_n: f64,
    share: f64,
}

impl Pad {
    /// The load each outer wheel gains per metre per second squared, N.
    fn load_moved_n(&self) -> f64 {
        load_moved_n(1.0, self.roll_gradient, self.com_height_m)
    }

    /// The lateral acceleration at which the load moved empties an inside wheel, m/s^2.
    fn lift_mps2(&self) -> f64 {
        self.static_load_n / self.load_moved_n()
    }

    /// The lateral acceleration at which all four tyres are at their peak under the load the
    /// turn moved, m/s^2, by the closed form: the four peaks sum to `4 p(F0)` less
    /// `4 mu k c^2 a^2 / F_ref`, with `c` the load moved per metre per second squared, as a
    /// tyre gains less at the heavier load than it loses at the lighter one; all four at
    /// their peak give `m a`, so `A a^2 + m a - b = 0`.
    fn tyres_mps2(&self) -> f64 {
        let moved = self.load_moved_n();
        let mu = self.share * TYRE_PEAK_FRICTION_DEFAULT;
        let a = 4.0 * mu * TYRE_LOAD_SENSITIVITY_DEFAULT * moved * moved
            / TYRE_REFERENCE_LOAD_DEFAULT_N;
        let b = 4.0 * peak_n(self.static_load_n, self.share);
        if a > 0.0 {
            (-MASS_KG + (MASS_KG * MASS_KG + 4.0 * a * b).sqrt()) / (2.0 * a)
        } else {
            b / MASS_KG
        }
    }

    /// The limit by the closed form: the car holds a turn only while its inside wheels carry
    /// something, so the lesser of the tyres' limit and the lift.
    fn closed_form_mps2(&self) -> f64 {
        self.lift_mps2().min(self.tyres_mps2())
    }
}

/// The mean of a column of a window.
fn mean_of(window: &VecDeque<[f64; 3]>, slot: usize) -> f64 {
    window.iter().map(|&pair| pair[slot]).sum::<f64>() / window.len() as f64
}

/// The default car on a skid pad: a flat circle of `material`, its wheels of
/// `wheel_mass_kg`, its steering held at [`STEER_DEG`], its speed raised slowly until it no
/// longer holds the radius it held where its tyres hardly slipped.
fn skid_pad(material: &str, wheel_mass_kg: f64) -> Pad {
    let mut run = Run::new(material, DEFAULT_BRAKE_N, wheel_mass_kg);
    let static_load_n = MASS_KG * GRAVITY_MPS2 / 4.0 + wheel_mass_kg * GRAVITY_MPS2;
    run.input(0.0);
    let ramp = RAMP_SPEED_SHARE * run.rest_circle_mps2;
    let mut tow = Tow::default();
    let mut window: VecDeque<[f64; 3]> = VecDeque::with_capacity(WINDOW as usize + 1);
    let (mut held_m, mut lost_at, mut best, mut best_at) = (0.0, 0, [0.0; 3], 0);
    let mut roll_at_best = 0.0;
    let mut inside_at_loss = 0.0;
    let mut tick = 0;
    while tick < MAX_TICKS && (lost_at == 0 || tick < lost_at + WINDOW) {
        tick += 1;
        let sample = run.step(tow.push(&run, ramp * tick as f64 * DT));
        if TRACE && tick % 1200 == 0 && lost_at == 0 {
            println!(
                "{material} t {:.1} v {:.4} circle {:.4} forces {:.4}",
                tick as f64 * DT,
                sample.speed_mps,
                sample.circle_mps2,
                sample.forces_mps2
            );
        }
        if lost_at != 0 {
            continue;
        }
        window.push_back([sample.speed_mps, sample.heading_rad, sample.roll_rad.psin()]);
        if window.len() > WINDOW as usize {
            window.pop_front();
        }
        if window.len() < WINDOW as usize {
            continue;
        }
        // v^2/r along the path: its speed times the rate its way turns, each over the second.
        // (The body's own turning rate is not the path's: near the limit the car rotates
        // into the turn faster than its way bends.)
        let v = mean_of(&window, 0);
        let turn =
            (window.back().unwrap()[1] - window.front().unwrap()[1]) / (WINDOW as f64 - 1.0) / DT;
        let (radius, lateral) = (v / turn, v * turn);
        if TRACE && tick % 600 == 0 {
            println!(
                "  {material} t {:.1}: v {v:.4} r {radius:.4} a {lateral:.4} ({:.3} g)",
                tick as f64 * DT,
                lateral / GRAVITY_MPS2
            );
        }
        if held_m == 0.0 && lateral >= 0.1 * run.rest_circle_mps2 {
            held_m = radius;
        }
        if held_m == 0.0 {
            continue;
        }
        if radius <= held_m * (1.0 + WIDE) && radius >= held_m * (1.0 - TIGHT) {
            if lateral > best[1] {
                best = [v, lateral, radius];
                best_at = tick;
                roll_at_best = mean_of(&window, 2);
            }
        } else {
            lost_at = tick;
            inside_at_loss = run.inside_share(static_load_n);
            if TRACE {
                println!(
                    "{material} lost the radius at t {:.2}: a {lateral:.4} r {radius:.4} (held {held_m:.4}); best a {:.4} r {:.4} at t {:.2}\n{}",
                    tick as f64 * DT,
                    best[1],
                    best[2],
                    best_at as f64 * DT,
                    run.wheels()
                );
            }
        }
    }
    assert!(
        lost_at > 0,
        "{material}: never lost the radius in {MAX_TICKS} ticks"
    );
    assert!(best_at > 0, "{material}: no steady second");
    Pad {
        limit_mps2: best[1],
        speed_mps: best[0],
        radius_m: best[2],
        held_m,
        lost_after_s: lost_at as f64 * DT,
        rest_circle_mps2: run.rest_circle_mps2,
        most_of_circle: run.most_of_circle,
        inside_share_at_loss: inside_at_loss,
        com_height_m: run.com_height_m,
        roll_gradient: roll_at_best.pasin() / best[1],
        static_load_n,
        share: run.share,
    }
}

/// What a stop in a turn measured.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Braked {
    /// The lateral acceleration before the brake, m/s^2, towards the turn.
    side_before_mps2: f64,
    /// The longitudinal and the lateral acceleration in the car's frame, each the mean from
    /// a fifth of a second to three fifths after the brake came on: how hard it braked
    /// (negative) and how much of the turn it kept.
    early_long_mps2: f64,
    early_side_mps2: f64,
    /// The most any tick's acceleration asked of the circle.
    most_of_circle: f64,
    ticks_to_stop: u32,
}

impl Braked {
    /// The share of the turn it kept while it braked.
    fn kept(&self) -> f64 {
        self.early_side_mps2 / self.side_before_mps2
    }
}

/// The default car holding `share` of the skid pad's limit in a steady turn of the radius it
/// held, then braked with the vehicle's `brake_force_n` at full pedal, the steering kept.
fn brake_in_turn(material: &str, brake_force_n: f64, share: f64, pad: &Pad) -> Braked {
    let mut run = Run::new(material, brake_force_n, WHEEL_MASS_DEFAULT_KG);
    run.input(0.0);
    let wanted = share * pad.limit_mps2;
    let target = (wanted * pad.held_m).sqrt();
    let mut tow = Tow::default();
    let mut brake_at = 0;
    let mut stopped_at = 0;
    let mut held: VecDeque<f64> = VecDeque::with_capacity(WINDOW as usize + 1);
    let mut sides: VecDeque<f64> = VecDeque::with_capacity(31);
    let mut early: VecDeque<[f64; 2]> = VecDeque::new();
    let mut before = 0.0;
    let mut early_brake = [0.0; 2];
    let mut tick = 0;
    while tick < MAX_TICKS && stopped_at == 0 {
        tick += 1;
        let braked = brake_at != 0;
        let push = if braked {
            [0.0; 3]
        } else {
            tow.push(&run, target.min(APPROACH_MPS2 * tick as f64 * DT))
        };
        let sample = run.step(push);
        if braked {
            let since = tick - brake_at + 1;
            if (12..=36).contains(&since) {
                early.push_back([sample.long_mps2, sample.side_mps2]);
            }
            if TRACE && (since == 6 || since == 36 || since % 60 == 0) {
                println!(
                    "  {material} brake {brake_force_n} +{:.2} s v {:.3} long {:.3} side {:.3} circle {:.3}",
                    since as f64 * DT,
                    sample.speed_mps,
                    sample.long_mps2,
                    sample.side_mps2,
                    sample.circle_mps2
                );
            }
            if sample.speed_mps < 0.2 || since >= 600 {
                stopped_at = tick;
            }
            continue;
        }
        sides.push_back(sample.side_mps2);
        if sides.len() > 30 {
            sides.pop_front();
        }
        held.push_back(sample.speed_mps);
        if held.len() > WINDOW as usize {
            held.pop_front();
        }
        if held.len() < WINDOW as usize || tick < 600 {
            continue;
        }
        let mean = held.iter().sum::<f64>() / f64::from(WINDOW);
        let side = sides.iter().sum::<f64>() / 30.0;
        if (mean - target).abs() < 0.02 && (side / wanted - 1.0).abs() < 0.03 {
            brake_at = tick + 1;
            before = side;
            run.input(1.0);
            if TRACE {
                println!(
                    "{material} brake {brake_force_n}: holding v {mean:.4} (target {target:.4}), side {side:.4} (wanted {wanted:.4}) at t {:.2}\n{}",
                    tick as f64 * DT,
                    run.wheels()
                );
            }
        }
    }
    assert!(brake_at != 0, "{material}: the brake never came");
    assert!(stopped_at != 0, "{material}: never stopped");
    for &[long, side] in &early {
        early_brake[0] += long / early.len() as f64;
        early_brake[1] += side / early.len() as f64;
    }
    Braked {
        side_before_mps2: before,
        early_long_mps2: early_brake[0],
        early_side_mps2: early_brake[1],
        most_of_circle: run.most_of_circle,
        ticks_to_stop: stopped_at - brake_at + 1,
    }
}

/// On ice the default car reaches its tyres' limit, whatever its wheels weigh: its inside
/// wheels stay on the ground, and the highest steady lateral acceleration is the closed form
/// of the four peaks under the load the turn moved within ten per cent; no tick at speed
/// asks more of the circle than five per cent over; and the limit is the surface's share of
/// the circle of the same wheels on asphalt.
#[test]
fn a_skid_pad_on_ice_ends_at_the_tyres_circle() {
    for wheels in [WHEEL_MASS_DEFAULT_KG, LIGHT_WHEEL_KG] {
        let pad = skid_pad("ice", wheels);
        let closed = pad.closed_form_mps2();
        let dry = circle_mps2([pad.static_load_n; 4], 1.0);
        println!(
            "ice, wheels {wheels} kg: limit {:.4} m/s^2 ({:.4} g) at {:.4} m/s on {:.4} m; closed form {closed:.4} (tyres {:.4}, lift {:.4}; roll gradient {:.5} rad per m/s^2); held {:.4}; most of circle {:.4}; inside at the loss {:.3}; lost at {:.1} s",
            pad.limit_mps2,
            pad.limit_mps2 / GRAVITY_MPS2,
            pad.speed_mps,
            pad.radius_m,
            pad.tyres_mps2(),
            pad.lift_mps2(),
            pad.roll_gradient,
            pad.held_m,
            pad.most_of_circle,
            pad.inside_share_at_loss,
            pad.lost_after_s
        );
        assert!(
            (pad.held_m / steering_radius_m() - 1.0).abs() < KEPT_RADIUS,
            "ice, wheels {wheels} kg: held {:.4} m, the steering gives {:.4}",
            pad.held_m,
            steering_radius_m()
        );
        assert!(
            pad.most_of_circle <= 1.0 + OVER_CIRCLE,
            "ice, wheels {wheels} kg: a tick asked {:.4} of the circle",
            pad.most_of_circle
        );
        assert!(
            (pad.limit_mps2 / closed - 1.0).abs() < WITHIN,
            "ice, wheels {wheels} kg: the limit {:.4} m/s^2, the closed form's {:.4}",
            pad.limit_mps2,
            closed
        );
        assert!(
            (pad.limit_mps2 / (pad.share * dry) - 1.0).abs() < WITHIN,
            "ice, wheels {wheels} kg: the limit {:.4} m/s^2, the surface's share of the dry circle {:.4}",
            pad.limit_mps2,
            pad.share * dry
        );
    }
}

/// On asphalt the car lifts its inside wheels where the closed form says: its body rolls
/// onto its outer wheels, and from the lateral acceleration at which the load moved empties
/// an inside wheel it runs wide, before its tyres peak. The highest steady lateral
/// acceleration is the closed form's within ten per cent, whatever its wheels weigh; its
/// inside wheels carry almost nothing when it runs wide; and no tick at speed asks more of
/// the circle than five per cent over.
#[test]
fn on_asphalt_the_car_lifts_its_inside_wheels_at_the_closed_forms_point() {
    for wheels in [WHEEL_MASS_DEFAULT_KG, LIGHT_WHEEL_KG] {
        let pad = skid_pad("asphalt", wheels);
        let closed = pad.closed_form_mps2();
        println!(
            "asphalt, wheels {wheels} kg: limit {:.4} m/s^2 ({:.4} g) at {:.4} m/s on {:.4} m; closed form {closed:.4} (tyres {:.4}, lift {:.4}; roll gradient {:.5} rad per m/s^2); held {:.4}; most of circle {:.4}; inside at the loss {:.3}; lost at {:.1} s",
            pad.limit_mps2,
            pad.limit_mps2 / GRAVITY_MPS2,
            pad.speed_mps,
            pad.radius_m,
            pad.tyres_mps2(),
            pad.lift_mps2(),
            pad.roll_gradient,
            pad.held_m,
            pad.most_of_circle,
            pad.inside_share_at_loss,
            pad.lost_after_s
        );
        assert!(
            (pad.held_m / steering_radius_m() - 1.0).abs() < KEPT_RADIUS,
            "asphalt, wheels {wheels} kg: held {:.4} m, the steering gives {:.4}",
            pad.held_m,
            steering_radius_m()
        );
        assert!(
            pad.most_of_circle <= 1.0 + OVER_CIRCLE,
            "asphalt, wheels {wheels} kg: a tick asked {:.4} of the circle",
            pad.most_of_circle
        );
        assert!(
            (pad.limit_mps2 / closed - 1.0).abs() < WITHIN,
            "asphalt, wheels {wheels} kg: the limit {:.4} m/s^2, the closed form's {:.4}",
            pad.limit_mps2,
            closed
        );
        assert!(
            pad.inside_share_at_loss < 0.05,
            "asphalt, wheels {wheels} kg: its inside wheels still carry {:.3} of their load when it runs wide",
            pad.inside_share_at_loss
        );
    }
}

/// Braking in a turn stays inside the circle. From seven tenths of the skid pad's limit on
/// asphalt and on ice, braked at full pedal with a gentle force, the default brakes and
/// brakes four times as strong, the steering kept: no tick at speed asks more of the circle
/// than five per cent over; the car braked, and the harder the brake the harder; and the
/// lateral part drops as the braking rises.
#[test]
fn braking_in_a_turn_stays_inside_the_circle() {
    for material in ["asphalt", "ice"] {
        let pad = skid_pad(material, WHEEL_MASS_DEFAULT_KG);
        let gentle_n = 0.3 * pad.rest_circle_mps2 * MASS_KG;
        let brakes = [gentle_n, DEFAULT_BRAKE_N, LOCKING_BRAKE_N];
        let mut stops: Vec<Braked> = Vec::new();
        for brake_force_n in brakes {
            let braked = brake_in_turn(material, brake_force_n, 0.7, &pad);
            println!(
                "{material} brake {brake_force_n} N: before {:.4} m/s^2; from 0.2 s long {:.4}, side {:.4} ({:.3} kept); most of circle {:.4}; stopped in {:.2} s",
                braked.side_before_mps2,
                braked.early_long_mps2,
                braked.early_side_mps2,
                braked.kept(),
                braked.most_of_circle,
                braked.ticks_to_stop as f64 * DT
            );
            assert!(
                braked.most_of_circle <= 1.0 + OVER_CIRCLE,
                "{material}, brake {brake_force_n} N: a tick asked {:.4} of the circle",
                braked.most_of_circle
            );
            assert!(
                braked.early_long_mps2 < 0.0,
                "{material}, brake {brake_force_n} N: it did not brake: {:.4} m/s^2",
                braked.early_long_mps2
            );
            if let Some(last) = stops.last() {
                assert!(
                    braked.early_long_mps2 <= last.early_long_mps2 + 0.02 * -last.early_long_mps2,
                    "{material}: the brake {brake_force_n} N braked at {:.4} m/s^2, the {:.4} N before it at {:.4}",
                    braked.early_long_mps2,
                    brakes[stops.len() - 1],
                    last.early_long_mps2
                );
                assert!(
                    braked.kept() <= last.kept() + 0.02,
                    "{material}: the brake {brake_force_n} N kept {:.3} of the turn, the {:.4} N before it {:.3}",
                    braked.kept(),
                    brakes[stops.len() - 1],
                    last.kept()
                );
            }
            stops.push(braked);
        }
        assert!(
            stops[0].kept() - stops[2].kept() >= DROPS,
            "{material}: the lateral part did not drop as the braking rose: {:.3}, {:.3}, {:.3} kept",
            stops[0].kept(),
            stops[1].kept(),
            stops[2].kept()
        );
    }
}

/// A steady second of a turn: the path's lateral acceleration, the load each outer wheel
/// gained (both axles, over what each wheel carries at rest), the body's roll, the height of
/// its centre of mass and what its four wheels carried.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    lateral_mps2: f64,
    moved_n: f64,
    roll_rad: f64,
    com_height_m: f64,
    loads: [f64; 4],
}

/// The default car towed round the skid pad of `material` from rest up to `upto` of its
/// circle, a reading for every steady second. Each reading's loads and roll are the means
/// over its second.
#[allow(clippy::too_many_lines)]
fn turns(material: &str, upto: f64) -> Vec<Turn> {
    let wheel_mass_kg = WHEEL_MASS_DEFAULT_KG;
    let mut run = Run::new(material, DEFAULT_BRAKE_N, wheel_mass_kg);
    run.input(0.0);
    let ramp = RAMP_SPEED_SHARE * run.rest_circle_mps2;
    let mut tow = Tow::default();
    // The second's rows: the way it goes, its speed, the load the front axle and the rear one
    // moved to their left wheels, and the sine of the body's roll to the left.
    let mut window: VecDeque<[f64; 5]> = VecDeque::with_capacity(WINDOW as usize + 1);
    let mut turns = Vec::new();
    for tick in 1..=MAX_TICKS {
        let sample = run.step(tow.push(&run, ramp * tick as f64 * DT));
        let wheels = &run.sim.vehicle(run.car).unwrap().wheels;
        window.push_back([
            sample.heading_rad,
            sample.speed_mps,
            (wheels[1].ground_force_n - wheels[0].ground_force_n) / 2.0,
            (wheels[3].ground_force_n - wheels[2].ground_force_n) / 2.0,
            sample.roll_rad.psin(),
        ]);
        if window.len() > WINDOW as usize {
            window.pop_front();
        }
        if window.len() < WINDOW as usize {
            continue;
        }
        let mean =
            |slot: usize| window.iter().map(|&row| row[slot]).sum::<f64>() / f64::from(WINDOW);
        let turn =
            (window.back().unwrap()[0] - window.front().unwrap()[0]) / (WINDOW as f64 - 1.0) / DT;
        let lateral = mean(1) * turn;
        if tick % WINDOW == 0 && lateral >= TURN_READS_FROM_MPS2 {
            turns.push(Turn {
                lateral_mps2: lateral,
                moved_n: (mean(2) + mean(3)) / 2.0,
                roll_rad: mean(4).pasin(),
                com_height_m: run.com_height_m,
                loads: std::array::from_fn(|i| wheels[i].ground_force_n),
            });
        }
        if lateral >= upto * run.rest_circle_mps2 {
            break;
        }
    }
    assert!(
        !turns.is_empty(),
        "{material}: no steady second of {TURN_READS_FROM_MPS2} m/s^2 under {upto} of the circle"
    );
    turns
}

/// In a steady turn the load moved to the outer wheels is the closed form's: the body's mass
/// at its acceleration at its centre of mass, and its weight leaning as it rolls, within three
/// per cent. From [`TURN_READS_FROM_MPS2`] to two thirds of the circle, on asphalt and on
/// ice: the ice's roll is small, the asphalt's is not, and both follow the same form.
#[test]
fn in_a_steady_turn_the_load_moved_to_the_outer_wheels_is_the_closed_form_s() {
    for material in ["asphalt", "ice"] {
        let mut count = 0;
        let mut worst: f64 = 0.0;
        for turn in turns(material, 0.65) {
            let closed = load_moved_n(turn.lateral_mps2, turn.roll_rad, turn.com_height_m);
            println!(
                "{material}: a {:.4} m/s^2, roll {:.3} deg: moved {:.0} N, the closed form {:.0} N, ratio {:.3}; loads {:.0} {:.0} {:.0} {:.0}",
                turn.lateral_mps2,
                turn.roll_rad.to_degrees(),
                turn.moved_n,
                closed,
                turn.moved_n / closed,
                turn.loads[0],
                turn.loads[1],
                turn.loads[2],
                turn.loads[3]
            );
            worst = worst.max((turn.moved_n / closed - 1.0).abs());
            count += 1;
        }
        assert!(count >= 8, "{material}: only {count} steady seconds");
        assert!(
            worst < OFF_CLOSED_FORM,
            "{material}: the load moved is off the closed form by {:.3}",
            worst
        );
    }
}
