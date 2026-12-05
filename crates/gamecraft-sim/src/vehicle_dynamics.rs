//! The wheels of a vehicle between two steps of its body: the model of step 1 of
//! `docs/design/vehicle-dynamics.md`.
//!
//! A wheel hangs on a strut: a spring, a damper with one rate in bump and another in rebound,
//! a limited travel that ends in a progressive bump stop (and as firm a droop stop) and, when
//! it is on an anti-roll bar, the travel of its partner on the axle. A wheel without a tyre is
//! a point on that strut, as every wheel was before step 1: it takes the ground's force the
//! library's ray-cast controller gave it. A wheel with a tyre has a mass of its own between the
//! strut and a second spring, the tyre, whose stiffness follows from its inflation pressure
//! and its section; squashed as far as its sidewall it lands on its rim, a stiff stop, and
//! every landing there is counted.
//!
//! The module is pure: it names no type of the physics library and touches no body. Once a
//! tick the adapter ([`crate::physics`]) casts each wheel's shape and hands over the plane it
//! met and the chassis as it stands; this module steps the wheels, and with them a copy of the
//! chassis, `wheel_substeps` times. The springs act from where everything is (the symplectic
//! way: a force changes the velocity, the new velocity the position); the dampers, the stops
//! and the rim are taken at the end of the substep and solved for, which is what lets a tyre be
//! twenty times stiffer than its spring on a sixtieth of the air time a tick has. What comes
//! back is the force and the torque the wheels gave the chassis on average over the tick,
//! without its weight, for the adapter to hold on the library's body over its step.
//!
//! What the wheels keep from tick to tick (how far each spring is compressed, how fast, how
//! often the rim has landed) is the simulation's and is hashed; the copy of the chassis is
//! read again at every tick, so a collision or a command that moves the body is seen at once.

use std::fmt;

use crate::physics::{VehicleSpec, WheelSpec};
use gamecraft_math::Portable;
use gamecraft_world::limits::{
    ANTI_ROLL_MAX_N_PER_M, TYRE_DAMPING_DEFAULT_N_S_PER_M, TYRE_DAMPING_MAX_N_S_PER_M,
    TYRE_PRESSURE_DEFAULT_KPA, TYRE_PRESSURE_MAX_KPA, TYRE_SIDEWALL_DEFAULT_M, TYRE_SIDEWALL_MAX_M,
    TYRE_WIDTH_DEFAULT_M, TYRE_WIDTH_MAX_M, VEHICLE_WHEEL_SUBSTEPS_MAX, VEHICLE_WHEELS_MAX,
    WHEEL_BUMP_STOP_DEFAULT_M, WHEEL_DAMPER_MAX_N_S_PER_M, WHEEL_MASS_DEFAULT_KG,
    WHEEL_MASS_MAX_KG, WHEEL_MASS_MIN_KG, WHEEL_SPRING_MAX_N_PER_M, WHEEL_SUSPENSION_MAX_M,
};

/// A vector in the world.
type V3 = [f64; 3];

/// Down, the entity's own: the way a strut points.
const DOWN: V3 = [0.0, -1.0, 0.0];
const RIGHT: V3 = [1.0, 0.0, 0.0];
/// The least cosine between a strut's axis and a plane's normal for a wheel to stand on that
/// plane: below it the wheel met a wall and takes nothing from it (the library's own least).
pub const CONTACT_COS_MIN: f64 = 0.1;
/// How much stiffer than its spring a strut's stop is where the travel ends, and how much
/// stiffer than the tyre's spring the rim is.
pub const STOP_RATIO: f64 = 20.0;
/// How far a landing may move the body in a tick, metres and radians: beyond it the copy and
/// the body disagree for another reason than the held force (a collision, a command, another
/// force), and the body is left where the library put it.
pub const LAND_MAX_M: f64 = 0.01;
pub const LAND_MAX_RAD: f64 = 0.01;
/// The tyre's stiffness at zero pressure, newtons per metre, and the pressure term's factor
/// (`docs/design/vehicle-dynamics-research.md`, *1.1*).
const TYRE_CARCASS_N_PER_M: f64 = 33.8e3;
const TYRE_PRESSURE_FACTOR: f64 = 2.75;

/// The tyre of a wheel, resolved: a spring of air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TyreModel {
    /// Its inflation pressure, kilopascals.
    pub pressure_kpa: f64,
    /// Its section width, metres: the wheel is cast as a cylinder of this width.
    pub width_m: f64,
    /// Its sidewall height, metres: how far it deflects before the rim lands.
    pub sidewall_m: f64,
    /// Its radial stiffness, newtons per metre.
    pub stiffness_n_per_m: f64,
    /// Its own damping, newtons per metre per second of deflection.
    pub damping_n_s_per_m: f64,
    /// The stiffness of the rim's stop, newtons per metre beyond the sidewall.
    pub rim_n_per_m: f64,
}

impl TyreModel {
    /// A tyre's radial stiffness, newtons per metre: `2.75 p sqrt(W D) + 33.8e3`, linear in
    /// the pressure for a belted radial, from its pressure in kilopascals, its section width
    /// and sidewall height in metres and the wheel's radius in metres. The tread is narrower
    /// than the section, the more so the lower the profile, and the diameter is the wheel's
    /// (`docs/design/vehicle-dynamics-research.md`, *1.1*).
    pub fn stiffness_n_per_m(
        pressure_kpa: f64,
        width_m: f64,
        sidewall_m: f64,
        radius_m: f64,
    ) -> f64 {
        let aspect = if width_m > 0.0 {
            100.0 * sidewall_m / width_m
        } else {
            0.0
        };
        let tread = (1.03 - 0.004 * aspect) * width_m;
        TYRE_PRESSURE_FACTOR * pressure_kpa * 1000.0 * (tread * 2.0 * radius_m).max(0.0).sqrt()
            + TYRE_CARCASS_N_PER_M
    }
}

/// The strut of a wheel, resolved: a spring with a travel, a stop and two damper rates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrutModel {
    /// The rest length of the spring, metres.
    pub rest_length_m: f64,
    /// How far the spring travels from its rest to fully compressed, metres; it extends as
    /// far again.
    pub travel_m: f64,
    /// Its stiffness, newtons per metre of compression.
    pub spring_n_per_m: f64,
    /// Its damper's force in bump, newtons per metre per second of compression.
    pub bump_n_s_per_m: f64,
    /// Its damper's force in rebound, the same units.
    pub rebound_n_s_per_m: f64,
    /// Over how many metres before full compression the bump stop stiffens the spring.
    pub bump_stop_m: f64,
}

impl StrutModel {
    /// The spring's force at compression `x`, with its stops: the spring's own part and the
    /// stops' part. Over the last of the travel the stiffness grows linearly to
    /// [`STOP_RATIO`] times the spring's, and it goes on growing past the travel; on the
    /// droop side the same.
    fn spring_force(&self, x: f64) -> (f64, f64) {
        let spring = self.spring_n_per_m * x;
        let edge = self.travel_m - self.bump_stop_m;
        let stop = if x > edge {
            let e = x - edge;
            self.spring_n_per_m * STOP_RATIO * e * e / (2.0 * self.bump_stop_m)
        } else if x < -edge {
            let e = -x - edge;
            -self.spring_n_per_m * STOP_RATIO * e * e / (2.0 * self.bump_stop_m)
        } else {
            0.0
        };
        (spring, stop)
    }
}

/// A wheel, resolved from the document ([`VehicleModel::resolve`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WheelModel {
    /// Where it hangs from, in the entity's own frame, counted from the centre of mass.
    pub position: V3,
    /// Its radius, metres.
    pub radius_m: f64,
    /// Its strut.
    pub strut: StrutModel,
    /// The other wheel of its anti-roll bar and the bar's rate, newtons per metre by which
    /// their compressions differ, when it is on one.
    pub bar: Option<(usize, f64)>,
    /// Its tyre, when it has one; `None` for a tyre-less wheel.
    pub tyre: Option<TyreModel>,
    /// The mass of the wheel with its tyre, kilograms; 0 for a tyre-less wheel.
    pub mass_kg: f64,
    /// The tyre's grip in the model of today: the most friction impulse for each unit of
    /// suspension impulse.
    pub friction_slip: f64,
    /// Whether the engine drives it.
    pub drive: bool,
    /// Whether it steers.
    pub steer: bool,
    /// Whether the document gave the spring in newtons per metre rather than for each
    /// kilogram of the body: what an error names.
    spring_given: bool,
    /// The same for the damper's rates.
    damper_given: bool,
}

/// A vehicle's wheels as numbers, resolved ([`VehicleModel::resolve`]).
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleModel {
    /// Its wheels, in the order the document lists them.
    pub wheels: Vec<WheelModel>,
    /// How many steps of the wheels run in each tick.
    pub substeps: u32,
}

/// A plane a wheel's cast met: any point of it, and its normal, of length 1, out of the
/// ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactPlane {
    /// A point of the plane, metres in the world.
    pub point: V3,
    /// The plane's normal, of length 1, out of the ground.
    pub normal: V3,
}

/// The chassis as it stands at the start of a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chassis {
    /// The centre of mass, metres in the world.
    pub position: V3,
    /// Its rotation as a unit quaternion `(x, y, z, w)`.
    pub rotation: [f64; 4],
    /// How fast the centre of mass moves, metres per second.
    pub velocity: V3,
    /// How fast it turns, radians per second, in the world.
    pub angular: V3,
    /// Its mass, kilograms.
    pub mass: f64,
    /// The inverse of its inertia about its centre of mass, in the world, as rows.
    pub inverse_inertia: [[f64; 3]; 3],
}

/// What a wheel keeps from tick to tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelDynamic {
    /// How far the spring is compressed, metres from its rest (negative: extended).
    pub compression_m: f64,
    /// How fast, metres per second.
    pub rate_mps: f64,
    /// How often the tyre has landed on its rim.
    pub rim_strikes: u64,
}

/// What the vehicle's wheels keep from tick to tick ([`VehicleModel::new_state`]). A
/// tyre-less wheel keeps nothing: its compression is read from the ground each tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Dynamics {
    /// Per wheel, in the order of the model.
    pub wheels: Vec<WheelDynamic>,
}

/// What one wheel did in a tick. The forces are means over the tick; the places are the end
/// of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelTick {
    /// Whether the wheel stood on something at the end of the tick.
    pub contact: bool,
    /// How far the spring was compressed, metres from its rest.
    pub compression_m: f64,
    /// How fast it was being compressed, metres per second.
    pub rate_mps: f64,
    /// The spring's own force, newtons.
    pub spring_force_n: f64,
    /// What the stops added, newtons.
    pub stop_force_n: f64,
    /// What the anti-roll bar added, newtons.
    pub bar_force_n: f64,
    /// What the strut's damper gave, newtons.
    pub damper_force_n: f64,
    /// What the strut gave the chassis along its axis, newtons.
    pub strut_force_n: f64,
    /// What the wheel gave the ground, newtons: the tyre's force, or for a tyre-less wheel
    /// the force of the library's model.
    pub normal_force_n: f64,
    /// How far the tyre was squashed, metres; 0 without a tyre.
    pub tyre_deflection_m: f64,
    /// The most the tyre gave the ground in the tick, newtons.
    pub tyre_peak_force_n: f64,
    /// How often the tyre has landed on its rim.
    pub rim_strikes: u64,
    /// Whether the tyre was on its rim at the end of the tick.
    pub on_rim: bool,
}

impl WheelTick {
    /// A wheel no tick has touched: in the air, at rest, nothing forced.
    pub fn quiet() -> WheelTick {
        WheelTick {
            contact: false,
            compression_m: 0.0,
            rate_mps: 0.0,
            spring_force_n: 0.0,
            stop_force_n: 0.0,
            bar_force_n: 0.0,
            damper_force_n: 0.0,
            strut_force_n: 0.0,
            normal_force_n: 0.0,
            tyre_deflection_m: 0.0,
            tyre_peak_force_n: 0.0,
            rim_strikes: 0,
            on_rim: false,
        }
    }
}

/// What the wheels did to the chassis in a tick ([`VehicleModel::step`]).
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleTick {
    /// The force the wheels gave the chassis, the mean over the tick, newtons, without its
    /// weight.
    pub force: V3,
    /// The torque about the centre of mass, the mean over the tick, newton-metres.
    pub torque: V3,
    /// Per wheel, in the order of the model.
    pub wheels: Vec<WheelTick>,
    /// Where the copy of the chassis ended the tick: where the body comes out once the
    /// library has stepped it under the tick's force, to within what holding the force costs
    /// ([`landing`] makes it exact).
    pub copy_position: V3,
    /// How the copy was turned at the end of the tick, `(x, y, z, w)`.
    pub copy_rotation: [f64; 4],
    /// How fast the copy moved at the end of the tick, metres per second.
    pub copy_velocity: V3,
    /// How fast the copy turned at the end of the tick, radians per second in the world.
    pub copy_angular: V3,
}

/// The velocities to lend the library's body for the length of one tick so that it lands
/// where the copy of the chassis did ([`landing`]): the body moves by the miss, and the
/// velocities are taken off again at the end of the step, so nothing else ever sees them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    /// Metres per second, in the world.
    pub linear: V3,
    /// Radians per second, in the world.
    pub angular: V3,
}

impl Landing {
    /// Nothing lent.
    pub const NONE: Landing = Landing {
        linear: [0.0; 3],
        angular: [0.0; 3],
    };

    /// Whether anything is lent.
    pub fn is_none(&self) -> bool {
        self.linear == [0.0; 3] && self.angular == [0.0; 3]
    }
}

/// Where the library lands a body it steps under a force and a torque held over `dt`, with
/// its weight, in `substeps` substeps: its own arithmetic (a force changes the velocity, the
/// new velocity the place; the same for the turn about the centre of mass), mirrored so that
/// a landing can be told apart from a miss.
pub fn library_landing(
    chassis: &Chassis,
    force: V3,
    torque: V3,
    gravity: V3,
    substeps: u32,
    dt: f64,
) -> (V3, [f64; 4]) {
    let substeps = substeps.max(1);
    let h = dt / f64::from(substeps);
    let inv_mass = 1.0 / chassis.mass;
    let mut v = chassis.velocity;
    let mut w = chassis.angular;
    let mut p = chassis.position;
    let mut q = chassis.rotation;
    for _ in 0..substeps {
        let acceleration = add(scale(force, inv_mass), gravity);
        v = add(v, scale(acceleration, h));
        w = add(w, scale(mat_vec(chassis.inverse_inertia, torque), h));
        p = add(p, scale(v, h));
        if let Some(turn) = integrate(q, w, h) {
            q = turn;
        }
    }
    (p, q)
}

