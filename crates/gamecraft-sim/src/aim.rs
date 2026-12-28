//! Firing solutions: the yaw and pitch that make a launcher's projectile pass through a target
//! point in the current air and wind.
//!
//! # How a solution is found
//!
//! There is no second flight model: [`solve`] flies trial shots with
//! [`crate::combat::substep`], the very substep every projectile in flight takes (gravity, G7
//! drag, air density and the wind profile of [`crate::ballistics`]), and corrects the aim
//! from where each one passes the target:
//!
//! 1. The first trial faces the target and takes the pitch that allows for the drop in a
//!    vacuum ([`crate::behaviour::aim_pitch_deg`]).
//! 2. A trial flies until it crosses the vertical plane through the target square to the line
//!    from the muzzle to the target. Where it crosses gives the miss: `dy` above the target
//!    and `lateral` to its right. The pitch is lowered by `atan(dy / range)` and the yaw turned
//!    left by `atan(lateral / range)`. A trial that comes down below the target before it gets
//!    there, or outlives the launcher's `max_flight_s`, is short.
//! 3. The pitches known to fly high and low (short) bracket the answer; a correction that
//!    leaves the bracket is replaced by its middle.
//!
//! It stops when a trial passes within [`AIM_TOLERANCE_M`] of the target, after
//! [`MAX_AIM_ITERATIONS`] trials, or after [`MAX_AIM_SUBSTEPS`] substeps in all. Only the low,
//! direct solution is searched (pitch at most [`MAX_AIM_PITCH_DEG`]); a target that is short
//! even at that pitch is out of reach. Obstacles are not considered (the line of fire may
//! cross a hill or a wall), and neither is the dispersion of the launcher nor the motion of
//! the target.
//!
//! # The elevation of a zero
//!
//! A launcher with a sight and a far zero ([`Zero`]) raises its bore over the aim by a fixed
//! angle, the elevation at which its path crosses its sight line again at `zero_m`. That
//! angle is a property of the round, the sight height and the zero range in still standard
//! air, so [`zero_elevation_deg`] solves it once, apart from any world: the same trial
//! flights, from the bore (`sight_height_m` under the sight line) at a sight line that is
//! level, until one passes within [`ZERO_TOLERANCE_M`] of the sight line at the zero range.
//! Every shot of that launcher then leaves along the aim raised by it. Whoever computes a
//! pitch for the bore (a behaviour's allowance for the drop, [`solve`]) has the elevation to
//! take back off before it is given as an aim.

use gamecraft_math::{Portable, rad_to_deg, wrap_deg};
use gamecraft_world::limits::{MAX_COORDINATE_M, MAX_FLIGHT_MAX_S};
use gamecraft_world::{Entity, Environment, HeightField, Launcher, World};
use serde::Serialize;

use crate::Posture;
use crate::ballistics::{Flight, SUBSTEP_S};
use crate::behaviour::{aim_pitch_deg, yaw_towards};
use crate::combat::{aim_direction, substep};
use crate::seats::BodyPlace;

/// A solution passes this close to the target, metres.
pub const AIM_TOLERANCE_M: f64 = 0.02;
/// Most trial shots of one [`solve`].
pub const MAX_AIM_ITERATIONS: u32 = 40;
/// Most substeps of flight of one [`solve`], over all its trials.
pub const MAX_AIM_SUBSTEPS: u64 = 2_000_000;
/// Steepest pitch searched, degrees: the low, direct solution only.
pub const MAX_AIM_PITCH_DEG: f64 = 45.0;
/// Lowest pitch searched, degrees.
const MIN_AIM_PITCH_DEG: f64 = -crate::MAX_PITCH_DEG;
/// Below this horizontal distance, metres, a target is straight above or below the muzzle.
const MIN_RANGE_M: f64 = 1e-6;
/// A zero is solved until a trial passes this close to the sight line at the zero range,
/// metres (0.07 mrad at 300 m: [`AIM_TOLERANCE_M`] there would leave 27 cm at 400 m).
pub const ZERO_TOLERANCE_M: f64 = 0.002;
/// By which the search for a zero's elevation widens it when a trial falls short, degrees:
/// doubled and this added, so a rifle's elevation (about 0.14 degrees) is bracketed in two
/// trials and a slow round's climb to the steepest pitch takes a dozen.
const ZERO_STEP_DEG: f64 = 0.25;

/// The zero of a launcher: the four numbers its elevation is solved from. Two launchers with
/// the same numbers share one elevation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zero {
    /// Muzzle velocity, metres per second.
    pub muzzle_velocity_mps: f64,
    /// G7 ballistic coefficient, kg/m2.
    pub ballistic_coefficient: f64,
    /// Height of the sight line over the bore, metres (0 without a sight).
    pub sight_height_m: f64,
    /// The far zero, metres.
    pub zero_m: f64,
}

impl Zero {
    /// The zero of `launcher`: `None` when it has no `zero_m`, so its bore is raised by
    /// nothing.
    pub fn of(launcher: &Launcher) -> Option<Zero> {
        launcher.zero_m.map(|zero_m| Zero::at(launcher, zero_m))
    }

    /// The zero of `launcher` at the range `zero_m` (the setting of its `zeros_m` a character
    /// chose, or its `zero_m`): the same round and the same sight, zeroed for that range.
    pub fn at(launcher: &Launcher, zero_m: f64) -> Zero {
        Zero {
            // The launcher's own round at its barrel: where nothing changes with the barrel,
            // the number the launcher states, bit for bit.
            muzzle_velocity_mps: launcher.own_muzzle_velocity_mps(),
            ballistic_coefficient: launcher.ballistic_coefficient,
            sight_height_m: launcher.sight_height_m.unwrap_or(0.0),
            zero_m,
        }
    }

    /// This zero as a simulation keeps it ([`crate::Sim::zero_elevation_deg`]): the bits of
    /// its numbers, which order totally (an `f64` does not).
    pub fn key(self) -> ZeroKey {
        ZeroKey([
            self.muzzle_velocity_mps.to_bits(),
            self.ballistic_coefficient.to_bits(),
            self.sight_height_m.to_bits(),
            self.zero_m.to_bits(),
        ])
    }

    /// The elevation of this zero in degrees: [`zero_elevation_deg`] on its numbers.
    pub fn elevation_deg(self) -> f64 {
        zero_elevation_deg(
            self.muzzle_velocity_mps,
            self.ballistic_coefficient,
            self.sight_height_m,
            self.zero_m,
        )
    }
}

/// A [`Zero`] as the key it is kept by: its numbers' bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ZeroKey([u64; 4]);