/// What to lend the library's body over the step that follows `chassis`: the body lands
/// where the copy ended the tick, when the library steps it under the tick's mean force in
/// `substeps` substeps. A constant force over a tick brings the body to the copy's velocity
/// but, the force having varied within the tick, not quite to its place: a miss of a
/// twentieth of a millimetre in ride motion, which a wheel without any damping would turn
/// into a hop that grows. Lent for the tick, the body comes out exactly where the copy did,
/// and whatever else touched it in the step (a contact, a command) still counts. A miss
/// beyond [`LAND_MAX_M`] or [`LAND_MAX_RAD`] is not the hold's doing and is left alone.
pub fn landing(
    chassis: &Chassis,
    tick: &VehicleTick,
    gravity: V3,
    substeps: u32,
    dt: f64,
) -> Landing {
    if !(dt.is_finite() && dt > 0.0) {
        return Landing::NONE;
    }
    let (place, turn) = library_landing(chassis, tick.force, tick.torque, gravity, substeps, dt);
    let miss = sub(tick.copy_position, place);
    let angle = rotation_between(turn, tick.copy_rotation);
    if norm(miss) > LAND_MAX_M || norm(angle) > LAND_MAX_RAD {
        return Landing::NONE;
    }
    Landing {
        linear: scale(miss, 1.0 / dt),
        angular: scale(angle, 1.0 / dt),
    }
}

/// A wheel's strut and axle in the world at a tick ([`wheel_frame`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelFrame {
    /// Where its strut hangs from, metres in the world.
    pub mount: V3,
    /// The way it hangs, of length 1.
    pub axis: V3,
    /// Its axle, of length 1, turned by the steering.
    pub axle: V3,
}

/// A wheel's frame in the world: `mount` is where its strut hangs from, from the centre of
/// mass, in the frame of the chassis's body; the strut hangs along the
/// body's -y and the axle is its +x (so the wheel rolls towards -z, the facing), turned
/// about the body's +y by `steer` radians: positive to the left, as for the entity's yaw.
pub fn wheel_frame(chassis: &Chassis, mount: V3, steer: f64) -> WheelFrame {
    let mount = add(chassis.position, rotate(chassis.rotation, mount));
    let axis = rotate(chassis.rotation, DOWN);
    let turned = from_axis_angle(rotate(chassis.rotation, UP), steer)
        .map_or(chassis.rotation, |turn| quat_mul(turn, chassis.rotation));
    WheelFrame {
        mount,
        axis,
        axle: rotate(turned, RIGHT),
    }
}

/// `a . b`: the rotation `b`, then `a`.
fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// The rotation of `angle` radians about the unit vector `axis`; `None` for a vector that
/// is not one, or an angle that is not finite.
fn from_axis_angle(axis: V3, angle: f64) -> Option<[f64; 4]> {
    let axis = unit3(axis)?;
    if !angle.is_finite() {
        return None;
    }
    let (sin, cos) = ((angle * 0.5).psin(), (angle * 0.5).pcos());
    Some([axis[0] * sin, axis[1] * sin, axis[2] * sin, cos])
}

/// The inverse of a 3 by 3 matrix; `None` when it has none to speak of.
pub fn mat_inverse(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let at = |i: usize, j: usize| m.get(i).and_then(|row| row.get(j)).copied();
    // The determinant of what is left of `m` without row `i` and column `j`.
    let minor = |i: usize, j: usize| -> Option<f64> {
        let (a, b) = if i == 0 {
            (1, 2)
        } else if i == 1 {
            (0, 2)
        } else {
            (0, 1)
        };
        let (c, d) = if j == 0 {
            (1, 2)
        } else if j == 1 {
            (0, 2)
        } else {
            (0, 1)
        };
        Some(at(a, c)? * at(b, d)? - at(a, d)? * at(b, c)?)
    };
    let det = at(0, 0)? * minor(0, 0)? - at(0, 1)? * minor(0, 1)? + at(0, 2)? * minor(0, 2)?;
    if !det.is_finite() || det.abs() <= 1.0e-300 {
        return None;
    }
    let mut rows: Vec<[f64; 3]> = Vec::new();
    for i in 0..3 {
        let mut row = [0.0; 3];
        for (j, slot) in row.iter_mut().enumerate() {
            let sign = if (i + j) % 2 == 0 { 1.0 } else { -1.0 };
            let value = sign * minor(j, i)? / det;
            if !value.is_finite() {
                return None;
            }
            *slot = value;
        }
        rows.push(row);
    }
    let mut rows = rows.into_iter();
    let out = [rows.next()?, rows.next()?, rows.next()?];
    Some(out)
}

/// How much of the sideways velocity at a contact the tyre resists: the library's own
/// value, kept until the second step gives the tyre its own forces.
pub const SIDE_FRICTION_STIFFNESS: f64 = 1.0;
/// How much of the forward impulse is applied: the library's own share.
pub const FORWARD_SHARE: f64 = 0.5;
/// How the library damps a sideways relative velocity: its own number.
pub const CONTACT_DAMPING: f64 = 0.2;
/// How high along the body's up the side impulse is applied, as a share not moved down to
/// the centre of mass: the library's own value, which keeps a vehicle from rolling over
/// in a turn as easily as the impulse at the ground would make it.
pub const ROLL_INFLUENCE: f64 = 0.1;

/// What a wheel asks of its tyre over a tick, for [`grip`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GripInput {
    /// The engine's force on the wheel, newtons along its rolling direction; 0 without.
    pub engine_force_n: f64,
    /// The most the brake may hold with, newton-seconds over the tick; 0 without.
    pub brake_cap_ns: f64,
}

/// What a wheel stands on, for [`grip`]: the tick's readings of a wheel in contact.
#[derive(Clone, Copy, Debug)]
pub struct GripGround<'a> {
    /// A point of the contact.
    pub point: V3,
    /// The ground's normal there, of length 1.
    pub normal: V3,
    /// The wheel's axle, steered, of length 1.
    pub axle: V3,
    /// The load on the tyre, newtons.
    pub load_n: f64,
    /// The share of the load the tyre's grip may be.
    pub friction_slip: f64,
    /// A moving body it stands on, if any.
    pub on: Option<&'a Chassis>,
}

/// What the tyres gave the chassis over a tick ([`grip`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Grip {
    /// Per wheel: the impulse along its rolling direction, newton-seconds.
    pub forward_impulse_ns: Vec<f64>,
    /// Per wheel: the impulse along its axle, newton-seconds.
    pub side_impulse_ns: Vec<f64>,
    /// Per wheel: the share of what it asked that it kept. 1 when the tyre holds.
    pub skid: Vec<f64>,
    /// Per wheel: how fast the wheel slides sideways over what it stands on, metres per
    /// second; 0 in the air.
    pub side_speed_mps: Vec<f64>,
    /// The impulse all the tyres gave the chassis, newton-seconds.
    pub impulse_ns: V3,
    /// Its moment about the centre of mass, newton-metre-seconds.
    pub moment_nms: V3,
}

/// The velocity of a body at `point`, and the two numbers the library's contact formulas
/// are built on: how easily an impulse along `dir` at the point changes the velocity of
/// the chassis relative to `other` along `dir` (its diagonal, and its inverse), and that
/// relative velocity.
fn contact_terms(
    chassis: &Chassis,
    point: V3,
    other: Option<&Chassis>,
    dir: V3,
) -> Option<(f64, f64)> {
    let arm = sub(point, chassis.position);
    let mut velocity = add(chassis.velocity, cross(chassis.angular, arm));
    let twist = cross(arm, dir);
    let inverse = mat_vec(chassis.inverse_inertia, twist);
    // The library takes the inverse inertia's product with itself here.
    let mut diagonal = 1.0 / chassis.mass + dot(inverse, inverse);
    if let Some(other) = other.filter(|other| other.mass.is_finite() && other.mass > 0.0) {
        let arm = sub(point, other.position);
        velocity = sub(velocity, add(other.velocity, cross(other.angular, arm)));
        let twist = cross(arm, scale(dir, -1.0));
        let inverse = mat_vec(other.inverse_inertia, twist);
        diagonal += 1.0 / other.mass + dot(inverse, inverse);
    }
    let relative = dot(dir, velocity);
    if !(diagonal.is_finite() && diagonal > 0.0 && relative.is_finite()) {
        return None;
    }
    Some((diagonal, relative))
}

/// The library's way of a brake at a wheel, for [`grip`]: how easily an impulse along
/// `dir` at `point` stops the chassis relative to `other` along `dir` (the inverse of
/// that diagonal), and that relative velocity.
fn brake_terms(
    chassis: &Chassis,
    point: V3,
    other: Option<&Chassis>,
    dir: V3,
) -> Option<(f64, f64)> {
    let mut denominator = 0.0;
    let mut velocity = [0.0; 3];
    let mut arm = sub(point, chassis.position);
    let mut twist = cross(arm, dir);
    let mut inverse = mat_vec(chassis.inverse_inertia, twist);
    denominator += 1.0 / chassis.mass + dot(dir, cross(inverse, arm));
    velocity = add(velocity, add(chassis.velocity, cross(chassis.angular, arm)));
    if let Some(other) = other.filter(|other| other.mass.is_finite() && other.mass > 0.0) {
        arm = sub(point, other.position);
        twist = cross(arm, dir);
        inverse = mat_vec(other.inverse_inertia, twist);
        denominator += 1.0 / other.mass + dot(dir, cross(inverse, arm));
        velocity = sub(velocity, add(other.velocity, cross(other.angular, arm)));
    }
    let relative = dot(dir, velocity);
    if !(denominator.is_finite() && denominator > 0.0 && relative.is_finite()) {
        return None;
    }
    Some((1.0 / denominator, relative))
}

/// Today's grip of the tyres: the model of the library's ray-cast controller, carried as
/// it is until the second step of the roadmap gives the tyre its own longitudinal and
/// lateral forces, and read here through the new wheel. Each wheel in contact resists
/// the sideways velocity of its contact point with an impulse along its axle, steered and
/// laid level with the ground, damped by a fifth of what would cancel it; the engine
/// pushes along the rolling direction (the ground's normal crossed with the axle) with
/// whole, as in the library, which only weighs half of it in its circle; the brake holds with at most its cap; and
/// no wheel gives more than its load over the tick times its `friction_slip`, in any
/// direction together: past that it slides, and both impulses shrink to the circle. The
/// side impulse is applied near the ground, a tenth of the way to the centre of mass.
pub fn grip(chassis: &Chassis, ground: &[GripGround], input: &[GripInput], dt: f64) -> Grip {
    let count = ground.len();
    let mut out = Grip {
        forward_impulse_ns: vec![0.0; count],
        side_impulse_ns: vec![0.0; count],
        skid: vec![1.0; count],
        side_speed_mps: vec![0.0; count],
        impulse_ns: [0.0; 3],
        moment_nms: [0.0; 3],
    };
    if !(dt.is_finite() && dt > 0.0) {
        return out;
    }
    let on_ground = count as f64;
    let mut directions: Vec<(V3, V3)> = Vec::with_capacity(count);
    let mut sliding = false;
    for ((g, input), i) in ground.iter().zip(input.iter()).zip(0..count) {
        // The axle laid level, and the rolling direction on the plane.
        let axle = unit3(sub(g.axle, scale(g.normal, dot(g.axle, g.normal)))).unwrap_or([0.0; 3]);
        let forward = unit3(cross(g.normal, axle)).unwrap_or([0.0; 3]);
        directions.push((axle, forward));
        let load = if g.load_n.is_finite() && g.load_n > 0.0 {
            g.load_n
        } else {
            0.0
        };
        let Some((diagonal, relative)) = contact_terms(chassis, g.point, g.on, axle) else {
            continue;
        };
        let arm = sub(g.point, chassis.position);
        if let Some(slot) = out.side_speed_mps.get_mut(i) {
            *slot = dot(axle, add(chassis.velocity, cross(chassis.angular, arm)));
        }
        let side = -CONTACT_DAMPING * relative / diagonal * SIDE_FRICTION_STIFFNESS;
        let rolling = if input.engine_force_n != 0.0 {
            input.engine_force_n * dt
        } else if input.brake_cap_ns != 0.0 {
            brake_terms(chassis, g.point, g.on, forward)
                .map(|(inverse, relative)| {
                    (-relative * inverse / on_ground)
                        .clamp(-input.brake_cap_ns.abs(), input.brake_cap_ns.abs())
                })
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let (x, y) = (rolling * FORWARD_SHARE, side);
        let asked = x * x + y * y;
        let most = load * dt * g.friction_slip;
        if asked > most * most {
            sliding = true;
            let factor = if asked > 0.0 {
                most / asked.sqrt()
            } else {
                1.0
            };
            if let Some(slot) = out.skid.get_mut(i) {
                *slot = if factor.is_finite() { factor } else { 0.0 };
            }
        }
        if let Some(slot) = out.forward_impulse_ns.get_mut(i) {
            *slot = rolling;
        }
        if let Some(slot) = out.side_impulse_ns.get_mut(i) {
            *slot = side;
        }
    }
    if sliding {
        for (i, skid) in out.skid.iter().enumerate() {
            if *skid < 1.0 {
                if let Some(slot) = out.forward_impulse_ns.get_mut(i) {
                    *slot *= skid;
                }
                if let Some(slot) = out.side_impulse_ns.get_mut(i) {
                    *slot *= skid;
                }
            }
        }
    }
    let up = rotate(chassis.rotation, UP);
    for ((g, (axle, forward)), i) in ground.iter().zip(directions.iter()).zip(0..count) {
        let mut point = g.point;
        let ahead = scale(
            *forward,
            out.forward_impulse_ns.get(i).copied().unwrap_or(0.0),
        );
        add_to(&mut out.impulse_ns, ahead);
        add_to(
            &mut out.moment_nms,
            cross(sub(point, chassis.position), ahead),
        );
        let sideways = scale(*axle, out.side_impulse_ns.get(i).copied().unwrap_or(0.0));
        point = sub(
            point,
            scale(
                up,
                dot(up, sub(point, chassis.position)) * (1.0 - ROLL_INFLUENCE),
            ),
        );
        add_to(&mut out.impulse_ns, sideways);
        add_to(
            &mut out.moment_nms,
            cross(sub(point, chassis.position), sideways),
        );
    }
    out
}

/// What is wrong with numbers handed to the model.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelError {
    /// The numbers are out of their range or inconsistent; the sentence says which.
    Bad(String),
    /// A spring is too stiff, or a damper too strong, for the mass it acts on at the
    /// vehicle's substeps: the field to change and a sentence with the nearest valid value.
    Unstable {
        /// The field an error names, relative to the vehicle: `wheels[2].wheel_mass_kg`.
        field: String,
        /// The sentence.
        message: String,
    },
}

impl ModelError {
    /// The sentence of the error.
    pub fn message(&self) -> &str {
        match self {
            ModelError::Bad(message) | ModelError::Unstable { message, .. } => message,
        }
    }

    /// The field an error names, when it names one.
    pub fn field(&self) -> Option<&str> {
        match self {
            ModelError::Bad(_) => None,
            ModelError::Unstable { field, .. } => Some(field),
        }
    }
}

/// Why a tick could not be stepped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DynamicsError {
    /// The ground or the state does not have one entry per wheel.
    Mismatch,
    /// Something handed over, or something the step made, is not a finite number. The state
    /// is as it was, and the caller leaves the body alone.
    NotFinite,
}

impl fmt::Display for DynamicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DynamicsError::Mismatch => {
                write!(f, "the ground does not have one plane for each wheel")
            }
            DynamicsError::NotFinite => write!(f, "a number is not finite"),
        }
    }
}

impl WheelSpec {
    /// Whether the wheel has a tyre: any of the tyre fields is given.
    pub fn has_tyre(&self) -> bool {
        self.wheel_mass_kg.is_some()
            || self.tyre_pressure_kpa.is_some()
            || self.tyre_width_m.is_some()
            || self.tyre_sidewall_m.is_some()
            || self.tyre_damping_n_s_per_m.is_some()
    }
}

/// `value` rounded up to a multiple of `step`, written with as many decimals as `step` has:
/// "53.12", not the sum's own 53.120000000000005.
fn ceil_to(value: f64, step: f64) -> String {
    let up = (value / step).ceil();
    let mut decimals = 0;
    let mut digits = step;
    while digits < 1.0 && decimals < 6 {
        digits *= 10.0;
        decimals += 1;
    }
    format!("{:.*}", decimals, up * step)
}

/// The least number of substeps of a tick of `dt` that gives a step no longer than the
/// inverse of `rate`: the ring rate of a spring on a mass, or a damper's rate over the mass
/// it acts on. `None` when even the most substeps would not do.
fn substeps_for_rate(rate: f64, dt: f64) -> Option<u32> {
    if !(rate.is_finite() && dt.is_finite()) {
        return None;
    }
    let needed = (dt * rate.max(0.0)).ceil();
    if needed < 1.0 {
        return Some(1);
    }
    let needed = needed as u32;
    (1..=VEHICLE_WHEEL_SUBSTEPS_MAX)
        .contains(&needed)
        .then_some(needed)
}

impl VehicleModel {
    /// The model of `spec` on a body of `body_mass` kilograms: a spring and damper given for
    /// each kilogram become the body's own, the tyre's stiffness follows from its section,
    /// and the fields left out take their defaults. The fence: nothing handed over is trusted.
    pub fn resolve(spec: &VehicleSpec, body_mass: f64) -> Result<VehicleModel, ModelError> {
        let bad = |field: String, value: f64, expected: String| {
            ModelError::Bad(format!("`{field}` is {value}, and it must be {expected}"))
        };
        if !(body_mass.is_finite() && body_mass > 0.0) {
            return Err(ModelError::Bad(format!(
                "a vehicle needs a body of a mass above 0 kilograms, and this one is {body_mass}"
            )));
        }
        if spec.wheels.is_empty() || spec.wheels.len() > VEHICLE_WHEELS_MAX {
            return Err(ModelError::Bad(format!(
                "a vehicle needs 1 to {VEHICLE_WHEELS_MAX} wheels, and this one has {}",
                spec.wheels.len()
            )));
        }
        if spec.substeps < 1 || spec.substeps > VEHICLE_WHEEL_SUBSTEPS_MAX {
            return Err(bad(
                "wheel_substeps".into(),
                f64::from(spec.substeps),
                format!("a whole number from 1 to {VEHICLE_WHEEL_SUBSTEPS_MAX}"),
            ));
        }
        // Each bar joins two different wheels, and a wheel is on at most one bar.
        let mut bar_of: Vec<Option<(usize, f64)>> = vec![None; spec.wheels.len()];
        for (index, bar) in spec.anti_roll.iter().enumerate() {
            let [left, right] = bar.wheels;
            if left == right
                || left >= spec.wheels.len()
                || right >= spec.wheels.len()
                || bar_of.get(left).copied().flatten().is_some()
                || bar_of.get(right).copied().flatten().is_some()
            {
                return Err(ModelError::Bad(format!(
                    "`anti_roll[{index}]` joins wheels {left} and {right}, and it must join two \
                     different wheels that are on no other bar"
                )));
            }
            if !(bar.n_per_m.is_finite()
                && bar.n_per_m >= 0.0
                && bar.n_per_m <= ANTI_ROLL_MAX_N_PER_M)
            {
                return Err(bad(
                    format!("anti_roll[{index}].n_per_m"),
                    bar.n_per_m,
                    "a finite number from 0 to 100000000".into(),
                ));
            }
            if let Some(l) = bar_of.get_mut(left) {
                *l = Some((right, bar.n_per_m));
            }
            if let Some(r) = bar_of.get_mut(right) {
                *r = Some((left, bar.n_per_m));
            }
        }
        let mut wheels = Vec::with_capacity(spec.wheels.len());
        for (index, wheel) in spec.wheels.iter().enumerate() {
            let at = |field: &str| format!("wheels[{index}].{field}");
            let spring_given = wheel.spring_n_per_m.is_some();
            let spring = match wheel.spring_n_per_m {
                Some(k) => {
                    if !(k.is_finite() && k > 0.0 && k <= WHEEL_SPRING_MAX_N_PER_M) {
                        return Err(bad(
                            at("spring_n_per_m"),
                            k,
                            "above 0 and at most 1e8".into(),
                        ));
                    }
                    k
                }
                None => wheel.stiffness * body_mass,
            };
            let damper_given = wheel.bump_n_s_per_m.is_some() || wheel.rebound_n_s_per_m.is_some();
            let rate = |given: Option<f64>, field: &str| -> Result<f64, ModelError> {
                match given {
                    Some(v) => {
                        if !(v.is_finite() && (0.0..=WHEEL_DAMPER_MAX_N_S_PER_M).contains(&v)) {
                            return Err(bad(at(field), v, "a finite number from 0 to 1e6".into()));
                        }
                        Ok(v)
                    }
                    None => Ok(wheel.damping * body_mass),
                }
            };
            let bump = rate(wheel.bump_n_s_per_m, "bump_n_s_per_m")?;
            let rebound = rate(wheel.rebound_n_s_per_m, "rebound_n_s_per_m")?;
            let travel = wheel.travel_m.unwrap_or(wheel.rest_length);
            if !(travel.is_finite() && travel > 0.0 && travel <= WHEEL_SUSPENSION_MAX_M) {
                return Err(bad(at("travel_m"), travel, "above 0 and at most 50".into()));
            }
            let bump_stop = wheel.bump_stop_m.unwrap_or(WHEEL_BUMP_STOP_DEFAULT_M);
            if !(bump_stop.is_finite() && bump_stop > 0.0 && bump_stop < travel) {
                return Err(bad(
                    at("bump_stop_m"),
                    bump_stop,
                    format!("above 0 and within the travel of {travel} metres"),
                ));
            }
            // The tyre: any of its fields turns it on, the rest take their defaults.
            let tyre = if wheel.has_tyre() {
                let mass = wheel.wheel_mass_kg.unwrap_or(WHEEL_MASS_DEFAULT_KG);
                if !(mass.is_finite() && (WHEEL_MASS_MIN_KG..=WHEEL_MASS_MAX_KG).contains(&mass)) {
                    return Err(bad(
                        at("wheel_mass_kg"),
                        mass,
                        "a finite number from 1 to 2000".into(),
                    ));
                }
                let pressure = wheel.tyre_pressure_kpa.unwrap_or(TYRE_PRESSURE_DEFAULT_KPA);
                if !(pressure.is_finite() && (0.0..=TYRE_PRESSURE_MAX_KPA).contains(&pressure)) {
                    return Err(bad(
                        at("tyre_pressure_kpa"),
                        pressure,
                        "a finite number from 0 to 1500".into(),
                    ));
                }
                let width = wheel.tyre_width_m.unwrap_or(TYRE_WIDTH_DEFAULT_M);
                if !(width.is_finite() && width > 0.0 && width <= TYRE_WIDTH_MAX_M) {
                    return Err(bad(
                        at("tyre_width_m"),
                        width,
                        "a finite number above 0 and at most 2".into(),
                    ));
                }
                let sidewall = wheel.tyre_sidewall_m.unwrap_or(TYRE_SIDEWALL_DEFAULT_M);
                if !(sidewall.is_finite()
                    && sidewall > 0.0
                    && sidewall <= TYRE_SIDEWALL_MAX_M
                    && sidewall < wheel.radius)
                {
                    return Err(bad(
                        at("tyre_sidewall_m"),
                        sidewall,
                        format!(
                            "above 0 and below the wheel's radius of {} metres",
                            wheel.radius
                        ),
                    ));
                }
                let damping = wheel
                    .tyre_damping_n_s_per_m
                    .unwrap_or(TYRE_DAMPING_DEFAULT_N_S_PER_M);
                if !(damping.is_finite() && (0.0..=TYRE_DAMPING_MAX_N_S_PER_M).contains(&damping)) {
                    return Err(bad(
                        at("tyre_damping_n_s_per_m"),
                        damping,
                        "a finite number from 0 to 5000".into(),
                    ));
                }
                let stiffness_n_per_m =
                    TyreModel::stiffness_n_per_m(pressure, width, sidewall, wheel.radius);
                Some((
                    mass,
                    TyreModel {
                        pressure_kpa: pressure,
                        width_m: width,
                        sidewall_m: sidewall,
                        stiffness_n_per_m,
                        damping_n_s_per_m: damping,
                        rim_n_per_m: STOP_RATIO * stiffness_n_per_m,
                    },
                ))
            } else {
                None
            };
            let (mass_kg, tyre) = match tyre {
                Some((mass, tyre)) => (mass, Some(tyre)),
                None => (0.0, None),
            };
            wheels.push(WheelModel {
                position: wheel.position,
                radius_m: wheel.radius,
                strut: StrutModel {
                    rest_length_m: wheel.rest_length,
                    travel_m: travel,
                    spring_n_per_m: spring,
                    bump_n_s_per_m: bump,
                    rebound_n_s_per_m: rebound,
                    bump_stop_m: bump_stop,
                },
                bar: bar_of.get(index).copied().flatten(),
                tyre,
                mass_kg,
                friction_slip: wheel.friction_slip,
                drive: wheel.drive,
                steer: wheel.steer,
                spring_given,
                damper_given,
            });
        }
        Ok(VehicleModel {
            wheels,
            substeps: spec.substeps,
        })
    }

    /// The wheels' state at the start: the springs at their rest, nothing moving, the rim
    /// never landed on.
    pub fn new_state(&self) -> Dynamics {
        Dynamics {
            wheels: self
                .wheels
                .iter()
                .map(|_| WheelDynamic {
                    compression_m: 0.0,
                    rate_mps: 0.0,
                    rim_strikes: 0,
                })
                .collect(),
        }
    }