/// The elevation of the zero: how far, in degrees, the bore is raised over the sight line so
/// that a shot of `muzzle_velocity_mps` with a G7 coefficient of `ballistic_coefficient`
/// (kg/m2), leaving a bore `sight_height_m` under a level sight line, crosses that sight line
/// `zero_m` downrange, in still standard air (15 C at sea level, no wind, flat ground). Solved
/// by trial flights with the simulation's own substep until one passes within
/// [`ZERO_TOLERANCE_M`] of the sight line at the zero range (see the module docs); bounded by
/// [`MAX_AIM_ITERATIONS`] trials and [`MAX_AIM_SUBSTEPS`] substeps, as [`solve`].
///
/// The low elevation only is searched, from the vacuum's guess upwards: a zero the round
/// cannot reach, even at the steepest pitch searched ([`MAX_AIM_PITCH_DEG`]), raises nothing
/// (0), and so does one within a few per cent of the round's longest range, whose low
/// elevation lies steeper than that. Numbers that are not finite or a `zero_m` that is not
/// above 0 give 0 too: the bore then follows the aim. Never fails and never gives a NaN.
pub fn zero_elevation_deg(
    muzzle_velocity_mps: f64,
    ballistic_coefficient: f64,
    sight_height_m: f64,
    zero_m: f64,
) -> f64 {
    let numbers = [
        muzzle_velocity_mps,
        ballistic_coefficient,
        sight_height_m,
        zero_m,
    ];
    if !numbers.iter().all(|v| v.is_finite()) || zero_m <= MIN_RANGE_M {
        return 0.0;
    }
    // Still standard air, and a trial that ends only when it falls below the sight line.
    let env = Environment {
        wind_speed_mps: 0.0,
        ..Environment::default()
    };
    let launcher = Launcher {
        muzzle_velocity_mps,
        ballistic_coefficient,
        max_flight_s: MAX_FLIGHT_MAX_S,
        ..Launcher::default()
    };
    // The sight line level through the origin, the bore under it, the zero due north.
    let bore = [0.0, -sight_height_m, 0.0];
    let target = [0.0, 0.0, -zero_m];
    let line = Line {
        from: bore,
        target,
        along: [0.0, -1.0],
        right: [1.0, 0.0],
        range: zero_m,
    };
    let gun = Gun {
        env: &env,
        heights: None,
        launcher: &launcher,
        inherit: [0.0; 3],
    };
    // Level, the bore lies under the sight line and only falls: short. The first guess allows
    // for the drop in a vacuum, which drag always makes too small. A short trial with nothing
    // known to cross widens the pitch; one with something known to cross bisects. A trial that
    // crosses the zero range above the sight line is corrected by the angle it is high.
    let mut low = 0.0;
    let mut high: Option<f64> = None;
    let mut pitch = aim_pitch_deg(bore, target, muzzle_velocity_mps).clamp(0.0, MAX_AIM_PITCH_DEG);
    let mut budget = MAX_AIM_SUBSTEPS;
    let mut best: Option<(f64, f64)> = None;
    for _ in 0..MAX_AIM_ITERATIONS {
        match gun.trial(&line, 0.0, pitch, ZERO_TOLERANCE_M, &mut budget) {
            Trial::Spent => break,
            Trial::Short => {
                low = pitch;
                if pitch >= MAX_AIM_PITCH_DEG {
                    break;
                }
                pitch = match high {
                    Some(high) => 0.5 * (low + high),
                    None => (2.0 * pitch + ZERO_STEP_DEG).min(MAX_AIM_PITCH_DEG),
                };
            }
            Trial::Crossed { point, .. } => {
                let dy = point[1] - target[1];
                if dy.abs() <= ZERO_TOLERANCE_M {
                    return pitch;
                }
                if best.is_none_or(|(_, miss)| dy.abs() < miss) {
                    best = Some((pitch, dy.abs()));
                }
                if dy > 0.0 {
                    high = Some(high.map_or(pitch, |h| h.min(pitch)));
                } else {
                    low = low.max(pitch);
                }
                let corrected = pitch - rad_to_deg(dy.patan2(zero_m));
                pitch = match high {
                    Some(high) if corrected > low && corrected < high => corrected,
                    Some(high) => 0.5 * (low + high),
                    None => corrected,
                };
            }
        }
    }
    // Not solved to the tolerance: the closest crossing is the best there is, and none (a
    // zero beyond the round's reach) raises nothing.
    best.map_or(0.0, |(pitch, _)| pitch)
}

/// A firing solution.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct AimSolution {
    /// The yaw to fire along, degrees counter-clockwise from north, 0 to 360.
    pub yaw_deg: f64,
    /// The pitch to fire at, degrees up from level.
    pub pitch_deg: f64,
    /// Seconds from the muzzle to the target.
    pub time_of_flight_s: f64,
    /// How far the projectile falls below the line of departure (the straight line along
    /// `yaw_deg` and `pitch_deg`) at the target, metres.
    pub drop_m: f64,
    /// How far it drifts to the right of the line of departure at the target (looking along
    /// the line of fire), metres; negative to the left.
    pub drift_m: f64,
    /// How far the best trial passed from the target, metres; `None` when every trial fell
    /// short.
    pub miss_m: Option<f64>,
    /// Whether the best trial passed within [`AIM_TOLERANCE_M`].
    pub reachable: bool,
}