    /// Whether the springs and the dampers can be stepped at `dt / substeps` on a body of
    /// `body_mass` kilograms: the wheel's own springs against the wheel's mass, and each
    /// corner's share of the body against its spring at the end of its stop, its bar and its
    /// damper. The bound is 1 where the symplectic step diverges at 4. An error names the
    /// field to change and the nearest valid value, or the substeps that would do instead.
    pub fn check(&self, body_mass: f64, dt: f64) -> Result<(), ModelError> {
        let substeps = self.substeps.max(1);
        let h = dt / f64::from(substeps);
        let corner = body_mass / self.wheels.len() as f64;
        for (index, wheel) in self.wheels.iter().enumerate() {
            let at = |field: &str| format!("wheels[{index}].{field}");
            let strut = &wheel.strut;
            let bar = wheel.bar.map_or(0.0, |(_, k)| k);
            // The spring where the stop ends it is `STOP_RATIO` times stiffer than alone.
            let spring = strut.spring_n_per_m * (1.0 + STOP_RATIO) + bar;
            let damper = strut.bump_n_s_per_m.max(strut.rebound_n_s_per_m);
            let wheel_springs = wheel
                .tyre
                .as_ref()
                .map(|tyre| strut.spring_n_per_m + tyre.stiffness_n_per_m + bar);
            // What each bound needs of the substeps, and the least that satisfies them all:
            // the way out a sentence names is one that needs no second refusal.
            let needs = wheel_springs
                .map(|stiffness| substeps_for_rate((stiffness / wheel.mass_kg).sqrt(), dt))
                .into_iter()
                .chain([
                    substeps_for_rate((spring / corner).sqrt(), dt),
                    substeps_for_rate(damper / corner, dt),
                ]);
            let mut least = Some(1u32);
            for need in needs {
                least = match (least, need) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    _ => None,
                };
            }
            let or = match least {
                Some(n) if n <= VEHICLE_WHEEL_SUBSTEPS_MAX => {
                    format!(", or wheel_substeps {n} or more")
                }
                _ => format!(
                    ", or wheel_substeps above {VEHICLE_WHEEL_SUBSTEPS_MAX}, which is the most"
                ),
            };
            if let Some(stiffness) = wheel_springs {
                let least_mass = h * h * stiffness;
                if wheel.mass_kg < least_mass {
                    return Err(ModelError::Unstable {
                        field: at("wheel_mass_kg"),
                        message: format!(
                            "the wheel weighs {} kg, and its springs ({} newtons per metre) would \
                             ring on it at {substeps} substeps: give at least {} kg{or}",
                            wheel.mass_kg,
                            stiffness,
                            ceil_to(least_mass, 0.01)
                        ),
                    });
                }
            }
            if spring > corner / (h * h) {
                let scale = if wheel.spring_given { 1.0 } else { body_mass };
                let most = ((corner / (h * h) - bar) / (1.0 + STOP_RATIO) / scale).max(0.0);
                return Err(ModelError::Unstable {
                    field: at(if wheel.spring_given {
                        "spring_n_per_m"
                    } else {
                        "stiffness"
                    }),
                    message: format!(
                        "the spring is {} newtons per metre, and it would ring on a corner of {} \
                         kg at {substeps} substeps: give at most {}{}{or}",
                        strut.spring_n_per_m,
                        corner,
                        ceil_to(most, if wheel.spring_given { 1.0 } else { 0.1 }),
                        if wheel.spring_given {
                            ""
                        } else {
                            " for each kilogram of the body"
                        }
                    ),
                });
            }
            if damper > corner / h {
                let scale = if wheel.damper_given { 1.0 } else { body_mass };
                let field = if !wheel.damper_given {
                    "damping"
                } else if strut.bump_n_s_per_m >= strut.rebound_n_s_per_m {
                    "bump_n_s_per_m"
                } else {
                    "rebound_n_s_per_m"
                };
                return Err(ModelError::Unstable {
                    field: at(field),
                    message: format!(
                        "the damper gives {} newtons per metre per second, and it would ring on a \
                         corner of {} kg at {substeps} substeps: give at most {}{}{or}",
                        damper,
                        corner,
                        ceil_to(
                            corner / h / scale,
                            if wheel.damper_given { 1.0 } else { 0.1 }
                        ),
                        if wheel.damper_given {
                            ""
                        } else {
                            " for each kilogram of the body"
                        }
                    ),
                });
            }
        }
        Ok(())
    }
}

/// Where a wheel stands in a substep.
#[derive(Clone, Copy)]
struct Placing {
    /// The strut's mount, in the world.
    mount: V3,
    /// The mount as seen from the centre of mass.
    r: V3,
    /// How the mount moves.
    v_mount: V3,
    /// The plane's normal, of length 1; up when there is no plane.
    n: V3,
    /// `- normal . axis`: 1 on level ground.
    cos: f64,
    /// The wheel can stand on the plane: there is one, and it is not a wall.
    on_plane: bool,
    /// A point of the plane.
    point: V3,
    /// How far the spring is compressed at the start of the substep.
    compression: f64,
}

/// What a wheel gave over a tick, summed over the substeps, and where it ended.
#[derive(Default)]
struct WheelSums {
    spring: f64,
    stop: f64,
    bar: f64,
    damper: f64,
    strut: f64,
    normal: f64,
    peak: f64,
    contact: bool,
    compression: f64,
    rate: f64,
    deflection: f64,
    on_rim: bool,
}

impl VehicleModel {
    /// Steps the wheels, and with them a copy of the chassis, over `dt`: `ground` holds the
    /// plane each wheel's cast met, in the order of the model, and `chassis` is the body as it
    /// stands at the start of the tick. The force and the torque are the means over the tick
    /// of what the wheels gave the chassis, without its weight; the torque is about its
    /// centre of mass. `state` is left as the tick ended it. A body the step cannot make
    /// sense of (not finite) changes nothing: the state is as it was and the error says so.
    pub fn step(
        &self,
        state: &mut Dynamics,
        chassis: &Chassis,
        ground: &[Option<ContactPlane>],
        gravity: V3,
        dt: f64,
    ) -> Result<VehicleTick, DynamicsError> {
        let count = self.wheels.len();
        if ground.len() != count || state.wheels.len() != count {
            return Err(DynamicsError::Mismatch);
        }
        let saved = state.clone();
        match self.step_inner(state, chassis, ground, gravity, dt) {
            Ok(tick) => Ok(tick),
            Err(error) => {
                *state = saved;
                Err(error)
            }
        }
    }

    fn step_inner(
        &self,
        state: &mut Dynamics,
        chassis: &Chassis,
        ground: &[Option<ContactPlane>],
        gravity: V3,
        dt: f64,
    ) -> Result<VehicleTick, DynamicsError> {
        let count = self.wheels.len();
        let substeps = self.substeps.max(1);
        let h = dt / f64::from(substeps);
        let Some(q0) = unit(chassis.rotation) else {
            return Err(DynamicsError::NotFinite);
        };
        let finite = |v: V3| v.iter().all(|c| c.is_finite());
        if !(h.is_finite() && h > 0.0)
            || !(chassis.mass.is_finite() && chassis.mass > 0.0)
            || !finite(chassis.position)
            || !finite(chassis.velocity)
            || !finite(chassis.angular)
            || !finite(gravity)
            || !chassis
                .inverse_inertia
                .iter()
                .flatten()
                .all(|c| c.is_finite())
        {
            return Err(DynamicsError::NotFinite);
        }
        // The copy.
        let mut p = chassis.position;
        let mut q = q0;
        let mut v = chassis.velocity;
        let mut w = chassis.angular;
        let inv_mass = 1.0 / chassis.mass;
        let mut force_sum = V3::default();
        let mut torque_sum = V3::default();
        let mut sums: Vec<WheelSums> = (0..count).map(|_| WheelSums::default()).collect();
        for _ in 0..substeps {
            let axis = rotate(q, DOWN);
            // Where each wheel stands, and how far its spring is compressed.
            let mut placing: Vec<Placing> = Vec::with_capacity(count);
            for (i, wheel) in self.wheels.iter().enumerate() {
                let mount = add(p, rotate(q, wheel.position));
                let r = sub(mount, p);
                let v_mount = add(v, cross(w, r));
                let (n, cos, on_plane, point) = match ground.get(i).copied().flatten() {
                    Some(plane) if finite(plane.point) => match unit3(plane.normal) {
                        Some(n) => {
                            let cos = -dot(n, axis);
                            (n, cos, cos >= CONTACT_COS_MIN, plane.point)
                        }
                        None => (UP, 1.0, false, plane.point),
                    },
                    _ => (UP, 1.0, false, chassis.position),
                };
                let compression = match wheel.tyre {
                    Some(_) => state.wheels.get(i).map_or(0.0, |d| d.compression_m),
                    None => legacy_compression(wheel, mount, n, cos, on_plane, point),
                };
                placing.push(Placing {
                    mount,
                    r,
                    v_mount,
                    n,
                    cos,
                    on_plane,
                    point,
                    compression,
                });
            }
            // What the copy is held by from where everything is: the springs, the stops, the
            // bars and the tyres, for every wheel; the tyre-less wheel's damper too, which
            // needs nothing solved.
            let mut force = V3::default();
            let mut torque = V3::default();
            let mut held: Vec<Held> = Vec::with_capacity(count);
            for (i, wheel) in self.wheels.iter().enumerate() {
                let Some(at) = placing.get(i).copied() else {
                    return Err(DynamicsError::Mismatch);
                };
                let (spring, stop) = wheel.strut.spring_force(at.compression);
                let bar = match wheel.bar {
                    Some((j, k)) => {
                        k * (at.compression - placing.get(j).map_or(0.0, |o| o.compression))
                    }
                    None => 0.0,
                };
                match &wheel.tyre {
                    Some(tyre) => {
                        let along = scale(axis, -(spring + stop + bar));
                        add_to(&mut force, along);
                        add_to(&mut torque, cross(at.r, along));
                        let (deflection, touching) = tyre_deflection(wheel, &at, axis);
                        let f_tyre = if touching {
                            tyre.stiffness_n_per_m * deflection
                                + if deflection > tyre.sidewall_m {
                                    tyre.rim_n_per_m * (deflection - tyre.sidewall_m)
                                } else {
                                    0.0
                                }
                        } else {
                            0.0
                        };
                        let contact = wheel_contact(
                            at.point,
                            at.n,
                            at.mount,
                            axis,
                            wheel.strut.rest_length_m - at.compression,
                        );
                        if touching {
                            let across = scale(sub(at.n, scale(axis, -at.cos)), f_tyre);
                            add_to(&mut force, across);
                            add_to(&mut torque, cross(sub(contact, p), across));
                        }
                        held.push(Held::Tyre {
                            spring,
                            stop,
                            bar,
                            f_tyre,
                            touching,
                            deflection,
                            contact,
                        });
                    }
                    None => {
                        // The library's model: the strut's force shared by the cosine, never
                        // pulling, the damper by the relative velocity at the ground.
                        let mut f_strut = 0.0;
                        let mut f_n = 0.0;
                        let mut damper = 0.0;
                        let mut rel = 0.0;
                        if at.on_plane {
                            let along_axis = dot(axis, at.n);
                            if along_axis < 0.0 {
                                let ray = dot(sub(at.point, at.mount), at.n) / along_axis;
                                let hit = add(at.mount, scale(axis, ray));
                                let v_hit = add(v, cross(w, sub(hit, p)));
                                rel = dot(at.n, v_hit) / at.cos;
                                let c = if rel < 0.0 {
                                    wheel.strut.bump_n_s_per_m
                                } else {
                                    wheel.strut.rebound_n_s_per_m
                                };
                                damper = -c * rel;
                                f_strut = spring + stop + bar + damper;
                                f_n = (f_strut / at.cos).max(0.0);
                                let given = scale(at.n, f_n);
                                add_to(&mut force, given);
                                add_to(&mut torque, cross(sub(hit, p), given));
                            }
                        }
                        held.push(Held::Rigid {
                            spring,
                            stop,
                            bar,
                            f_strut,
                            f_n,
                            damper,
                            rel,
                            contact: f_n > 0.0,
                            compression: at.compression,
                        });
                    }
                }
            }
            // How the copy accelerates under all of that and its weight: a wheel with a tyre
            // is stepped in that accelerating frame.
            let a_c = scale(add(force, scale(gravity, chassis.mass)), inv_mass);
            let alpha = mat_vec(chassis.inverse_inertia, torque);
            // The dampers of the wheels with a tyre, solved for the end of the substep, and
            // every wheel's share of the tick.
            for (i, wheel) in self.wheels.iter().enumerate() {
                let (Some(at), Some(sums_i)) = (placing.get(i).copied(), sums.get_mut(i)) else {
                    return Err(DynamicsError::Mismatch);
                };
                match held.get(i) {
                    Some(Held::Rigid {
                        spring,
                        stop,
                        bar,
                        f_strut,
                        f_n,
                        damper,
                        rel,
                        contact,
                        compression,
                    }) => {
                        sums_i.spring += spring * h;
                        sums_i.stop += stop * h;
                        sums_i.bar += bar * h;
                        sums_i.damper += damper * h;
                        sums_i.strut += f_strut * h;
                        sums_i.normal += f_n * h;
                        sums_i.peak = sums_i.peak.max(*f_n);
                        sums_i.contact = *contact;
                        sums_i.compression = *compression;
                        sums_i.rate = -rel;
                    }
                    Some(Held::Tyre {
                        spring,
                        stop,
                        bar,
                        f_tyre,
                        touching,
                        deflection,
                        contact,
                    }) => {
                        let (Some(tyre), Some(dynamic)) = (&wheel.tyre, state.wheels.get_mut(i))
                        else {
                            return Err(DynamicsError::Mismatch);
                        };
                        let m = wheel.mass_kg;
                        let a_mount = if false {
                            a_c
                        } else {
                            add(a_c, add(cross(alpha, at.r), cross(w, cross(w, at.r))))
                        };
                        let a_m = dot(a_mount, axis);
                        let strut = &wheel.strut;
                        let c_s = if dynamic.rate_mps >= 0.0 {
                            strut.bump_n_s_per_m
                        } else {
                            strut.rebound_n_s_per_m
                        };
                        let g_a = dot(gravity, axis);
                        let vn = dot(at.v_mount, at.n);
                        // The wheel's equation along the strut, its damper and the tyre's
                        // taken at the end of the substep.
                        let (rate, ddot) = if *touching {
                            let a0 = m * a_m - (spring + stop + bar) + f_tyre * at.cos - m * g_a;
                            let denom = m / h + c_s + tyre.damping_n_s_per_m * at.cos * at.cos;
                            let rhs = m / h * dynamic.rate_mps + a0
                                - tyre.damping_n_s_per_m * at.cos * vn;
                            let rate = rhs / denom;
                            (rate, -rate * at.cos - vn)
                        } else {
                            let a0 = m * a_m - (spring + stop + bar) - m * g_a;
                            ((m / h * dynamic.rate_mps + a0) / (m / h + c_s), 0.0)
                        };
                        let compression = dynamic.compression_m + h * rate;
                        let squashed = deflection + h * ddot;
                        // The rim lands: the tyre goes past its sidewall in this substep.
                        if *touching && *deflection <= tyre.sidewall_m && squashed > tyre.sidewall_m
                        {
                            dynamic.rim_strikes = dynamic.rim_strikes.saturating_add(1);
                        }
                        dynamic.compression_m = compression;
                        dynamic.rate_mps = rate;
                        let damper = c_s * rate;
                        let along = scale(axis, -damper);
                        add_to(&mut force, along);
                        add_to(&mut torque, cross(at.r, along));
                        if *touching {
                            let across = scale(
                                sub(at.n, scale(axis, -at.cos)),
                                tyre.damping_n_s_per_m * ddot,
                            );
                            add_to(&mut force, across);
                            add_to(&mut torque, cross(sub(*contact, p), across));
                        }
                        sums_i.spring += spring * h;
                        sums_i.stop += stop * h;
                        sums_i.bar += bar * h;
                        sums_i.damper += damper * h;
                        sums_i.strut += (spring + stop + bar + damper) * h;
                        sums_i.normal += f_tyre * h;
                        sums_i.peak = sums_i.peak.max(*f_tyre);
                        sums_i.contact = *touching;
                        sums_i.compression = compression;
                        sums_i.rate = rate;
                        sums_i.deflection = squashed.max(0.0);
                        sums_i.on_rim = *touching && squashed > tyre.sidewall_m;
                    }
                    None => return Err(DynamicsError::Mismatch),
                }
            }
            // The copy's step: what the wheels gave it and its weight.
            let total = add(force, scale(gravity, chassis.mass));
            let v_new = add(v, scale(total, h * inv_mass));
            let w_new = add(w, scale(mat_vec(chassis.inverse_inertia, torque), h));
            p = add(p, scale(v_new, h));
            let Some(q_new) = integrate(q, w_new, h) else {
                return Err(DynamicsError::NotFinite);
            };
            q = q_new;
            v = v_new;
            w = w_new;
            add_to(&mut force_sum, scale(force, h));
            add_to(&mut torque_sum, scale(torque, h));
        }
        // The readings: the forces as means over the tick, the places as the tick ended them.
        let mut wheels = Vec::with_capacity(count);
        for (i, _wheel) in self.wheels.iter().enumerate() {
            let Some(s) = sums.get(i) else {
                return Err(DynamicsError::Mismatch);
            };
            wheels.push(WheelTick {
                contact: s.contact,
                compression_m: s.compression,
                rate_mps: s.rate,
                spring_force_n: s.spring / dt,
                stop_force_n: s.stop / dt,
                bar_force_n: s.bar / dt,
                damper_force_n: s.damper / dt,
                strut_force_n: s.strut / dt,
                normal_force_n: s.normal / dt,
                tyre_deflection_m: s.deflection,
                tyre_peak_force_n: s.peak,
                rim_strikes: state.wheels.get(i).map_or(0, |d| d.rim_strikes),
                on_rim: s.on_rim,
            });
        }
        let tick = VehicleTick {
            force: scale(force_sum, 1.0 / dt),
            torque: scale(torque_sum, 1.0 / dt),
            wheels,
            copy_position: p,
            copy_rotation: q,
            copy_velocity: v,
            copy_angular: w,
        };
        let finite = |v: V3| v.iter().all(|c| c.is_finite());
        if !finite(tick.force)
            || !finite(tick.torque)
            || !finite(tick.copy_position)
            || !finite(tick.copy_velocity)
            || !finite(tick.copy_angular)
            || !tick.copy_rotation.iter().all(|c| c.is_finite())
            || !tick.wheels.iter().all(|wheel| {
                [
                    wheel.compression_m,
                    wheel.rate_mps,
                    wheel.spring_force_n,
                    wheel.stop_force_n,
                    wheel.bar_force_n,
                    wheel.damper_force_n,
                    wheel.strut_force_n,
                    wheel.normal_force_n,
                    wheel.tyre_deflection_m,
                    wheel.tyre_peak_force_n,
                ]
                .into_iter()
                .all(|c| c.is_finite())
            })
        {
            return Err(DynamicsError::NotFinite);
        }
        Ok(tick)
    }
}