/// The look from `from` at `to`: its yaw (degrees 0 to 360) and its pitch (degrees up from
/// level), as a character's input names them; `None` for numbers that are not finite or a
/// target with no horizontal direction from `from` (straight up or down, or the same point).
pub fn look_towards(from: [f64; 3], to: [f64; 3]) -> Option<[f64; 2]> {
    if !from.iter().chain(&to).all(|c| c.is_finite()) {
        return None;
    }
    let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let yaw = gamecraft_math::yaw_of(dx, dz)?;
    let pitch = rad_to_deg(dy.patan2(dx.phypot(dz)));
    Some([yaw, pitch])
}

/// The point a shot at `entity` aims at: a character's chest, the middle of a shape's height,
/// or else the entity's position.
pub fn aim_point(entity: &Entity) -> [f64; 3] {
    aim_point_at(entity, &Posture::default())
}

/// [`aim_point`] for a character in the posture `posture`: its chest where its body is in the
/// world ([`Posture::body_chest`]: lower crouched or prone, shifted with a lean, where it lies
/// when it is down), as of one on foot: a caller that knows a running world asks
/// [`aim_point_in`] of it ([`crate::Sim::aim_point`]), which knows a seat.
pub fn aim_point_at(entity: &Entity, posture: &Posture) -> [f64; 3] {
    aim_point_in(entity, posture, BodyPlace::on_foot(entity.is_down()))
}

/// [`aim_point_at`] for a character whose body is where `place` has it
/// ([`crate::seats::place_of`]): in a seat, the chest of the one in it, lower while it slumps.
pub fn aim_point_in(entity: &Entity, posture: &Posture, place: BodyPlace) -> [f64; 3] {
    let [x, y, z] = entity.position;
    if let Some(c) = entity.character() {
        return posture.body_chest(entity.position, entity.rotation_y_deg, c, place);
    }
    let up = entity
        .shape()
        .map_or(0.0, |shape| shape.size[1] * entity.scale.y * 0.5);
    [x, y + up, z]
}

/// Where a trial ended.
enum Trial {
    /// It crossed the target's plane here, after this many seconds.
    Crossed { point: [f64; 3], time_s: f64 },
    /// It came down before the target, or its flight ended.
    Short,
    /// The substep budget ran out.
    Spent,
}

/// The line from the muzzle to the target, on the ground plane.
struct Line {
    from: [f64; 3],
    target: [f64; 3],
    /// Unit direction towards the target (x, z).
    along: [f64; 2],
    /// Unit direction to its right (x, z).
    right: [f64; 2],
    range: f64,
}

impl Line {
    /// The horizontal distance of `p` along the line, from the muzzle.
    fn reach(&self, p: [f64; 3]) -> f64 {
        (p[0] - self.from[0]) * self.along[0] + (p[2] - self.from[2]) * self.along[1]
    }

    /// The horizontal offset of `p` from `q` to the right of the line.
    fn lateral(&self, p: [f64; 3], q: [f64; 3]) -> f64 {
        (p[0] - q[0]) * self.right[0] + (p[2] - q[2]) * self.right[1]
    }
}

/// What trial flights need: the air and wind, the ground under them, the launcher and what
/// the launcher itself moves at.
struct Gun<'a> {
    env: &'a Environment,
    heights: Option<&'a HeightField>,
    launcher: &'a Launcher,
    /// What a round carries with it on leaving, world metres per second (the velocity of the
    /// vehicle a ring mount stands on): `[0, 0, 0]` for a character on foot.
    inherit: [f64; 3],
}