/// What a wheel holds the copy by in a substep, from where everything is.
enum Held {
    /// A wheel with a tyre: the strut's parts and the tyre's.
    Tyre {
        spring: f64,
        stop: f64,
        bar: f64,
        f_tyre: f64,
        touching: bool,
        deflection: f64,
        contact: V3,
    },
    /// A tyre-less wheel, as the library had it.
    Rigid {
        spring: f64,
        stop: f64,
        bar: f64,
        f_strut: f64,
        f_n: f64,
        damper: f64,
        rel: f64,
        contact: bool,
        compression: f64,
    },
}

/// Up.
const UP: V3 = [0.0, 1.0, 0.0];

/// How far a tyre-less wheel's spring is compressed where it stands: the library's ray from
/// the mount along the strut to the plane, less the wheel's radius, clamped to the travel.
fn legacy_compression(
    wheel: &WheelModel,
    mount: V3,
    n: V3,
    cos: f64,
    on_plane: bool,
    point: V3,
) -> f64 {
    if !on_plane || cos <= 0.0 {
        return -wheel.strut.travel_m;
    }
    let ray = dot(sub(point, mount), n) / -cos;
    let x = wheel.strut.rest_length_m + wheel.radius_m - ray;
    x.clamp(-wheel.strut.travel_m, wheel.strut.travel_m)
}

/// How far a tyre is squashed where its wheel stands, and whether it touches the plane at
/// all: the distance from the wheel's centre to the plane, taken off the radius.
fn tyre_deflection(wheel: &WheelModel, at: &Placing, axis: V3) -> (f64, bool) {
    if !at.on_plane {
        return (0.0, false);
    }
    let centre = add(
        at.mount,
        scale(axis, wheel.strut.rest_length_m - at.compression),
    );
    let distance = dot(sub(centre, at.point), at.n);
    let deflection = wheel.radius_m - distance;
    (deflection.max(0.0), deflection > 0.0)
}

/// Where a wheel touches its plane: the point of the plane under the wheel's centre, which
/// hangs `below` metres below the mount along the strut.
fn wheel_contact(point: V3, n: V3, mount: V3, axis: V3, below: f64) -> V3 {
    let centre = add(mount, scale(axis, below));
    sub(centre, scale(n, dot(sub(centre, point), n)))
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Adds `a` to `sum`.
fn add_to(sum: &mut V3, a: V3) {
    sum[0] += a[0];
    sum[1] += a[1];
    sum[2] += a[2];
}

/// The matrix times the vector.
pub fn mat_vec(m: [[f64; 3]; 3], v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

/// The quaternion as a unit one, or `None` if it is nothing.
fn unit(q: [f64; 4]) -> Option<[f64; 4]> {
    let norm = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    (norm.is_finite() && norm > 0.0).then(|| q.map(|c| c / norm))
}

/// The vector as a unit one, or `None` if it is nothing.
fn unit3(v: V3) -> Option<V3> {
    let norm = dot(v, v).sqrt();
    (norm.is_finite() && norm > 0.0).then(|| scale(v, 1.0 / norm))
}

/// The vector turned by the unit quaternion `(x, y, z, w)`.
fn rotate(q: [f64; 4], v: V3) -> V3 {
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[3])), cross(u, t))
}

/// The vector's length.
fn norm(v: V3) -> f64 {
    dot(v, v).sqrt()
}

/// The turn that takes the unit quaternion `from` to `to`, as a vector along its axis of the
/// angle's length, radians: `to = turn . from`.
fn rotation_between(from: [f64; 4], to: [f64; 4]) -> V3 {
    // `to . from^-1`, then twice the vector part for a small turn.
    let (a, b) = ([-from[0], -from[1], -from[2], from[3]], to);
    let d = [
        b[3] * a[0] + b[0] * a[3] + b[1] * a[2] - b[2] * a[1],
        b[3] * a[1] - b[0] * a[2] + b[1] * a[3] + b[2] * a[0],
        b[3] * a[2] + b[0] * a[1] - b[1] * a[0] + b[2] * a[3],
        b[3] * a[3] - b[0] * a[0] - b[1] * a[1] - b[2] * a[2],
    ];
    let sign = if d[3] < 0.0 { -1.0 } else { 1.0 };
    let (x, y, z, w) = (sign * d[0], sign * d[1], sign * d[2], sign * d[3]);
    let vector = [x, y, z];
    let length = norm(vector);
    if length <= 1.0e-12 {
        return scale(vector, 2.0);
    }
    let angle = 2.0 * length.patan2(w);
    scale(vector, angle / length)
}

/// The quaternion after turning with `w` for `h`: the small turn `w h` about the world's
/// axes, applied first, then renormalised.
fn integrate(q: [f64; 4], w: V3, h: f64) -> Option<[f64; 4]> {
    let d = [w[0] * h / 2.0, w[1] * h / 2.0, w[2] * h / 2.0, 1.0];
    let product = [
        d[3] * q[0] + d[0] * q[3] + d[1] * q[2] - d[2] * q[1],
        d[3] * q[1] - d[0] * q[2] + d[1] * q[3] + d[2] * q[0],
        d[3] * q[2] + d[0] * q[1] - d[1] * q[0] + d[2] * q[3],
        d[3] * q[3] - d[0] * q[0] - d[1] * q[1] - d[2] * q[2],
    ];
    unit(product)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::AntiRollSpec;
    use gamecraft_math::Portable;

    /// A quarter car: 300 kg of body on one wheel of 35 kg, a spring of 36 kN/m, a 205/60R15
    /// tyre at 220 kPa, on level ground.
    const DT: f64 = 1.0 / 60.0;
    const G: f64 = 9.81;
    const GRAVITY: V3 = [0.0, -9.81, 0.0];
    const M_S: f64 = 300.0;
    const M_U: f64 = 35.0;
    const K_W: f64 = 36_000.0;
    /// `2.75 p sqrt(W D) + 33.8e3` for a 205/60R15 at 220 kPa, by hand.
    const K_T: f64 = 226_587.8;
    const RADIUS: f64 = 0.3135;
    const REST: f64 = 0.3;
    /// Where the car rests: the spring's sag, the tyre's deflection, and the body's drop from
    /// where it stands unloaded.
    const X_EQ: f64 = M_S * G / K_W;
    const D_EQ: f64 = (M_S + M_U) * G / K_T;
    const Y_EQ: f64 = X_EQ + D_EQ;
    const Y0: f64 = RADIUS + REST;

    /// A wheel of the tests at `position`: its spring and dampers in the body's own numbers,
    /// a tyre at `pressure` kilopascals (none without a pressure).
    fn wheel(
        position: V3,
        spring: f64,
        bump: f64,
        rebound: f64,
        pressure: Option<f64>,
        tyre_damping: f64,
    ) -> WheelSpec {
        WheelSpec {
            position,
            radius: RADIUS,
            rest_length: REST,
            stiffness: 30.0,
            damping: 5.0,
            friction_slip: 10.5,
            drive: false,
            steer: false,
            spring_n_per_m: Some(spring),
            bump_n_s_per_m: Some(bump),
            rebound_n_s_per_m: Some(rebound),
            travel_m: Some(0.3),
            bump_stop_m: Some(0.05),
            wheel_mass_kg: pressure.map(|_| M_U),
            tyre_pressure_kpa: pressure,
            tyre_width_m: pressure.map(|_| 0.205),
            tyre_sidewall_m: pressure.map(|_| 0.123),
            tyre_damping_n_s_per_m: pressure.map(|_| tyre_damping),
        }
    }

    fn vehicle(wheels: Vec<WheelSpec>, substeps: u32, anti_roll: Vec<AntiRollSpec>) -> VehicleSpec {
        VehicleSpec {
            wheels,
            substeps,
            anti_roll,
            max_steer: 0.785,
            engine_force_n: 5000.0,
            brake_force_n: 10_000.0,
            rolling_resistance: 0.015,
            drag: 0.5,
        }
    }

    /// The quarter car on `substeps` substeps, its strut damped by `bump` and `rebound`, its
    /// tyre at `pressure` kilopascals with `tyre_damping`.
    fn quarter(
        substeps: u32,
        bump: f64,
        rebound: f64,
        pressure: f64,
        tyre_damping: f64,
    ) -> VehicleModel {
        VehicleModel::resolve(
            &vehicle(
                vec![wheel(
                    [0.0; 3],
                    K_W,
                    bump,
                    rebound,
                    Some(pressure),
                    tyre_damping,
                )],
                substeps,
                vec![],
            ),
            M_S,
        )
        .unwrap()
    }

    /// The body at height `y`, moving at `v`, hardly turning.
    fn chassis(y: f64, v: f64) -> Chassis {
        Chassis {
            position: [0.0, y, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            velocity: [0.0, v, 0.0],
            angular: [0.0; 3],
            mass: M_S,
            inverse_inertia: [
                [1.0e-12, 0.0, 0.0],
                [0.0, 1.0e-12, 0.0],
                [0.0, 0.0, 1.0e-12],
            ],
        }
    }

    /// The library's step of a body under a force and a torque held over the tick: four
    /// substeps, as the engine's world steps; the turn about the centre of mass.
    fn library(body: &mut Chassis, force: V3, torque: V3) {
        for _ in 0..4 {
            let h = DT / 4.0;
            let a = scale(add(force, scale(GRAVITY, body.mass)), 1.0 / body.mass);
            body.velocity = add(body.velocity, scale(a, h));
            body.angular = add(
                body.angular,
                scale(mat_vec(body.inverse_inertia, torque), h),
            );
            body.position = add(body.position, scale(body.velocity, h));
            if let Some(q) = integrate(body.rotation, body.angular, h) {
                body.rotation = q;
            }
        }
    }

    /// One tick of the loop the engine runs: the wheels step against the body as it stands,
    /// then the library moves the body under the mean force.
    fn run_tick(
        model: &VehicleModel,
        state: &mut Dynamics,
        body: &mut Chassis,
        ground: &[Option<ContactPlane>],
    ) -> VehicleTick {
        let result = model.step(state, body, ground, GRAVITY, DT).unwrap();
        library(body, result.force, result.torque);
        result
    }

    /// One tick of the loop the engine runs, as the adapter does it: the wheels step against
    /// the body as it stands; the library is lent the landing, moves the body under the mean
    /// force, and the landing is taken off again.
    fn run_tick_landed(
        model: &VehicleModel,
        state: &mut Dynamics,
        body: &mut Chassis,
        ground: &[Option<ContactPlane>],
    ) -> VehicleTick {
        let tick = model.step(state, body, ground, GRAVITY, DT).unwrap();
        let landing = landing(body, &tick, GRAVITY, 4, DT);
        body.velocity = add(body.velocity, landing.linear);
        body.angular = add(body.angular, landing.angular);
        library(body, tick.force, tick.torque);
        body.velocity = sub(body.velocity, landing.linear);
        body.angular = sub(body.angular, landing.angular);
        tick
    }

    /// The quarter car with its bounce started: `what` 0 lifts the body 2 cm with the wheel
    /// on the ground (the body's bounce), 1 pushes the wheel up 5 mm (the hop).
    fn bouncing(model: &VehicleModel, what: u32) -> (Dynamics, Chassis) {
        let (mut state, mut body) = resting(model);
        if what == 0 {
            body.position[1] += 0.02;
            state.wheels[0].compression_m -= 0.02;
        } else {
            state.wheels[0].compression_m += 0.005;
        }
        (state, body)
    }

    /// The energy of the linear quarter car about its rest, from where everything stands and
    /// how it moves.
    fn energy(v: f64, x: f64, rate: f64, d: f64) -> f64 {
        let wheel_v = v + rate;
        0.5 * M_S * v * v
            + 0.5 * M_U * wheel_v * wheel_v
            + 0.5 * K_W * (x - X_EQ) * (x - X_EQ)
            + 0.5 * K_T * (d - D_EQ) * (d - D_EQ)
    }

    /// Ground at height `y`.
    fn flat(y: f64) -> Option<ContactPlane> {
        Some(ContactPlane {
            point: [0.0, y, 0.0],
            normal: UP,
        })
    }

    /// The quarter car as it rests.
    fn resting(model: &VehicleModel) -> (Dynamics, Chassis) {
        let mut state = model.new_state();
        state.wheels[0] = WheelDynamic {
            compression_m: X_EQ,
            rate_mps: 0.0,
            rim_strikes: 0,
        };
        (state, chassis(Y0 - Y_EQ, 0.0))
    }

    /// The quarter car's two natural frequencies, rad/s, undamped: the closed form.
    fn quarter_car_modes() -> (f64, f64) {
        let b = M_S * (K_W + K_T) + M_U * K_W;
        let disc = (b * b - 4.0 * M_S * M_U * K_W * K_T).sqrt();
        (
            ((b - disc) / (2.0 * M_S * M_U)).sqrt(),
            ((b + disc) / (2.0 * M_S * M_U)).sqrt(),
        )
    }

    /// The body's damping ratio as the quartic gives it: Newton from the one-degree-of-freedom
    /// estimate, in complex arithmetic by hand.
    fn body_damping(c: f64) -> (f64, f64) {
        #[derive(Clone, Copy)]
        struct Z(f64, f64);
        impl Z {
            fn mul(self, o: Z) -> Z {
                Z(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
            }
            fn scale(self, k: f64) -> Z {
                Z(self.0 * k, self.1 * k)
            }
            fn add(self, o: Z) -> Z {
                Z(self.0 + o.0, self.1 + o.1)
            }
            fn div(self, o: Z) -> Z {
                let d = o.0 * o.0 + o.1 * o.1;
                Z(
                    (self.0 * o.0 + self.1 * o.1) / d,
                    (self.1 * o.0 - self.0 * o.1) / d,
                )
            }
            fn abs(self) -> f64 {
                (self.0 * self.0 + self.1 * self.1).sqrt()
            }
        }
        // m_s m_u s^4 + c (m_s + m_u) s^3 + B s^2 + c k_t s + k_w k_t
        let (a4, a3, a2, a1, a0) = (
            M_S * M_U,
            c * (M_S + M_U),
            M_S * (K_W + K_T) + M_U * K_W,
            c * K_T,
            K_W * K_T,
        );
        let (w1, _) = quarter_car_modes();
        let k_ride = K_W * K_T / (K_W + K_T);
        let zeta1 = c / (2.0 * (k_ride * M_S).sqrt());
        let mut s = Z(-zeta1 * w1, w1 * (1.0 - zeta1 * zeta1).max(0.0).sqrt());
        for _ in 0..60 {
            let s2 = s.mul(s);
            let s3 = s2.mul(s);
            let s4 = s2.mul(s2);
            let p = s4
                .scale(a4)
                .add(s3.scale(a3))
                .add(s2.scale(a2))
                .add(s.scale(a1))
                .add(Z(a0, 0.0));
            let d = s3
                .scale(4.0 * a4)
                .add(s2.scale(3.0 * a3))
                .add(s.scale(2.0 * a2))
                .add(Z(a1, 0.0));
            let step = p.div(d);
            s = s.add(Z(-step.0, -step.1));
        }
        (-s.0 / s.abs(), s.abs())
    }

    /// The frequency of the largest peak of `signal` between `lo` and `hi` hertz: a
    /// Hann-windowed sum over a fine grid, refined by a parabola.
    fn peak_frequency(signal: &[f64], lo: f64, hi: f64) -> f64 {
        let n = signal.len();
        let mean = signal.iter().sum::<f64>() / n as f64;
        let window =
            |i: usize| 0.5 - 0.5 * (2.0 * core::f64::consts::PI * i as f64 / (n - 1) as f64).pcos();
        let power = |f: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, s) in signal.iter().enumerate() {
                let phase = 2.0 * core::f64::consts::PI * f * i as f64 * DT;
                let s = (s - mean) * window(i);
                re += s * phase.pcos();
                im += s * phase.psin();
            }
            re * re + im * im
        };
        let step = 0.01;
        let mut best = (lo, power(lo));
        let mut f = lo + step;
        while f <= hi {
            let p = power(f);
            if p > best.1 {
                best = (f, p);
            }
            f += step;
        }
        let (before, after) = (power(best.0 - step), power(best.0 + step));
        let curvature = before - 2.0 * best.1 + after;
        if curvature < 0.0 {
            best.0 + 0.5 * step * (before - after) / curvature
        } else {
            best.0
        }
    }

    /// The heights of the body's bounce above its rest, peak by peak.
    fn peaks(signal: &[f64]) -> Vec<f64> {
        (1..signal.len() - 1)
            .filter_map(|i| {
                (signal[i - 1] < signal[i] && signal[i] >= signal[i + 1] && signal[i] > 0.0)
                    .then_some(signal[i])
            })
            .collect()
    }

    #[test]
    fn a_tyre_s_stiffness_is_the_closed_form_and_grows_less_than_its_pressure() {
        let k = TyreModel::stiffness_n_per_m(220.0, 0.205, 0.123, RADIUS);
        assert!((k - K_T).abs() < 1.0, "{k} vs {K_T}");
        assert!((k - 226_589.0).abs() < 2.0, "{k}");
        // Half the pressure: 1.74 times the deflection, not 2.
        let half = TyreModel::stiffness_n_per_m(110.0, 0.205, 0.123, RADIUS);
        assert!((k / half - 1.74).abs() < 0.005, "{}", k / half);
        // Flat: the carcass alone.
        let flat = TyreModel::stiffness_n_per_m(0.0, 0.205, 0.123, RADIUS);
        assert!((flat - TYRE_CARCASS_N_PER_M).abs() < 1.0e-9);
        // The air's share halves with the pressure; the carcass stays.
        assert!((k - TYRE_CARCASS_N_PER_M - 2.0 * (half - TYRE_CARCASS_N_PER_M)).abs() < 1.0e-6);
    }

    #[test]
    fn a_car_settles_on_its_springs_at_the_closed_form_sag() {
        let model = quarter(8, 6000.0, 6000.0, 220.0, 200.0);
        let mut state = model.new_state();
        let mut body = chassis(Y0, 0.0);
        let ground = [flat(0.0)];
        let last = (0..600)
            .map(|_| run_tick(&model, &mut state, &mut body, &ground))
            .last()
            .unwrap();
        let sag = Y0 - body.position[1];
        assert!((sag - Y_EQ).abs() < 1.0e-3, "sag {sag} vs {Y_EQ}");
        assert!((last.wheels[0].compression_m - X_EQ).abs() < 1.0e-3);
        assert!((last.wheels[0].tyre_deflection_m - D_EQ).abs() < 1.0e-3);
        // The tyre carries the body and the wheel; the strut, the body.
        let load = (M_S + M_U) * G;
        assert!((last.wheels[0].normal_force_n - load).abs() < 0.01 * load);
        assert!((last.wheels[0].strut_force_n - M_S * G).abs() < 0.01 * M_S * G);
        assert!((last.force[1] - M_S * G).abs() < 0.01 * M_S * G);
        assert!(last.wheels[0].contact && !last.wheels[0].on_rim);
        assert_eq!(last.wheels[0].rim_strikes, 0);
    }

    #[test]
    fn a_resting_car_stays_still() {
        let model = quarter(8, 6000.0, 6000.0, 220.0, 200.0);
        let (mut state, mut body) = resting(&model);
        let ground = [flat(0.0)];
        for _ in 0..1800 {
            run_tick(&model, &mut state, &mut body, &ground);
        }
        let mut seen = Vec::new();
        for _ in 0..600 {
            let t = run_tick(&model, &mut state, &mut body, &ground);
            seen.push((
                body.position[1],
                t.wheels[0].compression_m,
                t.wheels[0].tyre_deflection_m,
            ));
        }
        for (y, x, d) in &seen {
            assert!((y - seen[0].0).abs() <= 1.0e-9 && (x - seen[0].1).abs() <= 1.0e-9);
            assert!((d - seen[0].2).abs() <= 1.0e-9);
        }
        assert!(body.velocity[1].abs() < 1.0e-9);
    }

    #[test]
    fn the_body_bounces_and_the_wheel_hops_at_the_quarter_car_s_frequencies() {
        let model = quarter(8, 0.0, 0.0, 220.0, 0.0);
        let ground = [flat(0.0)];
        let (w_body, w_hop) = quarter_car_modes();
        let (f_body, f_hop) = (
            w_body / core::f64::consts::TAU,
            w_hop / core::f64::consts::TAU,
        );
        // The body lifted 2 cm: it bounces.
        let (mut state, mut body) = bouncing(&model, 0);
        let mut heights = Vec::new();
        for _ in 0..360 {
            run_tick_landed(&model, &mut state, &mut body, &ground);
            heights.push(body.position[1] - (Y0 - Y_EQ));
        }
        let measured = peak_frequency(&heights, 1.0, 3.0);
        assert!(
            (measured - f_body).abs() < 0.02 * f_body,
            "body {measured} Hz vs {f_body}"
        );
        // The wheel pushed up 5 mm: it hops.
        let (mut state, mut body) = bouncing(&model, 1);
        let mut squash = Vec::new();
        for _ in 0..150 {
            let tick = run_tick_landed(&model, &mut state, &mut body, &ground);
            squash.push(tick.wheels[0].tyre_deflection_m - D_EQ);
        }
        let measured = peak_frequency(&squash, 8.0, 20.0);
        assert!(
            (measured - f_hop).abs() < 0.02 * f_hop,
            "hop {measured} Hz vs {f_hop}"
        );
    }

    #[test]
    fn the_body_s_bounce_decays_as_the_quartic_says() {
        // A strut damped by 2000 newtons per metre per second each way.
        let model = quarter(8, 2000.0, 2000.0, 220.0, 200.0);
        let (zeta, _w) = body_damping(2000.0);
        assert!((zeta - 0.2461).abs() < 0.002, "{zeta}");
        let (mut state, mut body) = bouncing(&model, 0);
        let ground = [flat(0.0)];
        let mut heights = Vec::new();
        for _ in 0..300 {
            run_tick_landed(&model, &mut state, &mut body, &ground);
            heights.push(body.position[1] - (Y0 - Y_EQ));
        }
        let peaks = peaks(&heights);
        let ratios: Vec<f64> = peaks.windows(2).map(|p| (p[0] / p[1]).pln()).collect();
        assert!(ratios.len() >= 4, "{peaks:?}");
        let measured: f64 = ratios
            .iter()
            .take(4)
            .map(|d| d / (4.0 * core::f64::consts::PI * core::f64::consts::PI + d * d).sqrt())
            .sum::<f64>()
            / 4.0;
        assert!(
            (measured - zeta).abs() <= 0.1 * zeta,
            "measured {measured} vs the quartic's {zeta}"
        );
    }

    #[test]
    fn with_the_dampers_off_the_energy_stays_where_it_started() {
        let model = quarter(8, 0.0, 0.0, 220.0, 0.0);
        let ground = [flat(0.0)];
        let (_, w_body) = quarter_car_modes();
        let period = (core::f64::consts::TAU / w_body / DT).round() as usize;
        // `engine` false: the body follows the copy, the integrator alone; true: the loop the
        // engine runs, a held force and a landing.
        for engine in [false, true] {
            let (mut state, mut body) = bouncing(&model, 0);
            let mut means = Vec::new();
            for _ in 0..1000 {
                let (mut sum, mut n) = (0.0, 0usize);
                for _ in 0..period {
                    let tick = if engine {
                        run_tick_landed(&model, &mut state, &mut body, &ground)
                    } else {
                        let tick = model.step(&mut state, &body, &ground, GRAVITY, DT).unwrap();
                        body.position = tick.copy_position;
                        body.velocity = tick.copy_velocity;
                        tick
                    };
                    let w = &tick.wheels[0];
                    sum += energy(
                        body.velocity[1],
                        w.compression_m,
                        w.rate_mps,
                        w.tyre_deflection_m,
                    );
                    n += 1;
                }
                means.push(sum / n as f64);
            }
            for (i, m) in means.iter().enumerate() {
                assert!(
                    (m - means[0]).abs() <= 0.02 * means[0],
                    "engine {engine}, period {i}: {m} vs {}",
                    means[0]
                );
            }
        }
    }

    #[test]
    fn the_engine_s_loop_is_the_integrator_and_a_landing_never_undoes_a_collision() {
        let model = quarter(8, 6000.0, 6000.0, 220.0, 200.0);
        let ground = [flat(0.0)];
        for what in [0, 1] {
            let (mut state_a, body_a) = bouncing(&model, what);
            let (mut state_b, mut body_b) = bouncing(&model, what);
            let mut body_a = body_a;
            for _ in 0..300 {
                let a = model
                    .step(&mut state_a, &body_a, &ground, GRAVITY, DT)
                    .unwrap();
                body_a.position = a.copy_position;
                body_a.velocity = a.copy_velocity;
                let b = run_tick_landed(&model, &mut state_b, &mut body_b, &ground);
                // The same wheels' state, to the rounding of the landing's own sums, and
                // the body where the copy ended.
                assert!(
                    (state_a.wheels[0].compression_m - state_b.wheels[0].compression_m).abs()
                        < 1.0e-12
                );
                assert!((state_a.wheels[0].rate_mps - state_b.wheels[0].rate_mps).abs() < 1.0e-12);
                assert_eq!(state_a.wheels[0].rim_strikes, state_b.wheels[0].rim_strikes);
                assert!(
                    (body_b.position[1] - b.copy_position[1]).abs() < 1.0e-12,
                    "{}",
                    body_b.position[1] - b.copy_position[1]
                );
                assert!((body_b.velocity[1] - b.copy_velocity[1]).abs() < 1.0e-12);
            }
        }
        // A miss beyond the landing's bound is not the hold's doing: nothing is lent.
        let (mut state, body) = bouncing(&model, 0);
        let tick = model.step(&mut state, &body, &ground, GRAVITY, DT).unwrap();
        assert!(!landing(&body, &tick, GRAVITY, 4, DT).is_none());
        let mut far = tick.clone();
        far.copy_position[1] += 2.0 * LAND_MAX_M;
        assert!(landing(&body, &far, GRAVITY, 4, DT).is_none());
        let mut turned = tick.clone();
        turned.copy_rotation = [
            0.0,
            (LAND_MAX_RAD * 2.0).psin(),
            0.0,
            (LAND_MAX_RAD * 2.0).pcos(),
        ];
        assert!(landing(&body, &turned, GRAVITY, 4, DT).is_none());
        // The library's landing is its own arithmetic: a body at rest under nothing falls.
        let (rest, _) = library_landing(&chassis(Y0, 0.0), [0.0; 3], [0.0; 3], GRAVITY, 4, DT);
        let fallen = Y0 - 10.0 * (DT / 4.0) * (DT / 4.0) * G;
        assert!(
            (rest[1] - fallen).abs() < 1.0e-12,
            "{} vs {fallen}",
            rest[1]
        );
    }

    /// Whether every number of a tick is finite.
    fn all_finite(tick: &VehicleTick) -> bool {
        tick.force
            .iter()
            .chain(&tick.torque)
            .chain(&tick.copy_position)
            .chain(&tick.copy_velocity)
            .all(|c| c.is_finite())
            && tick.wheels.iter().all(|w| {
                [
                    w.compression_m,
                    w.rate_mps,
                    w.spring_force_n,
                    w.stop_force_n,
                    w.bar_force_n,
                    w.damper_force_n,
                    w.strut_force_n,
                    w.normal_force_n,
                    w.tyre_deflection_m,
                    w.tyre_peak_force_n,
                ]
                .into_iter()
                .all(|c| c.is_finite())
            })
    }

    #[test]
    fn a_drop_from_a_metre_lands_on_the_tyre_and_at_a_quarter_pressure_on_the_rim() {
        let ground = [flat(0.0)];
        // All a corner can let fall: the drop, its travel and the tyre's sidewall.
        let e = (M_S + M_U) * G * (1.0 + 2.0 * 0.3 + 0.123);
        let bound = (2.0 * K_T * e).sqrt();
        for pressure in [220.0, 55.0] {
            let model = quarter(8, 6000.0, 6000.0, pressure, 200.0);
            let mut state = model.new_state();
            let mut body = chassis(Y0 + 1.0, 0.0);
            let mut peak: f64 = 0.0;
            let mut at_two_seconds = 0.0;
            let mut still = true;
            for t in 0..180 {
                let tick = run_tick(&model, &mut state, &mut body, &ground);
                assert!(all_finite(&tick), "tick {t}");
                peak = peak.max(tick.wheels[0].tyre_peak_force_n);
                if t == 120 {
                    at_two_seconds = body.position[1];
                }
                if t > 120 {
                    still &= body.velocity[1].abs() < 1.0e-3;
                }
            }
            assert!(
                still && (body.position[1] - at_two_seconds).abs() < 1.0e-4,
                "not at rest 2 s after the drop at {pressure} kPa"
            );
            if pressure == 220.0 {
                assert_eq!(state.wheels[0].rim_strikes, 0);
                assert!(peak <= bound, "peak {peak} over the bound {bound}");
            } else {
                assert!(
                    state.wheels[0].rim_strikes >= 1,
                    "a quarter pressure strikes the rim"
                );
            }
        }
    }

    #[test]
    fn a_tyre_at_half_the_pressure_deflects_by_the_ratio() {
        let ground = [flat(0.0)];
        let mut deflections = Vec::new();
        for pressure in [220.0, 110.0] {
            let model = quarter(8, 6000.0, 6000.0, pressure, 200.0);
            let mut state = model.new_state();
            let mut body = chassis(Y0, 0.0);
            let last = (0..600)
                .map(|_| run_tick(&model, &mut state, &mut body, &ground))
                .last()
                .unwrap();
            deflections.push(last.wheels[0].tyre_deflection_m);
        }
        let ratio = deflections[1] / deflections[0];
        let k = TyreModel::stiffness_n_per_m(220.0, 0.205, 0.123, RADIUS);
        let half = TyreModel::stiffness_n_per_m(110.0, 0.205, 0.123, RADIUS);
        assert!((ratio - k / half).abs() < 0.02 * k / half, "{ratio}");
    }

    #[test]
    fn a_bump_is_softer_at_half_the_pressure() {
        let ground = [flat(0.0)];
        let mut worst = Vec::new();
        for pressure in [220.0, 110.0] {
            let model = quarter(8, 6000.0, 6000.0, pressure, 200.0);
            let (mut state, mut body) = resting(&model);
            let mut up = [flat(0.0)];
            let mut peak: f64 = 0.0;
            for t in 0..60 {
                if t == 5 {
                    // A kerb: the ground comes up 5 cm under the wheel.
                    up = [flat(0.05)];
                }
                let tick = run_tick(&model, &mut state, &mut body, &up);
                if t >= 5 {
                    peak = peak.max((tick.force[1] / M_S - G).abs());
                }
            }
            worst.push(peak);
            let _ = ground;
        }
        assert!(
            worst[1] < worst[0],
            "half pressure {} vs full {}",
            worst[1],
            worst[0]
        );
    }

    #[test]
    fn the_stability_check_names_the_field_and_the_nearest_valid_value() {
        // A light wheel rings on the default springs at 8 substeps.
        let mut light = wheel([0.0; 3], K_W, 6000.0, 6000.0, Some(220.0), 200.0);
        light.wheel_mass_kg = Some(1.0);
        let model = VehicleModel::resolve(&vehicle(vec![light], 8, vec![]), M_S).unwrap();
        let err = model.check(M_S, DT).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].wheel_mass_kg"));
        assert!(
            err.message().contains("give at least") && err.message().contains("wheel_substeps"),
            "{}",
            err.message()
        );
        // The least mass passes.
        let least: f64 = err
            .message()
            .split("give at least ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let mut ok = wheel([0.0; 3], K_W, 6000.0, 6000.0, Some(220.0), 200.0);
        ok.wheel_mass_kg = Some(least);
        let model = VehicleModel::resolve(&vehicle(vec![ok], 8, vec![]), M_S).unwrap();
        model.check(M_S, DT).unwrap();
        // A stiff spring rings on the corner.
        let stiff = wheel([0.0; 3], 5.0e6, 6000.0, 6000.0, None, 0.0);
        let model = VehicleModel::resolve(&vehicle(vec![stiff], 8, vec![]), M_S).unwrap();
        let err = model.check(M_S, DT).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].spring_n_per_m"));
        assert!(err.message().contains("give at most"), "{}", err.message());
        // Given for each kilogram, it is named that way.
        let mut per_kg = wheel([0.0; 3], K_W, 6000.0, 6000.0, None, 0.0);
        per_kg.spring_n_per_m = None;
        per_kg.stiffness = 10_000.0;
        let model = VehicleModel::resolve(&vehicle(vec![per_kg, per_kg], 8, vec![]), M_S).unwrap();
        let err = model.check(M_S, DT).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].stiffness"));
        assert!(err.message().contains("for each kilogram of the body"));
        // More substeps is the other way out.
        let mut strong = wheel([0.0; 3], K_W, 6000.0, 6000.0, None, 0.0);
        strong.rebound_n_s_per_m = Some(300_000.0);
        let model = VehicleModel::resolve(&vehicle(vec![strong], 8, vec![]), M_S).unwrap();
        let err = model.check(M_S, DT).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].rebound_n_s_per_m"));
        assert!(
            err.message().contains("wheel_substeps"),
            "{}",
            err.message()
        );
        let model = VehicleModel::resolve(&vehicle(vec![strong], 32, vec![]), M_S).unwrap();
        model.check(M_S, DT).unwrap();
    }

    #[test]
    fn the_fence_refuses_bad_numbers_by_name() {
        let base = || wheel([0.0; 3], K_W, 6000.0, 6000.0, Some(220.0), 200.0);
        let mut w = base();
        w.tyre_pressure_kpa = Some(1600.0);
        let e = VehicleModel::resolve(&vehicle(vec![w], 8, vec![]), M_S).unwrap_err();
        assert!(
            e.message()
                .contains("`wheels[0].tyre_pressure_kpa` is 1600")
                && e.message().contains("from 0 to 1500")
        );
        let mut w = base();
        w.tyre_sidewall_m = Some(0.5);
        let e = VehicleModel::resolve(&vehicle(vec![w], 8, vec![]), M_S).unwrap_err();
        assert!(
            e.message().contains("`wheels[0].tyre_sidewall_m`"),
            "{}",
            e.message()
        );
        let mut w = base();
        w.bump_stop_m = Some(0.3);
        let e = VehicleModel::resolve(&vehicle(vec![w], 8, vec![]), M_S).unwrap_err();
        assert!(
            e.message().contains("`wheels[0].bump_stop_m`"),
            "{}",
            e.message()
        );
        let e = VehicleModel::resolve(&vehicle(vec![base()], 0, vec![]), M_S).unwrap_err();
        assert!(e.message().contains("`wheel_substeps`"));
        let e = VehicleModel::resolve(&vehicle(vec![base()], 8, vec![]), f64::NAN).unwrap_err();
        assert!(e.message().contains("above 0 kilograms"));
        let bar = AntiRollSpec {
            wheels: [0, 0],
            n_per_m: 1000.0,
        };
        let e = VehicleModel::resolve(&vehicle(vec![base()], 8, vec![bar]), M_S).unwrap_err();
        assert!(e.message().contains("`anti_roll[0]`"), "{}", e.message());
        // A tyre-less wheel has no tyre, no mass.
        let bare = wheel([0.0; 3], K_W, 6000.0, 6000.0, None, 0.0);
        let model = VehicleModel::resolve(&vehicle(vec![bare], 8, vec![]), M_S).unwrap();
        assert!(model.wheels[0].tyre.is_none() && model.wheels[0].mass_kg == 0.0);
        model.check(M_S, DT).unwrap();
    }

    #[test]
    fn nothing_handed_over_is_trusted() {
        let model = quarter(8, 6000.0, 6000.0, 220.0, 200.0);
        let (mut state, mut body) = resting(&model);
        let before = state.clone();
        let ground = [flat(0.0)];
        body.velocity[1] = f64::NAN;
        assert_eq!(
            model.step(&mut state, &body, &ground, GRAVITY, DT),
            Err(DynamicsError::NotFinite)
        );
        assert_eq!(state, before);
        body.velocity[1] = 0.0;
        assert_eq!(
            model.step(&mut state, &body, &[], GRAVITY, DT),
            Err(DynamicsError::Mismatch)
        );
        assert_eq!(
            model.step(&mut state, &body, &ground, GRAVITY, 0.0),
            Err(DynamicsError::NotFinite)
        );
        assert_eq!(state, before);
        // A wall is not ground.
        let wall = [Some(ContactPlane {
            point: [0.0, 0.0, 0.0],
            normal: [1.0, 0.0, 0.0],
        })];
        let tick = model.step(&mut state, &body, &wall, GRAVITY, DT).unwrap();
        assert!(!tick.wheels[0].contact && tick.wheels[0].normal_force_n == 0.0);
    }

    #[test]
    fn a_tyre_less_wheel_keeps_the_library_s_numbers() {
        let bare = wheel([0.0; 3], K_W, 6000.0, 6000.0, None, 0.0);
        let model = VehicleModel::resolve(&vehicle(vec![bare], 8, vec![]), M_S).unwrap();
        let mut state = model.new_state();
        let ground = [flat(0.0)];
        // Above its rest length the wheel pulls nothing.
        let body = chassis(Y0 + 0.05, 0.0);
        let tick = model.step(&mut state, &body, &ground, GRAVITY, DT).unwrap();
        assert!(!tick.wheels[0].contact && tick.wheels[0].normal_force_n == 0.0);
        // The body fell a little within the tick, so the spring is a little less extended.
        assert!(tick.wheels[0].compression_m < 0.0 && tick.wheels[0].compression_m > -0.05);
        // It sags by g / stiffness, as before.
        let mut state = model.new_state();
        let mut body = chassis(Y0, 0.0);
        let last = (0..600)
            .map(|_| run_tick(&model, &mut state, &mut body, &ground))
            .last()
            .unwrap();
        assert!((Y0 - body.position[1] - M_S * G / K_W).abs() < 1.0e-3);
        assert!((last.wheels[0].normal_force_n - M_S * G).abs() < 0.01 * M_S * G);
        assert_eq!(last.wheels[0].tyre_deflection_m, 0.0);
        assert_eq!(state.wheels[0].compression_m, 0.0);
    }

    #[test]
    fn an_anti_roll_bar_pushes_the_wheels_apart() {
        let left = wheel([-0.8, 0.0, 0.0], K_W, 6000.0, 6000.0, Some(220.0), 200.0);
        let right = wheel([0.8, 0.0, 0.0], K_W, 6000.0, 6000.0, Some(220.0), 200.0);
        let bar = AntiRollSpec {
            wheels: [0, 1],
            n_per_m: 15_000.0,
        };
        let model =
            VehicleModel::resolve(&vehicle(vec![left, right], 8, vec![bar]), 600.0).unwrap();
        let mut state = model.new_state();
        // The left wheel on a 2 cm higher kerb: its spring compresses more, and the bar
        // takes from it and gives to the right.
        let ground = [flat(0.02), flat(0.0)];
        let mut body = chassis(Y0, 0.0);
        body.mass = 600.0;
        let last = (0..900)
            .map(|_| run_tick(&model, &mut state, &mut body, &ground))
            .last()
            .unwrap();
        let (l, r) = (&last.wheels[0], &last.wheels[1]);
        // The bar pushes the left wheel towards extension and pulls the right one up.
        assert!(
            l.bar_force_n > 0.0 && r.bar_force_n < 0.0,
            "{} {}",
            l.bar_force_n,
            r.bar_force_n
        );
        assert!((l.bar_force_n + r.bar_force_n).abs() < 1.0);
        let difference = l.compression_m - r.compression_m;
        assert!(
            (l.bar_force_n - 15_000.0 * difference).abs() < 1.0,
            "{} {difference}",
            l.bar_force_n
        );
        // The tyres carry the body and the two wheels; the struts, the body alone.
        assert!(((l.normal_force_n + r.normal_force_n) - 670.0 * G).abs() < 0.02 * 670.0 * G);
        assert!(((l.strut_force_n + r.strut_force_n) - 600.0 * G).abs() < 0.02 * 600.0 * G);
    }

    #[test]
    fn a_wheel_s_frame_turns_with_the_steering_to_the_left_and_hangs_from_the_mount() {
        let mut body = chassis(Y0, 0.0);
        let straight = wheel_frame(&body, [1.0, -0.3, 0.05], 0.0);
        assert_eq!(straight.mount, [1.0, Y0 - 0.3, 0.05]);
        assert_eq!(straight.axis, DOWN);
        assert!((straight.axle[0] - 1.0).abs() < 1.0e-12);
        // A positive steering angle turns the axle towards -z, so that the rolling
        // direction (the ground's normal crossed with the axle) turns to -x: the left of
        // a body facing -z.
        let left = wheel_frame(&body, [1.0, -0.3, 0.05], core::f64::consts::FRAC_PI_2);
        assert!(left.axle[0].abs() < 1.0e-12, "{:?}", left.axle);
        assert!((left.axle[2] + 1.0).abs() < 1.0e-12, "{:?}", left.axle);
        let forward = cross(UP, left.axle);
        assert!(
            (forward[0] + 1.0).abs() < 1.0e-12 && forward[2].abs() < 1.0e-12,
            "{forward:?}"
        );
        // Turned over, the strut hangs where the body points it: a quarter turn about +z
        // takes -y to +x.
        let half = core::f64::consts::FRAC_1_SQRT_2;
        body.rotation = [0.0, 0.0, half, half];
        let rolled = wheel_frame(&body, [1.0, -0.3, 0.05], 0.0);
        assert!((rolled.axis[0] - 1.0).abs() < 1.0e-12, "{:?}", rolled.axis);
        assert!(
            (rolled.mount[0] - 0.3).abs() < 1.0e-12 && (rolled.mount[1] - Y0 - 1.0).abs() < 1.0e-12
        );
    }

    #[test]
    fn a_wheel_that_has_not_been_stepped_reads_nothing() {
        let quiet = WheelTick::quiet();
        assert!(!quiet.contact && quiet.strut_force_n == 0.0 && quiet.rim_strikes == 0);
    }

    #[test]
    fn a_matrix_is_inverted_and_a_singular_one_is_refused() {
        let m = [[4.0, 7.0, 0.0], [2.0, 6.0, 1.0], [0.0, 0.0, 3.0]];
        let inverse = mat_inverse(m).unwrap();
        let product = |i: usize| {
            let mut row = [0.0; 3];
            for (j, slot) in row.iter_mut().enumerate() {
                for k in 0..3 {
                    *slot += m.get(i).copied().unwrap_or([0.0; 3])[k]
                        * inverse.get(k).copied().unwrap_or([0.0; 3])[j];
                }
            }
            row
        };
        for i in 0..3 {
            for (j, value) in product(i).into_iter().enumerate() {
                assert!((value - f64::from(u8::from(i == j))).abs() < 1.0e-12);
            }
        }
        assert!(mat_inverse([[1.0; 3], [1.0; 3], [1.0; 3]]).is_none());
        assert!(mat_inverse([[f64::NAN; 3], [0.0; 3], [0.0; 3]]).is_none());
    }

    /// A two-wheel chassis with real inertia, for the grip.
    fn car() -> Chassis {
        let mut body = chassis(Y0, 0.0);
        body.mass = 600.0;
        body.inverse_inertia = [
            [1.0 / 300.0, 0.0, 0.0],
            [0.0, 1.0 / 400.0, 0.0],
            [0.0, 0.0, 1.0 / 200.0],
        ];
        body
    }

    fn tyre_on(axle: V3, load_n: f64) -> GripGround<'static> {
        GripGround {
            point: [0.8, 0.0, 0.0],
            normal: UP,
            axle,
            load_n,
            friction_slip: 10.5,
            on: None,
        }
    }

    #[test]
    fn the_grip_is_the_library_s_damped_side_impulse_half_the_engine_and_a_capped_brake() {
        let body = car();
        let ground = [tyre_on(RIGHT, 2943.0)];
        // The side impulse: a fifth of what cancels the sideways velocity, by the
        // library's diagonal (the inverse inertia's product with itself).
        let sideways = Chassis {
            velocity: [1.0, 0.0, 0.0],
            ..body
        };
        let twist = cross([0.8, -Y0, 0.0], RIGHT);
        let inverse = mat_vec(body.inverse_inertia, twist);
        let diagonal = 1.0 / 600.0 + dot(inverse, inverse);
        let found = grip(
            &sideways,
            &ground,
            &[GripInput {
                engine_force_n: 0.0,
                brake_cap_ns: 0.0,
            }],
            DT,
        );
        assert!(
            (found.side_impulse_ns[0] + 0.2 * 1.0 / diagonal).abs() < 1.0e-12,
            "{}",
            found.side_impulse_ns[0]
        );
        assert_eq!(found.side_speed_mps, vec![1.0]);
        assert_eq!(found.skid, vec![1.0]);
        // The engine: its impulse over the tick, whole, along -z (the library's half is
        // only weighed in its circle).
        let found = grip(
            &body,
            &ground,
            &[GripInput {
                engine_force_n: 3000.0,
                brake_cap_ns: 0.0,
            }],
            DT,
        );
        assert!((found.forward_impulse_ns[0] - 50.0).abs() < 1.0e-9);
        assert!(
            (found.impulse_ns[2] + 50.0).abs() < 1.0e-9,
            "{:?}",
            found.impulse_ns
        );
        // The brake: what stops the contact point, not the centre of mass (the impulse at
        // the wheel also turns the car), backwards, within its cap.
        let mut moving = Chassis {
            velocity: [0.0, 0.0, -2.0],
            ..body
        };
        let (inverse, relative) =
            brake_terms(&moving, [0.8, 0.0, 0.0], None, [0.0, 0.0, -1.0]).unwrap();
        let stopping = relative * inverse;
        let found = grip(
            &moving,
            &ground,
            &[GripInput {
                engine_force_n: 0.0,
                brake_cap_ns: 1.0e9,
            }],
            DT,
        );
        assert_eq!(found.skid, vec![1.0]);
        assert!(
            (found.forward_impulse_ns[0] + stopping).abs() < 1.0e-9,
            "{} vs {stopping}",
            found.forward_impulse_ns[0]
        );
        let capped = grip(
            &moving,
            &ground,
            &[GripInput {
                engine_force_n: 0.0,
                brake_cap_ns: 20.0,
            }],
            DT,
        );
        assert!((capped.forward_impulse_ns[0] + 20.0).abs() < 1.0e-9);
        // Faster, the brake asks for more than the tyre's circle: weighed at half, the
        // impulse shrinks to twice the load over the tick times the slip.
        moving.velocity[2] = -10.0;
        let slide = grip(
            &moving,
            &ground,
            &[GripInput {
                engine_force_n: 0.0,
                brake_cap_ns: 1.0e9,
            }],
            DT,
        );
        assert!(slide.skid[0] < 0.5, "{}", slide.skid[0]);
        assert!((slide.forward_impulse_ns[0] + 2.0 * 2943.0 * DT * 10.5).abs() < 1.0e-6);
        // Without an engine or a brake a wheel rolls free.
        let free = grip(
            &moving,
            &ground,
            &[GripInput {
                engine_force_n: 0.0,
                brake_cap_ns: 0.0,
            }],
            DT,
        );
        assert_eq!(free.forward_impulse_ns, vec![0.0]);
    }

    #[test]
    fn a_tyre_gives_at_most_its_load_and_slide_shrinks_both_impulses_to_the_circle() {
        let body = car();
        let ground = [tyre_on(RIGHT, 1000.0)];
        // Asked: the engine's 5000 N over the tick, half applied: 41.7 N s; the most the
        // tyre gives: the load over the tick times its slip: 175 N s. It holds.
        let full = grip(
            &body,
            &ground,
            &[GripInput {
                engine_force_n: 5000.0,
                brake_cap_ns: 0.0,
            }],
            DT,
        );
        assert_eq!(full.skid, vec![1.0]);
        // Unloaded, nothing is kept.
        let bare = [tyre_on(RIGHT, 0.0)];
        let slide = grip(
            &body,
            &bare,
            &[GripInput {
                engine_force_n: 5000.0,
                brake_cap_ns: 0.0,
            }],
            DT,
        );
        assert_eq!(slide.skid, vec![0.0]);
        assert_eq!(slide.impulse_ns, [0.0; 3]);
        // At a load of 100 N the circle is 17.5 N s; weighed at half, the forward impulse
        // may reach twice it, as in the library.
        let light = [tyre_on(RIGHT, 100.0)];
        let slide = grip(
            &body,
            &light,
            &[GripInput {
                engine_force_n: 5000.0,
                brake_cap_ns: 0.0,
            }],
            DT,
        );
        let expected = 100.0 * DT * 10.5 / (5000.0 * DT * FORWARD_SHARE);
        assert!(
            (slide.skid[0] - expected).abs() < 1.0e-12,
            "{} {expected}",
            slide.skid[0]
        );
        assert!((slide.impulse_ns[2] + 2.0 * 100.0 * DT * 10.5).abs() < 1.0e-9);
    }
    /// The loop the engine runs, in three dimensions: a four-wheel car with a real inertia
    /// holds a small pitch as long as the integrator's own copy does. The harness's stand-in
    /// for the library turns the body as the library does.
    #[test]
    fn a_four_wheel_car_keeps_its_pitch_s_swing_in_the_loop_the_engine_runs() {
        let positions: Vec<V3> = [-0.8, 0.8]
            .iter()
            .flat_map(|x| [-1.3, 1.3].iter().map(move |z| [*x, 0.0, *z]))
            .collect();
        let specs = positions
            .iter()
            .map(|position| wheel(*position, K_W, 0.0, 0.0, Some(220.0), 0.0))
            .collect();
        let model = VehicleModel::resolve(&vehicle(specs, 8, vec![]), 1200.0).unwrap();
        let ground = [flat(0.0), flat(0.0), flat(0.0), flat(0.0)];
        let (mut state, mut body) = resting(&model);
        for d in state.wheels.iter_mut() {
            *d = WheelDynamic {
                compression_m: X_EQ,
                rate_mps: 0.0,
                rim_strikes: 0,
            };
        }
        body.mass = 1200.0;
        body.inverse_inertia = [
            [1.0 / 1636.0, 0.0, 0.0],
            [0.0, 1.0 / 1924.0, 0.0],
            [0.0, 0.0, 1.0 / 360.0],
        ];
        let half = 1.0e-4_f64.psin();
        body.rotation = [half, 0.0, 0.0, 1.0];
        let mut copy = (state, body);
        let turn = |copy: &mut (Dynamics, Chassis), landed: bool| {
            let mut most = 0.0f64;
            for _ in 0..37 {
                for _ in 0..4 {
                    let tick = model
                        .step(&mut copy.0, &copy.1, &ground, GRAVITY, DT)
                        .unwrap();
                    if landed {
                        let landing = landing(&copy.1, &tick, GRAVITY, 4, DT);
                        copy.1.velocity = add(copy.1.velocity, landing.linear);
                        copy.1.angular = add(copy.1.angular, landing.angular);
                        library(&mut copy.1, tick.force, tick.torque);
                        copy.1.velocity = sub(copy.1.velocity, landing.linear);
                        copy.1.angular = sub(copy.1.angular, landing.angular);
                    } else {
                        copy.1.position = tick.copy_position;
                        copy.1.velocity = tick.copy_velocity;
                        copy.1.rotation = tick.copy_rotation;
                        copy.1.angular = tick.copy_angular;
                    }
                }
                most = most.max(2.0 * copy.1.rotation[0].abs());
            }
            most
        };
        let first: f64 = turn(&mut copy, true);
        assert!((first / 2.0e-4 - 1.0).abs() < 0.05, "{first}");
        let mut drifted = 0.0f64;
        for _ in 0..39 {
            drifted = drifted.max((turn(&mut copy, true) / first - 1.0).abs());
        }
        assert!(drifted < 0.03, "{drifted}");
        // The same through the copy alone: after forty periods the landed body is within ten
        // microns of it.
        let (mut state, mut body) = resting(&model);
        for d in state.wheels.iter_mut() {
            *d = WheelDynamic {
                compression_m: X_EQ,
                rate_mps: 0.0,
                rim_strikes: 0,
            };
        }
        body.mass = 1200.0;
        body.inverse_inertia = [
            [1.0 / 1636.0, 0.0, 0.0],
            [0.0, 1.0 / 1924.0, 0.0],
            [0.0, 0.0, 1.0 / 360.0],
        ];
        body.rotation = [half, 0.0, 0.0, 1.0];
        let mut pure = (state, body);
        let first_pure: f64 = turn(&mut pure, false);
        assert!(
            (first_pure / first - 1.0).abs() < 1.0e-9,
            "{first_pure} vs {first}"
        );
        assert!(
            sub(pure.1.position, copy.1.position)
                .iter()
                .all(|c| c.abs() < 1.0e-5),
            "{:?} vs {:?}",
            pure.1.position,
            copy.1.position
        );
    }
}