impl Gun<'_> {
    /// Flies one trial shot along `yaw_deg` and `pitch_deg` until it crosses the target's
    /// plane or falls short: below the target by more than `tolerance_m`, out of the world or
    /// past the launcher's longest flight.
    fn trial(
        &self,
        line: &Line,
        yaw_deg: f64,
        pitch_deg: f64,
        tolerance_m: f64,
        budget: &mut u64,
    ) -> Trial {
        let [dx, dy, dz] = aim_direction(yaw_deg, pitch_deg);
        let v = self.launcher.own_muzzle_velocity_mps();
        let [hx, hy, hz] = self.inherit;
        let mut flight = Flight {
            position: line.from,
            // Bit for bit the trial it always was when nothing is inherited.
            velocity: if hx == 0.0 && hy == 0.0 && hz == 0.0 {
                [dx * v, dy * v, dz * v]
            } else {
                [dx * v + hx, dy * v + hy, dz * v + hz]
            },
        };
        let mut reach = 0.0;
        let mut age = 0.0;
        loop {
            if *budget == 0 {
                return Trial::Spent;
            }
            *budget -= 1;
            let next = substep(
                self.env,
                self.heights,
                flight,
                self.launcher.ballistic_coefficient,
            );
            let sane = next
                .position
                .iter()
                .chain(&next.velocity)
                .all(|c| c.is_finite() && c.abs() <= MAX_COORDINATE_M);
            if !sane {
                return Trial::Short;
            }
            let next_reach = line.reach(next.position);
            if next_reach >= line.range && next_reach > reach {
                let k = ((line.range - reach) / (next_reach - reach)).clamp(0.0, 1.0);
                let [a, b] = [flight.position, next.position];
                return Trial::Crossed {
                    point: [
                        a[0] + k * (b[0] - a[0]),
                        a[1] + k * (b[1] - a[1]),
                        a[2] + k * (b[2] - a[2]),
                    ],
                    time_s: age + k * SUBSTEP_S,
                };
            }
            flight = next;
            reach = next_reach;
            age += SUBSTEP_S;
            let [vx, vy, vz] = flight.velocity;
            let onwards = vx * line.along[0] + vz * line.along[1];
            // Falling below the target it never rises again: drag never outweighs gravity.
            let below = vy < 0.0 && flight.position[1] < line.target[1] - tolerance_m;
            if age >= self.launcher.max_flight_s || below || onwards <= 0.0 {
                return Trial::Short;
            }
        }
    }
}

/// The best crossing so far.
#[derive(Clone, Copy)]
struct Best {
    yaw_deg: f64,
    pitch_deg: f64,
    point: [f64; 3],
    time_s: f64,
    miss: f64,
}

/// The firing solution for `launcher` fired from the muzzle `from` at the point `target`, in
/// the air and wind of `world` over the terrain `heights` (see the module docs). Never fails:
/// without a solution `reachable` is false and the best trial is described.
pub fn solve(
    world: &World,
    heights: Option<&HeightField>,
    from: [f64; 3],
    launcher: &Launcher,
    target: [f64; 3],
) -> AimSolution {
    solve_moving(world, heights, from, launcher, target, [0.0; 3])
}

/// [`solve`] for a launcher that moves at `inherit`, world metres per second: the round
/// carries that velocity with it on leaving, as one fired from a ring mount on a driving
/// vehicle does ([`crate::mounts`]). Its line of departure is the way the round leaves, bore
/// and motion together. A velocity that is not finite is left out.
pub fn solve_moving(
    world: &World,
    heights: Option<&HeightField>,
    from: [f64; 3],
    launcher: &Launcher,
    target: [f64; 3],
    inherit: [f64; 3],
) -> AimSolution {
    let inherit = if inherit.iter().all(|c| c.is_finite()) {
        inherit
    } else {
        [0.0; 3]
    };
    let (dx, dz) = (target[0] - from[0], target[2] - from[2]);
    let range = (dx * dx + dz * dz).sqrt();
    let finite = from.iter().chain(&target).all(|c| c.is_finite());
    let unreachable = AimSolution {
        yaw_deg: yaw_towards(from, target).unwrap_or(0.0),
        pitch_deg: 0.0,
        time_of_flight_s: 0.0,
        drop_m: 0.0,
        drift_m: 0.0,
        miss_m: None,
        reachable: false,
    };
    if !(finite && range.is_finite() && range > MIN_RANGE_M) {
        return unreachable;
    }
    let along = [dx / range, dz / range];
    let line = Line {
        from,
        target,
        along,
        // The facing turned 90 degrees clockwise seen from above: north (0, -1) gives east.
        right: [-along[1], along[0]],
        range,
    };
    let gun = Gun {
        env: &world.environment,
        heights,
        launcher,
        inherit,
    };
    let mut yaw = unreachable.yaw_deg;
    let mut pitch = aim_pitch_deg(from, target, launcher.own_muzzle_velocity_mps())
        .clamp(MIN_AIM_PITCH_DEG, MAX_AIM_PITCH_DEG);
    let (mut low, mut high) = (MIN_AIM_PITCH_DEG, MAX_AIM_PITCH_DEG);
    let mut budget = MAX_AIM_SUBSTEPS;
    let mut best: Option<Best> = None;
    for _ in 0..MAX_AIM_ITERATIONS {
        match gun.trial(&line, yaw, pitch, AIM_TOLERANCE_M, &mut budget) {
            Trial::Spent => break,
            Trial::Short => {
                low = low.max(pitch);
                if pitch >= high - 1e-9 {
                    break;
                }
                pitch = 0.5 * (pitch + high);
            }
            Trial::Crossed { point, time_s } => {
                let dy = point[1] - target[1];
                let lateral = line.lateral(point, target);
                let miss = (dy * dy + lateral * lateral).sqrt();
                if best.is_none_or(|b| miss < b.miss) {
                    best = Some(Best {
                        yaw_deg: yaw,
                        pitch_deg: pitch,
                        point,
                        time_s,
                        miss,
                    });
                }
                if miss <= AIM_TOLERANCE_M {
                    break;
                }
                if dy > 0.0 {
                    high = high.min(pitch);
                } else {
                    low = low.max(pitch);
                }
                let corrected = pitch - rad_to_deg(dy.patan2(range));
                pitch = if corrected > low && corrected < high {
                    corrected
                } else {
                    0.5 * (low + high)
                };
                // Passing to the right: turn left, counter-clockwise, a larger yaw.
                yaw += rad_to_deg(lateral.patan2(range));
            }
        }
    }
    let Some(b) = best else {
        return AimSolution {
            pitch_deg: pitch,
            ..unreachable
        };
    };
    // The line of departure where it reaches the target's plane: the way the round leaves,
    // along the bore at its muzzle velocity and with what the launcher moves at.
    let [ux, uy, uz] = aim_direction(b.yaw_deg, b.pitch_deg);
    let v = launcher.own_muzzle_velocity_mps();
    let [hx, hy, hz] = inherit;
    let departure = if hx == 0.0 && hy == 0.0 && hz == 0.0 {
        [ux, uy, uz]
    } else {
        let speed = (ux * v + hx).phypot(uy * v + hy).phypot(uz * v + hz);
        let unit = if speed > 0.0 { speed } else { 1.0 };
        [
            (ux * v + hx) / unit,
            (uy * v + hy) / unit,
            (uz * v + hz) / unit,
        ]
    };
    let [ux, uy, uz] = departure;
    let horizontal = ux * along[0] + uz * along[1];
    let (drop, drift) = if horizontal > 0.0 {
        let t = range / horizontal;
        let bore = [from[0] + ux * t, from[1] + uy * t, from[2] + uz * t];
        (bore[1] - b.point[1], line.lateral(b.point, bore))
    } else {
        (0.0, 0.0)
    };
    AimSolution {
        yaw_deg: wrap_deg(b.yaw_deg),
        pitch_deg: b.pitch_deg,
        time_of_flight_s: b.time_s,
        drop_m: drop,
        drift_m: drift,
        miss_m: Some(b.miss),
        reachable: b.miss <= AIM_TOLERANCE_M,
    }
}
