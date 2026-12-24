//! The wheels of a vehicle between two steps of its body: the model of steps 1 and 2 of
//! `docs/design/vehicle-dynamics.md`.
//!
//! A wheel hangs on a strut: a spring, a damper with one rate in bump and another in rebound,
//! a limited travel that ends in a progressive bump stop (and as firm a droop stop) and, when
//! it is on an anti-roll bar, the travel of its partner on the axle. A wheel without a tyre is
//! a point on that strut, as every wheel was before step 1: it takes the ground's force the
//! library's ray-cast controller gave it. A wheel with a tyre has a mass of its own between the
//! strut and a second spring, the tyre, whose stiffness follows from its inflation pressure
//! and its section; squashed as far as its sidewall it lands on its rim, a stiff stop, and
//! every landing there is counted. The tyre's grip is its own since step 2: the force a
//! wheel gives the ground lengthways and sideways follows from its slip, the ratio of how
//! fast its rim turns to how fast its contact moves forward and the angle of its sideways
//! slide, through the Magic Formula of the literature on a slip the tyre stores over the
//! distance it rolls. In adhesion the stored slip is a spring that winds up with the contact's
//! slip velocity, so a car holds on a slope with its brakes on; past the adhesion limit the
//! contact slides with the force the curve gives the slip of the moment. The two forces stay
//! on the friction ellipse. The wheel's spin is a state too, turned by the engine's torque
//! and held by the brake, and the tyre's force is taken at the end of the substep in it, so
//! the spin is stable at any speed. A wheel the handbrake holds at a standstill slides as a
//! whole: its sideways force is the sliding friction against the way its contact slides, so
//! a car at speed swings its tail on the handbrake ([`LOCKED_RIM_SHARE`]).
//!
//! On soft ground (step 4) a wheel sinks until the ground carries its load, after Bekker's
//! pressure-sinkage relation in closed form: the plane it stands on is that much lower, the
//! soil's shear strength caps what its tyre finds ([`soil_share`]), and the depth it compacts
//! beyond the rut it came into is a resistance the adapter applies ([`compaction_n`]). What a
//! wheel sinks is state, [`SoftState`], hashed only while there is any: a world on firm
//! ground steps to the bit as it did. The tyre's moment about its steering axis from its
//! pneumatic trail is read ([`WheelTick::aligning_torque_nm`]), and it moves the steering of
//! a vehicle with a `steering` block once its driver lets go of it, while the vehicle rolls
//! ([`SteeringModel`], [`STEERING_STILL_MPS`]): the angle and its rate are the steering's
//! state, hashed with it.
//!
//! The module is pure: it names no type of the physics library and touches no body. Once a
//! tick the adapter ([`crate::physics`]) casts each wheel's shape and hands over the plane it
//! met and the chassis as it stands; this module steps the wheels, and with them a copy of the
//! chassis, `wheel_substeps` times, and what the engine and the brakes ask of each wheel's
//! tyre ([`TyreAsk`]). The springs act from where everything is (the symplectic
//! way: a force changes the velocity, the new velocity the position); the dampers, the stops
//! and the rim are taken at the end of the substep and solved for, which is what lets a tyre be
//! twenty times stiffer than its spring on a sixtieth of the air time a tick has. What comes
//! back is the force and the torque the wheels gave the chassis on average over the tick,
//! without its weight, for the adapter to hold on the library's body over its step.
//!
//! What the wheels keep from tick to tick (how far each spring is compressed, how fast, how
//! often the rim has landed, how fast each spins and the slip its tyre has stored) is the
//! simulation's and is hashed; the copy of the chassis is
//! read again at every tick, so a collision or a command that moves the body is seen at once.
//! The copy is the chassis with every dynamic body a joint holds to it: the adapter gives it
//! with the mass, the centre of mass and the inertia of all of them together, and
//! [`Chassis::offset`] from the body's own centre of mass to that of the copy, from where the
//! wheels hang. So the springs of a dumper whose bed hinges on it carry the bed and its load
//! (`docs/design/vehicle-dynamics.md`, *A vehicle's jointed bodies*).

use std::fmt;

use crate::drivetrain::Held as ClutchHeld;
use crate::drivetrain::{Drive, DrivetrainModel, DrivetrainState, DrivetrainTick, WheelLoad};
use crate::physics::{DrivetrainSpec, VehicleSpec, WheelSpec};
use crate::tracks::BandGrip;
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_world::SoftGround;
use gamecraft_world::limits::{
    ANTI_ROLL_MAX_N_PER_M, RUT_CELL_M, TYRE_CORNERING_STIFFNESS_DEFAULT_N_PER_RAD,
    TYRE_CORNERING_STIFFNESS_MAX_N_PER_RAD, TYRE_CORNERING_STIFFNESS_MIN_N_PER_RAD,
    TYRE_CURVATURE_DEFAULT, TYRE_CURVATURE_MAX, TYRE_CURVATURE_MIN, TYRE_DAMPING_DEFAULT_N_S_PER_M,
    TYRE_DAMPING_MAX_N_S_PER_M, TYRE_LATERAL_SHAPE_DEFAULT, TYRE_LOAD_SENSITIVITY_DEFAULT,
    TYRE_LOAD_SENSITIVITY_MAX, TYRE_LONGITUDINAL_SHAPE_DEFAULT, TYRE_PEAK_FRICTION_DEFAULT,
    TYRE_PEAK_FRICTION_MAX, TYRE_PEAK_FRICTION_MIN, TYRE_PNEUMATIC_TRAIL_MAX_M,
    TYRE_PNEUMATIC_TRAIL_MIN_M, TYRE_PNEUMATIC_TRAIL_SHARE, TYRE_PRESSURE_DEFAULT_KPA,
    TYRE_PRESSURE_MAX_KPA, TYRE_REFERENCE_LOAD_DEFAULT_N, TYRE_REFERENCE_LOAD_MAX_N,
    TYRE_REFERENCE_LOAD_MIN_N, TYRE_RELAXATION_LENGTH_DEFAULT_M, TYRE_RELAXATION_LENGTH_MAX_M,
    TYRE_RELAXATION_LENGTH_MIN_M, TYRE_SHAPE_MAX, TYRE_SHAPE_MIN, TYRE_SIDEWALL_DEFAULT_M,
    TYRE_SIDEWALL_MAX_M, TYRE_SLIP_STIFFNESS_DEFAULT, TYRE_SLIP_STIFFNESS_MAX,
    TYRE_SLIP_STIFFNESS_MIN, TYRE_WIDTH_DEFAULT_M, TYRE_WIDTH_MAX_M, VEHICLE_WHEEL_SUBSTEPS_MAX,
    VEHICLE_WHEELS_MAX, WHEEL_BUMP_STOP_DEFAULT_M, WHEEL_DAMPER_MAX_N_S_PER_M,
    WHEEL_MASS_DEFAULT_KG, WHEEL_MASS_MAX_KG, WHEEL_MASS_MIN_KG, WHEEL_SPRING_MAX_N_PER_M,
    WHEEL_SUSPENSION_MAX_M,
};

/// A vector in the world.
type V3 = [f64; 3];

/// Down, the entity's own: the way a strut points.
const DOWN: V3 = [0.0, -1.0, 0.0];

/// The way the body faces: -z.
const FORWARD: V3 = [0.0, 0.0, -1.0];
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
    /// Its tyre's grip against the ground: two force curves from its slip.
    pub grip: GripModel,
    /// Whether the engine drives it.
    pub drive: bool,
    /// Whether it steers.
    pub steer: bool,
    /// The band it is a road wheel of, by its place among the vehicle's `tracks`, when it is
    /// one: it turns with the band's sprocket and grips with the band's law, never a tyre's.
    pub band: Option<usize>,
    /// Whether the document gave the spring in newtons per metre rather than for each
    /// kilogram of the body: what an error names.
    spring_given: bool,
    /// The same for the damper's rates.
    damper_given: bool,
}

/// A band of a tracked vehicle, resolved ([`VehicleModel::resolve`],
/// [`BandModel::resolve`]): the road wheels it binds and what it gives the ground.
#[derive(Clone, Debug, PartialEq)]
pub struct BandModel {
    /// `left` or `right`: what an error names it by.
    pub name: &'static str,
    /// Its road wheels, by their places among the vehicle's wheels.
    pub stations: Vec<usize>,
    /// Its sprocket's radius, metres: the band's speed over the ground is its turn times
    /// this, and it is the arm every station's lengthways force acts on.
    pub sprocket_radius_m: f64,
    /// How long and how wide it lies on the ground, metres: its pressure is its load over
    /// the two.
    pub length_m: f64,
    pub width_m: f64,
    /// Its grip.
    pub grip: BandGrip,
}

impl BandTick {
    /// What a band that is not there read.
    const NOTHING: BandTick = BandTick {
        name: "",
        sprocket_mps: 0.0,
        slip: 0.0,
        load_n: 0.0,
        sinkage_m: 0.0,
        ground_pressure_pa: 0.0,
    };
}

impl BandModel {
    /// Resolves one band of the component's `tracks` block, `name`d `tracks.left` or
    /// `tracks.right` in an error, over the vehicle's `wheels`: its road wheels exist and are
    /// no road wheel twice, they carry no tyre (the band sits between them and the ground),
    /// and its numbers are in range, each left out for its default. The fence trusts nothing
    /// the document checked.
    pub fn resolve(
        band: &gamecraft_world::Band,
        name: &'static str,
        wheels: &[WheelSpec],
    ) -> Result<BandModel, ModelError> {
        let at = |field: &str| format!("tracks.{name}.{field}");
        if band.wheels.is_empty() || band.wheels.len() > VEHICLE_WHEELS_MAX {
            return Err(ModelError::Bad(format!(
                "`{}` names {} road wheels, and it must name 1 to {VEHICLE_WHEELS_MAX}",
                at("wheels"),
                band.wheels.len()
            )));
        }
        let mut stations = Vec::with_capacity(band.wheels.len());
        for (place, &wheel) in band.wheels.iter().enumerate() {
            let field = format!("wheels[{place}]");
            let Some(spec) = wheels.get(wheel) else {
                return Err(ModelError::Bad(format!(
                    "`{}` is {wheel}, above the vehicle's {} wheels: the place of a wheel,                      from 0 to {}",
                    at(&field),
                    wheels.len(),
                    wheels.len().saturating_sub(1)
                )));
            };
            if stations.contains(&wheel) {
                return Err(ModelError::Bad(format!(
                    "`{}` is {wheel}, already tracks.{name}.wheels[{}]: a road wheel is named                      once",
                    at(&field),
                    stations.iter().position(|&s| s == wheel).unwrap_or(0)
                )));
            }
            if spec.has_tyre() {
                return Err(ModelError::Bad(format!(
                    "`{}` is {wheel}, and that wheel has a tyre: a band's road wheel carries                      none, the band lies between it and the ground; leave the tyre's fields                      out of wheels[{wheel}]",
                    at(&field)
                )));
            }
            stations.push(wheel);
        }
        let given = |field: &str, value: Option<f64>, default: f64, range: (f64, f64)| {
            let value = value.unwrap_or(default);
            if !(value.is_finite() && (range.0..=range.1).contains(&value)) {
                return Err(ModelError::Bad(format!(
                    "`{}` is {value}, and it must be from {} to {}",
                    at(field),
                    range.0,
                    range.1
                )));
            }
            Ok(value)
        };
        use gamecraft_world::limits;
        Ok(BandModel {
            name,
            stations,
            sprocket_radius_m: given(
                "sprocket_radius_m",
                Some(band.sprocket_radius_m),
                limits::TRACK_SPROCKET_RADIUS_DEFAULT_M,
                (
                    limits::TRACK_SPROCKET_RADIUS_MIN_M,
                    limits::TRACK_SPROCKET_RADIUS_MAX_M,
                ),
            )?,
            length_m: given(
                "length_m",
                Some(band.length_m),
                limits::TRACK_LENGTH_DEFAULT_M,
                (limits::TRACK_LENGTH_MIN_M, limits::TRACK_LENGTH_MAX_M),
            )?,
            width_m: given(
                "width_m",
                Some(band.width_m),
                limits::TRACK_WIDTH_DEFAULT_M,
                (limits::TRACK_WIDTH_MIN_M, limits::TRACK_WIDTH_MAX_M),
            )?,
            grip: BandGrip {
                peak_friction: given(
                    "peak_friction",
                    band.peak_friction,
                    limits::TRACK_PEAK_FRICTION_DEFAULT,
                    (
                        limits::TRACK_PEAK_FRICTION_MIN,
                        limits::TRACK_PEAK_FRICTION_MAX,
                    ),
                )?,
                shear_m: given(
                    "shear_m",
                    band.shear_m,
                    limits::TRACK_SHEAR_DEFAULT_M,
                    (limits::TRACK_SHEAR_MIN_M, limits::TRACK_SHEAR_MAX_M),
                )?,
                relaxation_length_m: given(
                    "relaxation_length_m",
                    band.relaxation_length_m,
                    limits::TRACK_RELAXATION_LENGTH_DEFAULT_M,
                    (
                        limits::TRACK_RELAXATION_LENGTH_MIN_M,
                        limits::TRACK_RELAXATION_LENGTH_MAX_M,
                    ),
                )?,
            },
        })
    }

    /// What the band did, read over its road wheels' ticks: the means over the stations,
    /// the load and the pressure as sums. `NOTHING` where a station has no tick.
    pub fn read(&self, wheels: &[WheelTick]) -> BandTick {
        let (mut sprocket, mut slip, mut load, mut sinkage, mut count) =
            (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0usize);
        for station in &self.stations {
            let Some(wheel) = wheels.get(*station) else {
                return BandTick::NOTHING;
            };
            sprocket += wheel.spin_rad_s * self.sprocket_radius_m;
            slip += wheel.slip_ratio;
            load += wheel.normal_force_n;
            sinkage = sinkage.max(wheel.sinkage_m);
            count += 1;
        }
        let over = |value: f64| {
            if count > 0 { value / count as f64 } else { 0.0 }
        };
        let area = self.length_m * self.width_m;
        BandTick {
            name: self.name,
            sprocket_mps: over(sprocket),
            slip: over(slip),
            load_n: load,
            sinkage_m: sinkage,
            ground_pressure_pa: if area > 0.0 { load / area } else { 0.0 },
        }
    }

    /// The ground one station of the band holds up, square metres: the band's over its road
    /// wheels.
    fn station_area_m2(&self) -> f64 {
        self.length_m * self.width_m / self.stations.len().max(1) as f64
    }
}

/// A vehicle's wheels as numbers, resolved ([`VehicleModel::resolve`]).
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleModel {
    /// Its wheels, in the order the document lists them.
    pub wheels: Vec<WheelModel>,
    /// Its bands, left then right, when the component has a `tracks` block
    /// ([`crate::tracks`]); empty for a vehicle on wheels.
    pub bands: Vec<BandModel>,
    /// How many steps of the wheels run in each tick.
    pub substeps: u32,
    /// Its drivetrain, resolved, when the component has a `drivetrain` block
    /// ([`crate::drivetrain`]); `None` while the engine is a force at the driven wheels.
    pub drivetrain: Option<DrivetrainModel>,
    /// Its steering, resolved, when the component has a `steering` block; `None` while the
    /// wheels take the angle asked of them at once.
    pub steering: Option<SteeringModel>,
}

/// The steering of a vehicle with a `steering` block, resolved
/// ([`VehicleModel::resolve`]): what the tyres' self-aligning moment moves once its driver
/// lets go of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SteeringModel {
    /// The inertia of the steering about the steering wheels' axes, kilograms times metres
    /// squared.
    pub inertia_kg_m2: f64,
    /// Its damping, newton-metre-seconds: the moment against each radian per second.
    pub damping_nm_s: f64,
    /// The most the wheels turn either way, radians.
    pub max_steer_rad: f64,
}

impl SteeringModel {
    /// The steering's angle (radians) and rate (radians per second) after a substep `h`
    /// under the aligning `moment_nm` of its tyres: the rate takes `h` times the moment less
    /// the damping's, over the inertia, and the angle `h` times the new rate, as far as the
    /// lock. At the lock the steering is still when the rate was taking it further out, and
    /// keeps its rate when the moment turns it back in. `None` when anything handed over or
    /// made is not finite, or `h` is not a positive time: the caller leaves the state.
    pub fn after(
        &self,
        steer_rad: f64,
        rate_rad_s: f64,
        moment_nm: f64,
        h: f64,
    ) -> Option<(f64, f64)> {
        if !(h.is_finite() && h > 0.0)
            || !steer_rad.is_finite()
            || !rate_rad_s.is_finite()
            || !moment_nm.is_finite()
            || !(self.inertia_kg_m2.is_finite() && self.inertia_kg_m2 > 0.0)
            || !(self.max_steer_rad.is_finite() && self.max_steer_rad >= 0.0)
        {
            return None;
        }
        if !self.damping_nm_s.is_finite() {
            return None;
        }
        // The steering's own friction: a moment no greater than the stiction moves nothing
        // that is still, so a steering that drives straight stays to the bit; and what has
        // come back to rest under it is still.
        if moment_nm.abs() <= STEERING_STICTION_NM && rate_rad_s.abs() <= STEERING_STILL_RAD_S {
            return Some((steer_rad, 0.0));
        }
        let damping = self.damping_nm_s.max(0.0);
        let rate = rate_rad_s + h * (moment_nm - damping * rate_rad_s) / self.inertia_kg_m2;
        let angle = steer_rad + h * rate;
        if !(angle.is_finite() && rate.is_finite()) {
            return None;
        }
        let limit = self.max_steer_rad;
        if limit == 0.0 {
            return Some((0.0, 0.0));
        }
        if angle.abs() >= limit {
            // Outwards: still at the lock. Inwards: the lock was where it stood.
            let outwards = (angle < -limit && rate < 0.0) || (angle > limit && rate > 0.0);
            let at = if angle < 0.0 { -limit } else { limit };
            return Some((at, if outwards { 0.0 } else { rate }));
        }
        Some((angle, rate))
    }
}

/// The friction of a steering, newton-metres at the steering wheels: a moment no greater
/// than this, the kingpins' and the rack's own resistance, moves a steering that is still
/// not at all, so one that drives straight stays to the bit. The aligning moment of a
/// car's front tyres at a fraction of a degree of slip is of this size.
pub const STEERING_STICTION_NM: f64 = 5.0;
/// How slowly a steering must turn, radians per second, to count as still for the stiction:
/// a twentieth of a degree a second.
pub const STEERING_STILL_RAD_S: f64 = 1.0e-3;
/// How fast, metres per second over the ground, a vehicle must roll for its tyres' moment
/// to move a steering its driver has let go of: walking pace. Under it the steering stands
/// where it is and is still, as a parked car's does. The moment grows with the lateral
/// force, and that with the square of the speed, so it is little at a crawl, where a driver
/// turns the wheel by hand; and a tyre that settled keeps whatever it wound up while its
/// body bounced until it has rolled a relaxation length or two, which is no moment to steer
/// by.
pub const STEERING_STILL_MPS: f64 = 2.0;

/// What is asked of a vehicle's steering over a tick, for [`VehicleModel::step_driven`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SteeringAsk {
    /// The driver lets go of the steering: nothing is asked of the steering wheels, and the
    /// tyres' self-aligning moment moves them ([`SteeringModel::after`]). While the driver
    /// asks an angle the adapter moves them at the block's rate, and the moment is only read.
    pub released: bool,
}

impl SteeringAsk {
    /// The driver holds the steering at the angle asked of it.
    pub const HELD: SteeringAsk = SteeringAsk { released: false };
    /// The driver has let go: the tyres' moment moves the steering.
    pub const RELEASED: SteeringAsk = SteeringAsk { released: true };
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
    /// Where the body's own centre of mass is from the copy's, in the body's frame. The copy
    /// is the chassis with every dynamic body a joint holds to it, so its centre of mass is
    /// that of all of them together; the wheels hang from the body, and their places are
    /// given from the body's own centre of mass. Nothing for a chassis that carries nothing
    /// jointed to it.
    pub offset: V3,
    /// What rests on it without a joint pushes it with, newtons in the world: the force of
    /// the contacts between the bodies of the copy and the dynamic bodies that touch them (a
    /// crate in a bed), as the library's last step solved them. The copy feels it on every
    /// substep, as it feels its weight; the library's body already does, through those
    /// contacts. Nothing where nothing rests on it.
    pub load: V3,
    /// The moment of that force about the copy's centre of mass, newton-metres in the world:
    /// a load behind the middle presses the rear struts more.
    pub load_torque: V3,
    /// How the chassis goes and answers what the wheels give it where a joint leaves some of
    /// what it carries a way to go: `mass` and `inverse_inertia` are what the wheels carry,
    /// this is what their forces move. `None` where all of it moves as one body.
    pub gives: Option<Gives>,
}

/// How a chassis with jointed bodies answers a force and a torque at the copy's centre of
/// mass, as rows on the world axes (the inverse of its articulated inertia), and how it goes
/// without them: under the weight of all of it and what its joints and bodies do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gives {
    /// What answers a push: the mass matrix, its slide first and its turn after.
    pub weighs: [[f64; 6]; 6],
    /// The angular acceleration a torque gives.
    pub turn_of_torque: [[f64; 3]; 3],
    /// The angular acceleration a force gives.
    pub turn_of_force: [[f64; 3]; 3],
    /// The acceleration of the centre a torque gives.
    pub slide_of_torque: [[f64; 3]; 3],
    /// The acceleration of the centre a force gives.
    pub slide_of_force: [[f64; 3]; 3],
    /// The angular acceleration without the wheels.
    pub turning: V3,
    /// The acceleration of the centre without the wheels.
    pub going: V3,
}

impl Gives {
    /// How the centre goes and how it turns, a second, with what the wheels give it. What
    /// rests on it is in how it goes without them.
    fn gains(&self, force: V3, torque: V3) -> (V3, V3) {
        let (going, turning) = self.of_push(force, torque);
        (add(self.going, going), add(self.turning, turning))
    }

    /// What a force through the centre and a torque give: how the centre goes, how it turns.
    pub fn of_push(&self, force: V3, torque: V3) -> (V3, V3) {
        (
            add(
                mat_vec(self.slide_of_force, force),
                mat_vec(self.slide_of_torque, torque),
            ),
            add(
                mat_vec(self.turn_of_force, force),
                mat_vec(self.turn_of_torque, torque),
            ),
        )
    }
}

/// The mass matrix of one body about its centre of mass, its slide first and its turn after;
/// `None` where its inertia has no inverse.
fn weighs_as_one(mass: f64, inverse_inertia: [[f64; 3]; 3]) -> Option<[[f64; 6]; 6]> {
    let inertia = mat_inverse(inverse_inertia)?;
    let mut weighs = [[0.0; 6]; 6];
    for (i, row) in weighs.iter_mut().enumerate() {
        for (j, slot) in row.iter_mut().enumerate() {
            *slot = match (i, j) {
                (0..3, 0..3) if i == j => mass,
                (3..6, 3..6) => inertia
                    .get(i - 3)
                    .and_then(|row| row.get(j - 3))
                    .copied()
                    .unwrap_or(0.0),
                _ => 0.0,
            };
        }
    }
    Some(weighs)
}

impl Chassis {
    /// Whether anything rests on it ([`Chassis::load`]). A chassis without a load steps to
    /// the bit as one did before loads were counted.
    fn loaded(&self) -> bool {
        self.load != [0.0; 3] || self.load_torque != [0.0; 3]
    }
}

/// What a wheel keeps of soft ground from tick to tick (step 4): how far it has sunk, the
/// rut it is in, and the load its tyre gave the ground at the last tick, from which the
/// ground's answer is worked out once a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftState {
    /// How far the wheel has sunk into the ground, metres: what the plane it stands on is
    /// lowered by, following the ground's answer at [`SINKAGE_RATE_M_PER_S`].
    pub sinkage_m: f64,
    /// The cell of the deformation layer the wheel is over, and how deep that cell was when
    /// the wheel came into it: the depth it compacts beyond that is its resistance. `None`
    /// off soft ground.
    pub rut: Option<([i64; 2], f64)>,
    /// How much ground the wheel still has to roll over in the cell it is in before its rut
    /// there is paid for, metres: the cell's length when it came into ground no wheel had
    /// sunk, less what was sunk already, and nothing once it rolled that far.
    pub fresh_m: f64,
    /// What the tyre gave the ground over the last tick, newtons, the mean.
    pub load_n: f64,
}

impl SoftState {
    /// A wheel that sank nowhere, on any ground.
    pub const NONE: SoftState = SoftState {
        sinkage_m: 0.0,
        rut: None,
        fresh_m: 0.0,
        load_n: 0.0,
    };

    /// Whether anything of it is not the start's. Hashed only then, so a wheel on firm
    /// ground, or one that came out of the mud, hashes as it did before step 4.
    pub fn is_kept(self) -> bool {
        self.sinkage_m != 0.0 || self.rut.is_some()
    }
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
    /// How fast the wheel spins about its axle, radians per second: positive forwards.
    pub spin_rad_s: f64,
    /// The slip its tyre has stored, lengthways: the slip ratio its force follows in
    /// adhesion, wound up by the contact's slip velocity as far as the adhesion limit.
    pub slip_longitudinal: f64,
    /// The same sideways, as the tangent of a slip angle.
    pub slip_lateral: f64,
    /// What it keeps of soft ground (step 4): nothing on firm ground.
    pub soft: SoftState,
}

/// What the vehicle's wheels keep from tick to tick ([`VehicleModel::new_state`]). A
/// tyre-less wheel keeps nothing: its compression is read from the ground each tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Dynamics {
    /// Per wheel, in the order of the model.
    pub wheels: Vec<WheelDynamic>,
    /// What the drivetrain keeps, when the vehicle has one ([`crate::drivetrain`]).
    pub drivetrain: Option<DrivetrainState>,
    /// How far the steering wheels are turned, radians, positive to the left: what the
    /// steering keeps when the vehicle has a `steering` block, moved towards the angle asked
    /// of it at the block's rate while the driver asks one
    /// ([`crate::physics::Vehicle::feed`]), and by the tyres' self-aligning moment once the
    /// driver lets go ([`SteeringModel`]); 0 without one.
    pub steer_rad: f64,
    /// How fast the steering wheels turn about their axes, radians per second, positive to
    /// the left: the steering's state while the tyres' moment moves it; 0 while the block's
    /// rate moves it, and without a block.
    pub steer_rate_rad_s: f64,
    /// Where the copy of the chassis ended the last tick, while a brake holds a tyre: what
    /// the body moved besides, by a joint's drive or a push the copy knows nothing of, winds
    /// the held tyres at the next ([`VehicleModel::step_driven`]). Nothing while no brake
    /// holds a tyre.
    pub place: Option<Place>,
}

/// Where a chassis stands: its own centre of mass and its rotation, in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub position: V3,
    pub rotation: [f64; 4],
}

impl Place {
    /// How far the body at `now` is from this place at the point `at` of it, metres, and
    /// nothing under what a body that stands still moves in `dt` ([`PLACE_STILL_MPS`]).
    fn missed(&self, now: &Place, at: V3, dt: f64) -> V3 {
        let turned = rotation_between(self.rotation, now.rotation);
        let by = add(
            sub(now.position, self.position),
            cross(turned, sub(at, now.position)),
        );
        if by.iter().all(|c| c.is_finite()) && norm(by) >= PLACE_STILL_MPS * dt {
            by
        } else {
            V3::default()
        }
    }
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
    /// How fast the wheel spun, radians per second, the mean over the tick.
    pub spin_rad_s: f64,
    /// The slip ratio of the contact, the mean over the tick: the rim's speed over the
    /// ground less the contact's, over the contact's speed (never under
    /// [`SLIP_SPEED_MIN_MPS`]).
    pub slip_ratio: f64,
    /// The contact's slip angle, radians: the tangent of it is how fast the contact slides
    /// to the wheel's left over how fast it moves, the mean of the tangents over the tick.
    /// A tyre whose contact slides to its left pushes it to its right, so in a turn to the
    /// left the slip angle is negative and the sideways force positive.
    pub slip_angle: f64,
    /// How fast the contact slid sideways, to the wheel's left, metres per second, the mean
    /// over the tick; 0 in the air.
    pub side_speed_mps: f64,
    /// What the tyre gave along the wheel's rolling direction, newtons, the mean over the
    /// tick: positive drives it forward.
    pub longitudinal_force_n: f64,
    /// What it gave along the axle, positive to the wheel's left, newtons, the mean over the
    /// tick: in a turn to the left, positive.
    pub lateral_force_n: f64,
    /// The share of its grip the tyre kept, the mean over the tick: 1 within the friction
    /// ellipse while it adheres, the sliding force's share of the peak in a slide.
    pub skid: f64,
    /// The most of the friction ellipse the tyre asked for in the tick: 1 on it.
    pub asked: f64,
    /// The torque the drivetrain put on the wheel about its axle, newton-metres, the mean
    /// over the tick; 0 for a wheel it does not drive, and for a vehicle without one.
    pub drive_torque_nm: f64,
    /// The torque the brakes put on the wheel about its axle when the component has a
    /// `brakes` block, newton-metres: the service brake's share of `brake`, with the
    /// handbrake's; 0 without the block, as the brake is a force at the contact then.
    pub brake_torque_nm: f64,
    /// How far the wheel has sunk into soft ground at the end of the tick, metres; 0 on firm
    /// ground and in the air (step 4).
    pub sinkage_m: f64,
    /// The depth of the rut under the wheel: the ground's answer to its load with what its
    /// slip digs, or the rut it came into, whichever is deeper, metres. The cell of the
    /// deformation layer under the wheel is pressed to it; 0 off soft ground.
    pub rut_depth_m: f64,
    /// The resistance of the rut the wheel compacts, newtons, the mean over the tick: the
    /// work its new sinkage does on each metre of fresh ground it rolls over, from the moment
    /// it comes into a cell of the layer until it has rolled the cell's length. The adapter
    /// applies it as an impulse that never pushes the vehicle backwards, and scales what it
    /// reads to what it applied; 0 for a wheel that does not roll, in a rut that was already
    /// there, and on a body at rest.
    pub compaction_n: f64,
    /// The pressure the wheel puts on the ground, pascals: the inflation pressure and the
    /// carcass's when the tyre flattens, the pressure at the bottom of its rut when it stays
    /// round; 0 off soft ground.
    pub ground_pressure_pa: f64,
    /// What the soil's shear strength leaves of the tyre's grip, as a friction
    /// (Mohr-Coulomb's `c / p + tan(phi)` at that pressure); `None` off soft ground.
    pub soil_friction: Option<f64>,
    /// The tyre's moment about its steering axis from its pneumatic trail, newton-metres,
    /// the mean over the tick: positive to the left, as `steer_deg`. In a turn to the left
    /// it is negative, where it turns the wheel back toward straight. Read, not applied.
    pub aligning_torque_nm: f64,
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
            spin_rad_s: 0.0,
            slip_ratio: 0.0,
            slip_angle: 0.0,
            side_speed_mps: 0.0,
            longitudinal_force_n: 0.0,
            lateral_force_n: 0.0,
            skid: 1.0,
            asked: 0.0,
            drive_torque_nm: 0.0,
            brake_torque_nm: 0.0,
            sinkage_m: 0.0,
            rut_depth_m: 0.0,
            compaction_n: 0.0,
            ground_pressure_pa: 0.0,
            soil_friction: None,
            aligning_torque_nm: 0.0,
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
    /// What the drivetrain did, when the vehicle has one ([`crate::drivetrain`]).
    pub drivetrain: Option<DrivetrainTick>,
    /// Per band, left then right, when the vehicle has tracks ([`crate::tracks`]); empty on
    /// wheels.
    pub bands: Vec<BandTick>,
}

/// What one band of a tracked vehicle did in a tick ([`VehicleTick::bands`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandTick {
    /// `left` or `right`.
    pub name: &'static str,
    /// How fast its sprocket lays the band over the ground, metres per second, the mean
    /// over its road wheels: its turn times its radius. Forward is positive.
    pub sprocket_mps: f64,
    /// Its slip: the sprocket's speed over the ground less the ground's, over a metre a
    /// second at least, the mean over its road wheels, as a wheel's `slip_ratio`.
    pub slip: f64,
    /// What it carried, newtons: its road wheels' loads together, the mean over the tick.
    pub load_n: f64,
    /// How deep its deepest road wheel sank, metres; 0 on firm ground.
    pub sinkage_m: f64,
    /// The pressure it puts on the ground, pascals: what it carried over its length times
    /// its width.
    pub ground_pressure_pa: f64,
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
    let answered = chassis.gives.map(|gives| gives.gains(force, torque));
    // What rests on the body pushes the library's body through its contacts, as it pushed
    // the copy ([`Chassis::load`]).
    let (force, torque) = if chassis.loaded() {
        (add(force, chassis.load), add(torque, chassis.load_torque))
    } else {
        (force, torque)
    };
    for _ in 0..substeps {
        if let Some((going, turning)) = answered {
            v = add(v, scale(going, h));
            w = add(w, scale(turning, h));
        } else {
            let acceleration = add(scale(force, inv_mass), gravity);
            v = add(v, scale(acceleration, h));
            w = add(w, scale(mat_vec(chassis.inverse_inertia, torque), h));
        }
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
/// mass of the chassis's own body, in its frame (to which [`Chassis::offset`] brings it when
/// the copy carries more than that body); the strut hangs along the
/// body's -y and the axle is its +x (so the wheel rolls towards -z, the facing), turned
/// about the body's +y by `steer` radians: positive to the left, as for the entity's yaw.
pub fn wheel_frame(chassis: &Chassis, mount: V3, steer: f64) -> WheelFrame {
    let mount = if chassis.offset == [0.0; 3] {
        mount
    } else {
        add(mount, chassis.offset)
    };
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

/// How far a tyre rolls before its lengthways force follows a new slip, metres: less than
/// sideways, about the length of its contact patch [E]
/// (`docs/design/vehicle-dynamics-research.md`, *2.5*).
pub const LONGITUDINAL_RELAXATION_M: f64 = 0.05;
/// The least speed a slip is measured against, metres per second: below it the contact
/// point's slip velocity counts as slip over this distance, so a tyre at a standstill has a
/// slip to read and nothing divides by zero (`vehicle-dynamics-research.md`, *2.1*).
pub const SLIP_SPEED_MIN_MPS: f64 = 1.0;
/// How far, in units of the slip at which a force curve would reach its peak if it stayed
/// straight from zero (its peak over its slope at zero), a tyre is still said to adhere:
/// up to here the force follows the slip the tyre has stored, and the contact winds up like
/// a spring. Beyond it the contact slides, and the force is the curve's at the slip of the
/// moment. Twice: the curve is within a percent of its peak there.
pub const ADHESION_SLIP_SHARE: f64 = 2.0;
/// How far past the adhesion limit, in the same units, the slide is complete: between the
/// two the force passes from the stored slip to the moment's.
pub const SLIDE_BLEND_SHARE: f64 = 2.0;
/// How much a tyre damps the slip velocity of its contact while it adheres, newtons per
/// metre per second, at a standstill [E]: the spring of its stored slip would ring on the
/// car and on the wheel's spin for ever at a standstill without it, since the rolling that
/// relaxes a slip stops there. It fades with the square of the contact's speed over
/// [`SLIP_DAMPING_FADE_MPS`], so at speed it changes a slip's force by a few percent at
/// most.
pub const SLIP_DAMPING_N_S_PER_M: f64 = 10_000.0;
/// The speed the slip damping fades over, metres per second.
pub const SLIP_DAMPING_FADE_MPS: f64 = 1.0;
/// How slowly a contact must move over the ground for its tyre to take its slip as none,
/// metres per second: a tenth of a micrometre a second. A resting car's copy never stands
/// perfectly still (its springs and the round-off of a tick move it by picometres), and at
/// a standstill a tyre's stored slip has nothing to relax it: without this the noise would
/// wind the tyres up, a tick at a time, and the car would never hold still to the bit. A car
/// that really moves is a thousand times over it.
pub const SLIP_VELOCITY_STILL_MPS: f64 = 1.0e-7;
/// The share of `mass x radius^2` that is a wheel's inertia about its axle: most of a
/// wheel's mass is in its tyre and its rim, far from the axle [E].
pub const WHEEL_INERTIA_SHARE: f64 = 0.8;
/// How fast a wheel's rim may turn over the ground, metres per second: an engine that spins
/// a wheel in the air for ever is stopped here.
pub const RIM_SPEED_MAX_MPS: f64 = 400.0;
/// The least share of a wheel's radius that stays between its centre and its contact when
/// the tyre is squashed: the moment arm the tyre's force and the engine's torque act with.
/// A tyre never squashes past its sidewall by more than a few millimetres (the rim's stop
/// is many times stiffer), so the share only guards a pack that gives a sidewall as tall as
/// the wheel.
pub const MOMENT_ARM_MIN_SHARE: f64 = 0.1;
/// How far, in units of the reference load, a load may depart from it before the friction's
/// load sensitivity is clamped: beyond, the friction is the clamp's and the force grows
/// with the load alone, never extrapolated (`vehicle-dynamics-research.md`, *2.2*).
pub const LOAD_SENSITIVITY_CLAMP: f64 = 2.0;

/// One direction of a tyre's force against the ground: the Magic Formula of the literature,
/// `D sin(C atan(B x - E (B x - atan(B x))))` with `x` the slip (Bakker, Nyborg & Pacejka
/// 1987; Pacejka 2012, ch. 4). `D` is the peak, `B C D` the slope at zero slip, `C` the
/// shape and `E` the curvature near the peak. Clean room: the formula and nothing else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForceCurve {
    /// `B`.
    pub stiffness: f64,
    /// `C`.
    pub shape: f64,
    /// `D`, newtons.
    pub peak_n: f64,
    /// `E`.
    pub curvature: f64,
}

impl ForceCurve {
    /// The curve of a peak of `peak_n` newtons whose slope at zero slip is `slope_n` newtons
    /// per unit of slip. With no peak or no slope, a curve that gives nothing.
    pub fn new(peak_n: f64, slope_n: f64, shape: f64, curvature: f64) -> ForceCurve {
        let straight = peak_n.is_finite()
            && peak_n > 0.0
            && slope_n.is_finite()
            && slope_n > 0.0
            && shape.is_finite()
            && shape > 0.0;
        let stiffness = if straight {
            slope_n / (shape * peak_n)
        } else {
            0.0
        };
        ForceCurve {
            stiffness,
            shape,
            peak_n: if straight { peak_n } else { 0.0 },
            curvature,
        }
    }

    /// The force at slip `x`, newtons: the sign of the slip's.
    pub fn at(&self, x: f64) -> f64 {
        if self.peak_n == 0.0 || x == 0.0 {
            return 0.0;
        }
        let bx = self.stiffness * x;
        let bent = bx - self.curvature * (bx - bx.patan());
        self.peak_n * (self.shape * bent.patan()).psin()
    }

    /// How the force changes with the slip at `x`, newtons per unit of slip.
    pub fn slope(&self, x: f64) -> f64 {
        if self.peak_n == 0.0 {
            return 0.0;
        }
        let (b, e, c) = (self.stiffness, self.curvature, self.shape);
        let bx = b * x;
        let bent = bx - e * (bx - bx.patan());
        let bent_slope = b - e * (b - b / (1.0 + bx * bx));
        self.peak_n * c * (c * bent.patan()).pcos() * bent_slope / (1.0 + bent * bent)
    }

    /// The slip at which the curve, staying straight from zero, would reach its peak: the
    /// peak over the slope at zero slip. Infinite for a curve that gives nothing.
    pub fn linear_slip(&self) -> f64 {
        1.0 / (self.stiffness * self.shape)
    }
}

/// A wheel's grip against the ground, resolved from the document
/// ([`VehicleModel::resolve`]): two force curves and what they need. They belong to any
/// wheel, with a tyre of air or without: the load is what the wheel gives the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GripModel {
    /// The peak of the friction at the reference load, a share of it, in either direction.
    pub peak_friction: f64,
    /// How much of its peak the friction loses for each unit of load over the reference.
    pub load_sensitivity: f64,
    /// The load the numbers are given at, newtons.
    pub reference_load_n: f64,
    /// The sideways force per radian of slip angle at the reference load, newtons.
    pub cornering_stiffness_n_per_rad: f64,
    /// The lengthways force for each unit of slip ratio and each newton of load.
    pub slip_stiffness: f64,
    /// How far the tyre rolls before its sideways force follows a new slip, metres.
    pub relaxation_length_m: f64,
    /// The `C` and `E` of the sideways curve.
    pub lateral_shape: f64,
    pub lateral_curvature: f64,
    /// The `C` and `E` of the lengthways curve.
    pub longitudinal_shape: f64,
    pub longitudinal_curvature: f64,
    /// The wheel's inertia about its axle, kilograms times metres squared.
    pub inertia_kg_m2: f64,
    /// How far behind the centre of its contact the tyre's sideways force acts while it
    /// hardly slides, metres: its pneumatic trail, whose moment about a steering axis turns
    /// a steering the driver has let go of back towards straight.
    pub pneumatic_trail_m: f64,
}

/// A smooth step: 0 at and under 0, 1 at and over 1, `t^2 (3 - 2 t)` between; 0 for a
/// `t` that is not finite.
fn smooth_step(t: f64) -> f64 {
    if !t.is_finite() {
        return 0.0;
    }
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much a wheel the handbrake holds slides as a locked one, 0 to 1: nothing for a rim
/// that turns at [`LOCKED_RIM_SHARE`] of its contact's speed or faster, a smooth step to 1
/// for one that stands still, and nothing while the contact slides under
/// [`LOCKED_SLIDE_MIN_MPS`]: a tyre that hardly moves holds as a spring does, exactly so
/// under [`LOCKED_SLIDE_STILL_MPS`]. A speed that is not finite holds.
fn locked_share(rim_mps: f64, floor_mps: f64, slide_speed_mps: f64) -> f64 {
    if !(rim_mps.is_finite() && floor_mps.is_finite() && floor_mps > 0.0)
        || !(slide_speed_mps.is_finite() && slide_speed_mps >= LOCKED_SLIDE_STILL_MPS)
    {
        return 0.0;
    }
    let turning = rim_mps.abs() / floor_mps;
    (1.0 - smooth_step(turning / LOCKED_RIM_SHARE))
        * smooth_step(slide_speed_mps / LOCKED_SLIDE_MIN_MPS)
}

/// How much a tyre adheres at a slip: 1 up to `adhesion_slip`, 0 from `SLIDE_BLEND_SHARE`
/// times it, a smooth step between.
pub(crate) fn adhesion_weight(slip: f64, adhesion_slip: f64) -> f64 {
    if !(adhesion_slip.is_finite() && adhesion_slip > 0.0) {
        return 0.0;
    }
    let from = adhesion_slip;
    let to = adhesion_slip * SLIDE_BLEND_SHARE;
    let t = if slip.is_finite() {
        ((slip.abs() - from) / (to - from)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// How the contact of a wheel moves over what it stands on, for [`GripModel::force`]: in
/// the wheel's own plane, level with the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactSlip {
    /// How fast the contact point moves forward over the ground, metres per second.
    pub forward_mps: f64,
    /// How fast it slides sideways, to the wheel's right (along its axle), metres per second.
    pub side_mps: f64,
    /// How fast the wheel's rim turns over the ground: its spin times its moment arm,
    /// metres per second.
    pub rim_mps: f64,
    /// How fast the contact point moves over the ground in the wheel's plane, metres per
    /// second (forward and sideways together): the rate at which a rolling tyre renews its
    /// contact. A bounce does not renew it: only motion over the ground does.
    pub speed_mps: f64,
}

/// What a tyre gave and read in a substep ([`GripModel::force`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TyreForce {
    /// Its force along the wheel's rolling direction, newtons: positive drives it forward.
    pub longitudinal_n: f64,
    /// Its force along the wheel's axle, positive to the wheel's left, newtons.
    pub lateral_n: f64,
    /// The slip ratio of the moment: the rim's speed less the contact's, over the contact's
    /// speed (never under [`SLIP_SPEED_MIN_MPS`]).
    pub slip_ratio: f64,
    /// The sideways slip of the moment as the tangent of its angle: how fast the contact
    /// slides to the wheel's left over the same speed.
    pub slip_tangent: f64,
    /// How much the tyre adhered in each direction: 1 while the contact sticks, 0 in a slide.
    pub adhesion_longitudinal: f64,
    pub adhesion_lateral: f64,
    /// How much of the friction ellipse the two forces asked for: 1 on it.
    pub asked: f64,
    /// The share of its grip the tyre kept: 1 within the ellipse while it adheres, the
    /// sliding force's share of the peak in a slide, and less when the ellipse scales.
    pub kept: f64,
    /// How much the stored slip of each direction may be: the adhesion limit.
    pub store_limit_longitudinal: f64,
    pub store_limit_lateral: f64,
    /// How the lengthways force grows with the wheel's spin through the slip damping,
    /// newtons per radian per second: what the implicit spin needs.
    pub spin_damping: f64,
}

impl TyreForce {
    /// What a tyre gives that stands on nothing.
    pub(crate) const NOTHING: TyreForce = TyreForce {
        longitudinal_n: 0.0,
        lateral_n: 0.0,
        slip_ratio: 0.0,
        slip_tangent: 0.0,
        adhesion_longitudinal: 0.0,
        adhesion_lateral: 0.0,
        asked: 0.0,
        kept: 1.0,
        store_limit_longitudinal: 0.0,
        store_limit_lateral: 0.0,
        spin_damping: 0.0,
    };
}

impl GripModel {
    /// The same tyre on a surface that leaves it `share` of its grip (1: as it is): its peak
    /// and its slopes, lengthways and sideways, times the share, so the slip at which it
    /// slides is the same and everything it gives scales. A share that is not a positive
    /// number is taken as 1.
    pub fn on_surface(self, share: f64) -> GripModel {
        let share = if share.is_finite() && share > 0.0 {
            share
        } else {
            1.0
        };
        GripModel {
            peak_friction: self.peak_friction * share,
            slip_stiffness: self.slip_stiffness * share,
            cornering_stiffness_n_per_rad: self.cornering_stiffness_n_per_rad * share,
            ..self
        }
    }

    /// The tyre's peak friction at a load: its peak at the reference load, less
    /// `load_sensitivity` for each unit the load is over it (more under it), the departure
    /// clamped at [`LOAD_SENSITIVITY_CLAMP`].
    pub fn friction(&self, load_n: f64) -> f64 {
        if !(self.reference_load_n.is_finite() && self.reference_load_n > 0.0) {
            return 0.0;
        }
        let over = (load_n / self.reference_load_n - 1.0).clamp(-1.0, LOAD_SENSITIVITY_CLAMP);
        (self.peak_friction * (1.0 - self.load_sensitivity * over)).max(0.0)
    }

    /// Its cornering stiffness at a load: greatest at the reference load, less under it and
    /// over it (`vehicle-dynamics-research.md`, *2.2*).
    pub fn cornering_stiffness_n(&self, load_n: f64) -> f64 {
        if !(self.reference_load_n.is_finite() && self.reference_load_n > 0.0) {
            return 0.0;
        }
        self.cornering_stiffness_n_per_rad * (2.0 * (load_n / self.reference_load_n).patan()).psin()
    }

    /// Its lengthways force curve at a load: the peak is the friction times the load, the
    /// slope at zero slip `slip_stiffness` times the load.
    pub fn longitudinal_curve(&self, load_n: f64) -> ForceCurve {
        ForceCurve::new(
            self.friction(load_n) * load_n,
            self.slip_stiffness * load_n,
            self.longitudinal_shape,
            self.longitudinal_curvature,
        )
    }

    /// Its sideways force curve at a load: the same peak, the cornering stiffness.
    pub fn lateral_curve(&self, load_n: f64) -> ForceCurve {
        ForceCurve::new(
            self.friction(load_n) * load_n,
            self.cornering_stiffness_n(load_n),
            self.lateral_shape,
            self.lateral_curvature,
        )
    }

    /// The tyre's slip damping at a contact speed, newtons per metre per second.
    pub(crate) fn slip_damping(speed_mps: f64) -> f64 {
        let fade = 1.0 + speed_mps.max(0.0) / SLIP_DAMPING_FADE_MPS;
        SLIP_DAMPING_N_S_PER_M / (fade * fade)
    }

    /// What the tyre gives at a load of `load_n` newtons on a moment arm of `moment_arm_m`
    /// metres, with the slips it has stored from before (`[lengthways, sideways]`), as its
    /// contact moves like `slip` (the rim's speed in it is the wheel's spin over that arm).
    ///
    /// In adhesion (the slip of the moment within the adhesion limit) the force is the
    /// curve's at the stored slip, damped by the slip velocity: the contact is a spring
    /// that winds up. Past the limit the contact slides, and the force is the curve's at
    /// the slip of the moment. The two forces are then kept on the friction ellipse: if
    /// together they ask for more than the peak in either direction, both shrink onto it.
    pub fn force(
        &self,
        load_n: f64,
        moment_arm_m: f64,
        stored: [f64; 2],
        slip: &ContactSlip,
    ) -> TyreForce {
        self.force_keeping(load_n, moment_arm_m, stored, slip, None, 0.0)
    }

    /// [`Self::force`] where the ground is soft: given `Some(shear_ratio)`, the contact's
    /// length over the soil's shear modulus ([`SOIL_SHEAR_RATIO`]), a contact that slides
    /// shears the soil, and its force in each direction is at least the soil's full strength
    /// times [`shear_share`] of its slip in that direction. There the tyre's curve is cut to
    /// the soil's grip, and a slide does not fall to the share of it the curve leaves a
    /// slide. The force is still none without a slip, and the two directions still share the
    /// ellipse. `None`: the curve's own value, as [`Self::force`].
    ///
    /// And where the handbrake holds the wheel (`handbrake` above 0): a wheel it holds at a
    /// standstill slides as a whole, and its sideways force is the sliding friction along
    /// the way its contact slides ([`locked_share`]): the curve's at full slip, times the
    /// share of the slide that is sideways. A locked wheel that slides lengthways has none
    /// left to hold a turn with, so the tail of the car steps out; one that slides sideways
    /// keeps what it had. The lengthways force is as it was, and a wheel the handbrake does
    /// not hold is step 2's tyre, to the bit.
    pub fn force_keeping(
        &self,
        load_n: f64,
        moment_arm_m: f64,
        stored: [f64; 2],
        slip: &ContactSlip,
        shear_ratio: Option<f64>,
        handbrake: f64,
    ) -> TyreForce {
        let [stored_longitudinal, stored_lateral] = stored;
        let along = self.longitudinal_curve(load_n);
        let across = self.lateral_curve(load_n);
        let floor = if slip.speed_mps.is_finite() {
            slip.speed_mps.max(SLIP_SPEED_MIN_MPS)
        } else {
            SLIP_SPEED_MIN_MPS
        };
        let slip_x = slip.rim_mps - slip.forward_mps;
        let slip_y = -slip.side_mps;
        let ratio = slip_x / floor;
        let tangent = slip_y / floor;
        let limit_x = ADHESION_SLIP_SHARE * along.linear_slip();
        let limit_y = ADHESION_SLIP_SHARE * across.linear_slip();
        let adhere_x = adhesion_weight(ratio, limit_x);
        let adhere_y = adhesion_weight(tangent, limit_y);
        let damping = Self::slip_damping(slip.speed_mps);
        let (peak_x, peak_y) = (along.peak_n, across.peak_n);
        let (slide_x, slide_y) = (along.at(ratio), across.at(tangent));
        // The third: what a slide keeps sideways at full slip, the curve's at a slip of 1.
        let (slide_x, slide_y, sliding_y) = match shear_ratio {
            Some(shear) if shear.is_finite() && shear > 0.0 => {
                let shears = |slip: f64| shear_share(shear * slip.abs());
                (
                    slide_x.signum() * slide_x.abs().max(shears(ratio) * peak_x),
                    slide_y.signum() * slide_y.abs().max(shears(tangent) * peak_y),
                    across.at(1.0).max(shears(1.0) * peak_y),
                )
            }
            _ => (slide_x, slide_y, across.at(1.0)),
        };
        let asked_x = if peak_x > 0.0 {
            adhere_x * (along.at(stored_longitudinal) + damping * slip_x)
                + (1.0 - adhere_x) * slide_x
        } else {
            0.0
        };
        // A wheel the handbrake holds at a standstill slides as a whole: how much, and the
        // share of its slide that is sideways (signed, as `slip_y`).
        let slide_speed = (slip_x * slip_x + slip_y * slip_y).sqrt();
        let locked = if handbrake.is_finite() && handbrake > 0.0 {
            locked_share(slip.rim_mps, floor, slide_speed)
        } else {
            0.0
        };
        let sideways = if locked > 0.0 {
            slip_y / slide_speed
        } else {
            0.0
        };
        let asked_y = if peak_y > 0.0 {
            let wound = adhere_y * (across.at(stored_lateral) + damping * slip_y)
                + (1.0 - adhere_y) * slide_y;
            if locked > 0.0 {
                (1.0 - locked) * wound + locked * sliding_y * sideways
            } else {
                wound
            }
        } else {
            0.0
        };
        let (share_x, share_y) = (
            if peak_x > 0.0 { asked_x / peak_x } else { 0.0 },
            if peak_y > 0.0 { asked_y / peak_y } else { 0.0 },
        );
        let asked = (share_x * share_x + share_y * share_y).sqrt();
        let scale = if asked > 1.0 { 1.0 / asked } else { 1.0 };
        // How much of the ask each direction carries, and how much of its peak each keeps.
        let (weight_x, weight_y) = if asked > 0.0 {
            (
                share_x * share_x / (asked * asked),
                share_y * share_y / (asked * asked),
            )
        } else {
            (0.0, 0.0)
        };
        let keeps_x = adhere_x + (1.0 - adhere_x) * slide_x.abs() / peak_x.max(f64::MIN_POSITIVE);
        let keeps_y = adhere_y + (1.0 - adhere_y) * slide_y.abs() / peak_y.max(f64::MIN_POSITIVE);
        let keeps_y = if locked > 0.0 {
            (1.0 - locked) * keeps_y + locked * sliding_y.abs() / peak_y.max(f64::MIN_POSITIVE)
        } else {
            keeps_y
        };
        let kept = if asked == 0.0 || (scale == 1.0 && adhere_x == 1.0 && adhere_y == 1.0) {
            1.0
        } else if asked > 0.0 {
            scale * (weight_x * keeps_x + weight_y * keeps_y)
        } else {
            1.0
        };
        TyreForce {
            longitudinal_n: asked_x * scale,
            lateral_n: -asked_y * scale,
            slip_ratio: ratio,
            slip_tangent: tangent,
            adhesion_longitudinal: adhere_x,
            adhesion_lateral: adhere_y * (1.0 - locked),
            asked,
            kept,
            store_limit_longitudinal: if along.peak_n > 0.0 { limit_x } else { 0.0 },
            store_limit_lateral: if across.peak_n > 0.0 { limit_y } else { 0.0 },
            spin_damping: scale * adhere_x * damping * moment_arm_m,
        }
    }
}

/// What turns a wheel's spin in a substep, for [`spin_after`]: the engine's torque, the
/// tyre's lengthways force on the wheel's moment arm, the brake's torque and the tyre's slip
/// damping, each as [`TyreForce`] and [`TyreAsk`] give them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turning {
    pub drive_torque_nm: f64,
    pub force_n: f64,
    pub arm_m: f64,
    pub brake_torque_nm: f64,
    /// What the force grows by for each radian per second of spin: `spin_damping` of
    /// [`TyreForce`].
    pub spin_damping: f64,
}

/// A wheel's spin after a substep `h` with the inertia of its wheel, under `turning`: the
/// tyre's slip damping is taken at the end of the substep, which is stable at any speed; the
/// brake stops the spin, never reverses it; and the rim never turns faster than
/// [`RIM_SPEED_MAX_MPS`] over the ground.
pub fn spin_after(spin_rad_s: f64, h: f64, inertia_kg_m2: f64, turning: &Turning) -> f64 {
    let Turning {
        drive_torque_nm,
        force_n,
        arm_m,
        brake_torque_nm,
        spin_damping,
    } = *turning;
    if !(h.is_finite() && h > 0.0 && inertia_kg_m2.is_finite() && inertia_kg_m2 > 0.0) {
        return 0.0;
    }
    let g = h * arm_m * spin_damping / inertia_kg_m2;
    let free =
        spin_rad_s + h * (drive_torque_nm - arm_m * force_n) / (inertia_kg_m2 * (1.0 + g.max(0.0)));
    let cap = brake_torque_nm.abs() * h / inertia_kg_m2;
    let held = free - free.clamp(-cap, cap);
    if arm_m > 0.0 {
        (held * arm_m).clamp(-RIM_SPEED_MAX_MPS, RIM_SPEED_MAX_MPS) / arm_m
    } else {
        0.0
    }
}

/// The slip a tyre has stored after a substep `h`: in adhesion the contact winds up with
/// the slip velocity `slip_velocity` over the relaxation length `relaxation_m` and relaxes
/// as it rolls, exactly: the stored slip times `exp(-speed h / relaxation)`, plus what the
/// velocity added over the same time, `h / relaxation` of it at a standstill. Stored no
/// further than the adhesion limit: past it the contact slides, and the force is the
/// moment's.
pub fn stored_slip(
    stored: f64,
    slip_velocity: f64,
    speed_mps: f64,
    relaxation_m: f64,
    h: f64,
    limit: f64,
) -> f64 {
    if !(relaxation_m.is_finite() && relaxation_m > 0.0 && h.is_finite() && h > 0.0) {
        return 0.0;
    }
    let speed = if speed_mps.is_finite() {
        speed_mps.max(0.0)
    } else {
        0.0
    };
    let a = speed * h / relaxation_m;
    // `(1 - exp(-a)) / a`, whose limit at zero is 1, by its series where the difference
    // would be lost.
    let per_a = if a < 1.0e-4 {
        1.0 - a * (0.5 - a * (1.0 / 6.0 - a / 24.0))
    } else {
        -(-a).pexp_m1() / a
    };
    let decay = (-a).pexp();
    let ratio = h * per_a;
    let velocity = if slip_velocity.abs() < SLIP_VELOCITY_STILL_MPS {
        0.0
    } else {
        slip_velocity
    };
    let next = stored * decay + ratio * velocity / relaxation_m;
    if next.is_finite() {
        next.clamp(-limit.max(0.0), limit.max(0.0))
    } else {
        0.0
    }
}

/// How much fresh ground a wheel that comes into a cell has to roll over before its rut there
/// is paid for, metres: the cell's length, less the share of its depth that was sunk already;
/// nothing where the rut is as deep as the wheel would sink anyway.
pub fn fresh_ground_m(entry_m: f64, depth_m: f64) -> f64 {
    if !(entry_m.is_finite() && depth_m.is_finite()) || depth_m <= 0.0 {
        return 0.0;
    }
    let sunk = if entry_m <= 0.0 {
        0.0
    } else {
        (entry_m / depth_m).clamp(0.0, 1.0)
    };
    RUT_CELL_M * (1.0 - sunk)
}

/// The pneumatic trail of a tyre as a share of its wheel's radius when its wheel gives
/// none: how far behind the centre of its contact the sideways force acts while the tyre
/// hardly slides, the eighth (2.8 cm on the default wheel: the size is an estimate of this
/// repository, of the order public references give a road tyre). The trail is greatest at no
/// slip and shrinks to nothing at the slip where the sideways force peaks, where the contact
/// slides as a whole (Milliken & Milliken 1995, ch. 2, *Aligning torque and pneumatic
/// trail*).
pub const PNEUMATIC_TRAIL_SHARE: f64 = TYRE_PNEUMATIC_TRAIL_SHARE;
/// Below this share of its contact's speed a wheel's rim is taken to stand still, as the
/// handbrake holds it: a wheel turning at a quarter of the speed its contact moves slides
/// as a locked one begins to, and one at nothing slides as a locked one does.
pub const LOCKED_RIM_SHARE: f64 = 0.25;
/// How fast a locked wheel's contact must slide over the ground, metres per second, before
/// it is a slide: at a standstill and under a slow creep a tyre holds as a spring does (a
/// car parked on a slope with its handbrake on does not slide sideways).
pub const LOCKED_SLIDE_MIN_MPS: f64 = 0.5;
/// Under this, metres per second, a locked wheel's contact is not sliding at all and its
/// share of the slide is exactly nothing: a tenth of a millimetre a second is the jitter of a
/// car that stands. A smooth step would leave a share of a millionth of a billionth there,
/// and with it a force that differs from the spring's in the last bit, every tick: enough
/// for a car that holds on its handbrake to the bit to drift.
pub const LOCKED_SLIDE_STILL_MPS: f64 = 1.0e-4;
/// How slowly a body must go, metres per second, for where it stands to be where its held
/// tyres left it ([`Place`]): what a body at rest may creep, which the round-off of a tick
/// must not wind into its tyres.
pub const PLACE_STILL_MPS: f64 = 3.0e-6;
/// How much of what a held tyre can store, a share of its adhesion limit in both directions
/// together, it stores and keeps: up to here the rubber of a wheel its brake holds sticks to
/// the ground it stands on, and however it rocks there it comes back to its place. At nine
/// tenths of the limit the tyre gives all but a few percent of its peak
/// ([`ADHESION_SLIP_SHARE`]). From here to the limit the contact comes to slide
/// ([`held_renewal`]).
pub const HELD_STICKS_SHARE: f64 = 0.9;

/// How much a wheel's brake holds it in its place, 0 to 1: 1 for a rim and a contact that
/// stand still. It passes to nothing by a smooth step as the rim comes to turn at
/// [`LOCKED_RIM_SHARE`] of its contact's speed, and by another as the contact comes to slide
/// at [`LOCKED_SLIDE_MIN_MPS`], the step by which a locked wheel's slide sets in
/// ([`locked_share`]). It is nothing, exactly, for a wheel nothing brakes and for a vehicle
/// that brakes at speed, whose tyres are stepped as those of one that rolls.
fn held_share(brake_torque_nm: f64, slip: &ContactSlip) -> f64 {
    if !(brake_torque_nm.is_finite()
        && brake_torque_nm > 0.0
        && slip.rim_mps.is_finite()
        && slip.speed_mps.is_finite())
    {
        return 0.0;
    }
    let stands = 1.0 - smooth_step(slip.speed_mps / LOCKED_SLIDE_MIN_MPS);
    if slip.rim_mps == 0.0 {
        return stands;
    }
    if slip.speed_mps <= 0.0 {
        return 0.0;
    }
    stands * (1.0 - smooth_step(slip.rim_mps.abs() / (LOCKED_RIM_SHARE * slip.speed_mps)))
}

/// How much of its contact's motion renews the contact of a tyre whose brake holds it by
/// `held` ([`held_share`]), 0 to 1, with the slip it has stored as a share of its adhesion
/// limit in each direction. A tyre that rolls lays fresh rubber on fresh ground, all of it;
/// one that is held stands on the rubber it stood on and renews nothing while it sticks, up
/// to [`HELD_STICKS_SHARE`] of what it can store, and all of it once it slides. The
/// elasto-plastic friction of the literature, whose bristles do not drift under a load that
/// shakes (Dupont, Hayward, Armstrong & Altpeter 2002, *Single state elastoplastic friction
/// models*); a slip that relaxed with every motion walked down a slope as the vehicle rocked.
fn held_renewal(held: f64, stored_shares: [f64; 2]) -> f64 {
    let [x, y] = stored_shares;
    let wound = (x * x + y * y).sqrt();
    let sticks = 1.0 - smooth_step((wound - HELD_STICKS_SHARE) / (1.0 - HELD_STICKS_SHARE));
    1.0 - held * sticks
}

/// A stored slip as a share of the most the tyre stores: all of it for a tyre that stores
/// nothing.
fn stored_share(stored: f64, limit: f64) -> f64 {
    if limit.is_finite() && limit > 0.0 && stored.is_finite() {
        (stored / limit).abs().min(1.0)
    } else {
        1.0
    }
}

/// What a held tyre's contact answers the copy's motion with in a substep, in one direction
/// along the ground ([`hold_back`]).
#[derive(Clone, Copy, Debug)]
struct Grips {
    /// Where it grips, from the copy's centre of mass, and the direction, of length 1.
    arm: V3,
    along: V3,
    /// How fast the contact moves that way over the ground at the start of the substep, and
    /// how fast the ground itself does, metres per second.
    speed_mps: f64,
    ground_mps: f64,
    /// Its damping, newtons per metre per second, which its force already has at that speed.
    damping: f64,
    /// Its spring, newtons per metre of the contact's way.
    spring: f64,
}

/// What the held tyres `grips` give besides the force they had at the start of a substep of
/// `h` seconds, so that their springs and dampers are those of its end: the force and the
/// torque on the copy, which goes at `v` and `w` and would go at `v_free` and `w_free` after
/// the substep without it. The backward step of a linear spring and damper on one body, six
/// equations in one go, whatever holds it at how many wheels: a stiff tyre under a heavy
/// machine, stepped from the start of each substep, was given more than it lost and rocked
/// for ever. Nothing where the equations have no answer.
fn hold_back(
    grips: &[Grips],
    weighs: Option<[[f64; 6]; 6]>,
    [v_free, w_free]: [V3; 2],
    h: f64,
) -> (V3, V3) {
    let nothing = (V3::default(), V3::default());
    let Some(weighs) = weighs.filter(|_| !grips.is_empty()) else {
        return nothing;
    };
    // The rows of `(M + h J' D J) x = -h J' g`, with `x` how the substep's end changes, `D`
    // the damping and what the spring winds in the substep, and `g` what the free motion
    // would have changed of the forces.
    let mut rows = [[0.0; 7]; 6];
    for (row, weighs) in rows.iter_mut().zip(weighs) {
        for (slot, weighs) in row.iter_mut().zip(weighs) {
            *slot = weighs;
        }
    }
    let of = |grip: &Grips| {
        let [x, y, z] = grip.along;
        let [a, b, c] = cross(grip.arm, grip.along);
        [x, y, z, a, b, c]
    };
    let at =
        |grip: &Grips, v: V3, w: V3| dot(add(v, cross(w, grip.arm)), grip.along) - grip.ground_mps;
    for grip in grips {
        let way = of(grip);
        let end = grip.damping + h * grip.spring;
        let free = at(grip, v_free, w_free);
        let missed = grip.damping * (free - grip.speed_mps) + h * grip.spring * free;
        for (row, a) in rows.iter_mut().zip(way) {
            for (slot, b) in row.iter_mut().zip(way) {
                *slot += h * end * a * b;
            }
            if let Some(slot) = row.last_mut() {
                *slot -= h * missed * a;
            }
        }
    }
    let Some([x, y, z, a, b, c]) = solved(rows) else {
        return nothing;
    };
    let (v_end, w_end) = (add(v_free, [x, y, z]), add(w_free, [a, b, c]));
    let (mut force, mut torque) = nothing;
    for grip in grips {
        let end = at(grip, v_end, w_end);
        let gives = -(grip.damping * (end - grip.speed_mps) + h * grip.spring * end);
        let gives = scale(grip.along, gives);
        add_to(&mut force, gives);
        add_to(&mut torque, cross(grip.arm, gives));
    }
    if force.iter().chain(&torque).all(|c| c.is_finite()) {
        (force, torque)
    } else {
        nothing
    }
}

/// Six equations solved by elimination, each row its six factors and its right side: the
/// matrix is a mass with springs on it, positive definite, so no row needs to be exchanged.
/// `None` for one that is not.
fn solved(mut rows: [[f64; 7]; 6]) -> Option<[f64; 6]> {
    for k in 0..6 {
        let pivot = *rows.get(k)?;
        let on = *pivot.get(k)?;
        if !(on.is_finite() && on > 0.0) {
            return None;
        }
        for row in rows.iter_mut().skip(k + 1) {
            let share = row.get(k)? / on;
            for (slot, above) in row.iter_mut().zip(pivot).skip(k) {
                *slot -= share * above;
            }
        }
    }
    let mut out = [0.0; 6];
    for k in (0..6).rev() {
        let row = rows.get(k)?;
        let known: f64 = row
            .iter()
            .zip(out)
            .skip(k + 1)
            .map(|(factor, value)| factor * value)
            .sum();
        *out.get_mut(k)? = (row.last()? - known) / row.get(k)?;
    }
    Some(out)
}

/// How fast a wheel follows the sinkage the ground answers with at most, metres per second: a
/// wheel dropped on mud does not step down by its whole rut at once, and a wheel that comes
/// out of a rut climbs at the same pace (`vehicle-dynamics-research.md`, *4.6*). How much of
/// the distance it closes in a tick is [`SoftPlan::follow`], which keeps the loop of the
/// ground's answer and the spring that asks for it at rest.
pub const SINKAGE_RATE_M_PER_S: f64 = 1.0;
/// How fast the load the soft ground answers at may follow the load the tyre gives it,
/// newtons per second: 12 kN/s, 200 N in a tick. It is the elastic load (the spring, the bump
/// stop, the anti-roll bar) that packs the ground, and it follows at that rate and no faster,
/// so that a car settling on its springs at spawn, or a bump stop struck for a tick, digs no
/// deeper than it stands: Bekker's relation is for a load that stays, not for a spike
/// (`vehicle-dynamics-research.md`, *4.6*).
pub const SOFT_LOAD_RATE_N_PER_S: f64 = 12_000.0;

/// Where a wheel stands in soft ground, for a step: what the ground is made of, the cell of
/// the deformation layer its contact is over, and how deep that cell is sunk already. The
/// adapter hands it over with the plane ([`crate::physics`]).
///
/// Over loose soil of the document (`docs/design/soil.md`, *Loose soil under a wheel*) the
/// wheel stands in two grounds at once: `ground` is the loose soil's softness, `own` the
/// surface's own under it (`None`: firm ground), and [`Self::loose`] says how much of the
/// ground under the wheel the loose soil is and how deep it lies. Without `loose`, `ground`
/// is all there is, as before loose soil was modelled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftStand {
    /// The ground's constants: the surface's own softness, or the loose soil's.
    pub ground: SoftGround,
    /// The cell of the layer under the wheel's contact, as `[ix, iz]`.
    pub cell: [i64; 2],
    /// How deep the ground is sank in that cell, metres: 0 where no wheel went.
    pub depth_m: f64,
    /// The loose soil under the wheel; `None` where the surface alone is what it stands in.
    pub loose: Option<LooseStand>,
    /// The surface's own softness under loose soil; `None` for firm ground, and where no
    /// loose soil lies.
    pub own: Option<SoftGround>,
}

/// The loose soil a wheel stands over ([`SoftStand::loose`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LooseStand {
    /// How deep it lies in all, metres: what wheels compacted with it; the most a wheel sinks
    /// into it.
    pub depth_m: f64,
    /// How much of the ground under the wheel it is, 0 to 1
    /// (`gamecraft_world::loose_share`: all where it lies deep, fading to nothing at a
    /// rut's depth, so that the edge of a heap does not jerk). Taken of the loose soil no
    /// wheel compacted yet, ruts not written in the document included
    /// (`docs/design/soil.md`, *Compaction by wheels*): a compacted track reads as firmer.
    /// It is what the wheel found when it came onto the cell of the ground it is over, and
    /// it keeps it while it stays there: what it packs under itself is its own sinking (a
    /// wheel that stands on loose soil sinks to its rut's depth and not less the moment that
    /// is written), and the wheel that comes after finds the soil firmed.
    pub share: f64,
}

impl SoftStand {
    /// A stand in one ground: what the wheel sinks into is all there is under it.
    pub fn in_ground(ground: SoftGround, cell: [i64; 2], depth_m: f64) -> SoftStand {
        SoftStand {
            ground,
            cell,
            depth_m,
            loose: None,
            own: None,
        }
    }

    /// How fast a rut in what the wheel stands in springs back, metres per second: the
    /// surface's own and the loose soil's by the loose soil's share.
    pub fn recovery_mps(&self) -> f64 {
        match (self.loose, self.own) {
            (Some(loose), Some(own)) => own.mix(self.ground, loose.share).recovery_mps,
            _ => self.ground.recovery_mps,
        }
    }
}

/// How deep a wheel sinks into soft ground ([`sinkage`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sinkage {
    /// The sinkage, metres.
    pub depth_m: f64,
    /// The pressure the wheel puts on the ground, pascals.
    pub pressure_pa: f64,
    /// The tyre flattens and the ground carries its inflation pressure; `false` when it
    /// stays round and the ground carries what its rut answers.
    pub flat: bool,
}

impl Sinkage {
    /// No sinkage: no load, or numbers the relation makes nothing of.
    pub const NONE: Sinkage = Sinkage {
        depth_m: 0.0,
        pressure_pa: 0.0,
        flat: false,
    };
}

/// The pressure of a tyre's carcass as the tyre model of step 1 has it, pascals on the
/// patch: its stiffness at zero pressure over the pressure term's factor, per the load and
/// the diameter it is loaded with (`vehicle-dynamics-research.md`, *1.1*). Nothing without a
/// load.
pub fn carcass_pressure_pa(load_n: f64, diameter_m: f64) -> f64 {
    let under = (load_n * diameter_m).sqrt();
    if !(under.is_finite() && under > 0.0) {
        return 0.0;
    }
    TYRE_CARCASS_N_PER_M / (TYRE_PRESSURE_FACTOR * under)
}

/// How deep a wheel sinks into soft ground, in closed form (Bekker 1956, 1969; Wong 2008,
/// ch. 1 and 2; `vehicle-dynamics-research.md`, *4.3*): a tyre of width `width_m` on a
/// wheel of diameter `diameter_m` under a load of `load_n` newtons, inflated to
/// `inflation_pa` with a carcass pressure of `carcass_pa`, on ground of modulus `modulus_pa`
/// (`k_c / b + k_phi`) and exponent `n`.
///
/// A wheel that stays round sinks `z_r = (3 W / (b (3 - n) k' sqrt(D)))^(2 / (2 n + 1))`,
/// and the pressure at the bottom of its rut is `k' z_r^n`. A tyre flattens when it is
/// softer than that, `p_i + p_c < p_gcr`: the ground then carries `p_i + p_c` and sinks
/// `((p_i + p_c) / k')^(1 / n)`. So the pressure lowers the sinkage only where the tyre is
/// the softer of the two: a car tyre on any ground it sinks visibly into stays round, and a
/// lower pressure reaches on firm but yielding ground, or under a heavier vehicle. Numbers
/// the relation makes nothing of (no load, a width or modulus that is nothing) sink nothing.
#[allow(clippy::too_many_arguments)]
pub fn sinkage(
    load_n: f64,
    width_m: f64,
    diameter_m: f64,
    inflation_pa: f64,
    carcass_pa: f64,
    modulus_pa: f64,
    n: f64,
) -> Sinkage {
    if !(load_n.is_finite()
        && load_n > 0.0
        && width_m.is_finite()
        && width_m > 0.0
        && diameter_m.is_finite()
        && diameter_m > 0.0
        && modulus_pa.is_finite()
        && modulus_pa > 0.0
        && n.is_finite()
        && n > 0.0
        && n < 3.0
        && inflation_pa.is_finite()
        && inflation_pa >= 0.0
        && carcass_pa.is_finite()
        && carcass_pa >= 0.0)
    {
        return Sinkage::NONE;
    }
    let over = 3.0 * load_n / (width_m * (3.0 - n) * diameter_m.sqrt());
    let round = (over / modulus_pa).ppowf(2.0 / (2.0 * n + 1.0));
    let round_pressure = modulus_pa * round.ppowf(n);
    let pressure = inflation_pa + carcass_pa;
    let found = if pressure >= round_pressure {
        Sinkage {
            depth_m: round,
            pressure_pa: round_pressure,
            flat: false,
        }
    } else {
        Sinkage {
            depth_m: (pressure / modulus_pa).ppowf(1.0 / n),
            pressure_pa: pressure,
            flat: true,
        }
    };
    if found.depth_m.is_finite() && found.pressure_pa.is_finite() {
        found
    } else {
        Sinkage::NONE
    }
}

/// The resistance of the rut a wheel compacts, in newtons: the work its sinkage does on each
/// metre of ground it rolls over, `b k' z^(n + 1) / (n + 1)` for a wheel that stays round and
/// `b p z` for one that flattens, less what the ground had already sank when the wheel came
/// into its cell (`entry_m`). Only new depth is paid for: the second wheel in a rut, and a
/// wheel falling into a deeper one, compact nothing.
#[allow(clippy::too_many_arguments)]
pub fn compaction_n(
    depth_m: f64,
    entry_m: f64,
    width_m: f64,
    modulus_pa: f64,
    n: f64,
    pressure_pa: f64,
    flat: bool,
) -> f64 {
    if !(depth_m.is_finite() && entry_m.is_finite() && width_m.is_finite() && n.is_finite()) {
        return 0.0;
    }
    let (z, e) = (depth_m.max(0.0), entry_m.max(0.0));
    if !(width_m > 0.0 && n > 0.0) || z <= e {
        return 0.0;
    }
    let work = |depth: f64| {
        if flat {
            width_m * pressure_pa.max(0.0) * depth
        } else {
            width_m * modulus_pa.max(0.0) * depth.ppowf(n + 1.0) / (n + 1.0)
        }
    };
    (work(z) - work(e)).max(0.0)
}

/// What the soil leaves of a tyre's grip on soft ground, as a friction: the shear strength
/// of Mohr-Coulomb, `c + p tan(phi)`, over the pressure `p` the wheel puts on it
/// (`vehicle-dynamics-research.md`, *4.3*). `None` without a pressure to shear with.
pub fn soil_friction(ground: SoftGround, pressure_pa: f64) -> Option<f64> {
    if !(pressure_pa.is_finite() && pressure_pa > 0.0) {
        return None;
    }
    let found = ground.cohesion_pa / pressure_pa + deg_to_rad(ground.friction_angle_deg).ptan();
    (found.is_finite() && found >= 0.0).then_some(found)
}

/// What a wheel does in soft ground over a tick, worked out once from the load its tyre gave
/// the ground at the last.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SoftPlan {
    /// The depth it stands in: the ground's answer to its load, or the rut it came into,
    /// whichever is deeper, before what its slip digs.
    depth_m: f64,
    pressure_pa: f64,
    flat: bool,
    modulus_pa: f64,
    n: f64,
    /// The rut's depth when the wheel came into its cell.
    entry_m: f64,
    slip_sinkage_m: f64,
    /// What the soil leaves of the tyre's grip, as a share of its peak at that load, when
    /// that is less than what the surface leaves.
    share_cap: Option<f64>,
    soil_friction: Option<f64>,
    /// Whether the soil, and not the rubber, gives way when the contact slides: its thrust
    /// then grows with the slip to its full strength ([`shear_share`]), whatever the tyre's
    /// curve leaves a slide.
    soil_gives: bool,
    /// The share of its error the sinkage may close in a tick ([`SOFT_FOLLOW_GAIN`] over the
    /// loop's gain, at most all of it).
    follow: f64,
    /// The share of the loose soil in the ground under the wheel
    /// ([`LooseStand::share`]); 1 where the wheel stands in one ground.
    share: f64,
    /// The surface's own softness under loose soil, for the rut it compacts: its modulus, its
    /// exponent, the pressure the wheel puts on it and whether the tyre flattens on it; `None`
    /// over firm ground, and where the wheel stands in one ground.
    own_work: Option<(f64, f64, f64, bool)>,
}

/// How much of the distance between its sinkage and the ground's answer a wheel closes in a
/// tick at most, over the gain of the loop it is in: the sinkage the ground answers a load
/// with, per newton, times the stiffness with which the strut (and its tyre) answers that
/// sinkage with a load. A loop stepped once a tick is at rest when it closes less than all of
/// its error a tick, and settles without swinging for half. On the engine's mud the gain is a
/// third: the wheel closes all of its error; in ground as weak as the engine's deep mud it is
/// three, and on a bump stop seventy, and there the wheel creeps into its rut.
pub const SOFT_FOLLOW_GAIN: f64 = 0.5;

/// The stiffness a wheel's contact answers a change of its sinkage with, newtons per metre:
/// the strut's where its spring stands (its stop's where it is in it) with its bar's, and in
/// series with its tyre's where it touches.
fn contact_stiffness(wheel: &WheelModel, compression_m: f64, touching: bool) -> f64 {
    let strut = &wheel.strut;
    let edge = strut.travel_m - strut.bump_stop_m;
    let tangent = if compression_m.is_finite() && compression_m.abs() > edge {
        let e = compression_m.abs() - edge;
        strut.spring_n_per_m * (1.0 + STOP_RATIO * e / strut.bump_stop_m)
    } else {
        strut.spring_n_per_m
    };
    let k = tangent + wheel.bar.map_or(0.0, |(_, k)| k);
    match wheel.tyre.as_ref() {
        Some(tyre) if touching && tyre.stiffness_n_per_m > 0.0 && k > 0.0 => {
            k * tyre.stiffness_n_per_m / (k + tyre.stiffness_n_per_m)
        }
        _ => k,
    }
}

/// How long a tyre's contact is over the soil's shear displacement modulus `K`
/// (`vehicle-dynamics-research.md`, *4.3*): 15. `K` is 0.6 cm on compacted clay and 2.5 cm on
/// loose sand (Wong 2008, ch. 2), and a car tyre's contact 10 to 30 cm, so the shear
/// displacement `j` along the patch runs to 6 to 50 `K` at full slip.
pub const SOIL_SHEAR_RATIO: f64 = 15.0;

/// The share of the soil's full shear strength a contact has developed at a slip
/// displacement of `x` shear moduli along its length (Janosi and Hanamoto 1961; Wong 2008,
/// ch. 4): `1 - (1 - exp(-x)) / x`, which is `x / 2` for no displacement at all. Nothing
/// for a number that is not a positive one.
pub fn shear_share(x: f64) -> f64 {
    if !(x.is_finite()) || x <= 0.0 {
        0.0
    } else if x < 1.0e-3 {
        x * (0.5 - x / 6.0)
    } else {
        1.0 - (1.0 - (-x).pexp()) / x
    }
}

/// What is asked of a wheel's tyre over a tick, for [`VehicleModel::step`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TyreAsk {
    /// The wheel's steering angle, radians: positive to the left.
    pub steer: f64,
    /// The engine's force at the wheel's contact, newtons along its rolling direction,
    /// given as the torque that makes it; 0 without.
    pub drive_force_n: f64,
    /// The most the brake holds the wheel back with, newtons at its contact; 0 without.
    pub brake_force_n: f64,
    /// The torque the brakes put on the wheel about its axle, newton-metres, when the
    /// component has a `brakes` block; 0 without, as the brake is `brake_force_n` then.
    pub brake_torque_nm: f64,
    /// The handbrake's share on this wheel, 0 to 1: the `handbrake` of the input on a wheel
    /// the handbrake holds (its torque or its force is in `brake_torque_nm` and
    /// `brake_force_n`), 0 on any other. A wheel it holds at a standstill slides as a whole
    /// ([`LOCKED_RIM_SHARE`]).
    pub handbrake: f64,
    /// The body the wheel stands on, when it moves: the grip is relative to it.
    pub on: Option<Chassis>,
    /// The share of its grip the surface under the wheel leaves the tyre, rain included: 1
    /// on dry asphalt, 0.6 on gravel, 0.1 on ice. Set by the adapter from the world's
    /// `surfaces` each tick ([`GripModel::on_surface`]).
    pub grip_friction: f64,
    /// The soft ground under the wheel and the rut it finds there ([`SoftStand`]), set by the
    /// adapter each tick from the surface and the deformation layer; `None` on firm ground
    /// and in the air.
    pub soft: Option<SoftStand>,
}

impl TyreAsk {
    /// Nothing asked, straight, on a dry road.
    pub const FREE: TyreAsk = TyreAsk {
        steer: 0.0,
        drive_force_n: 0.0,
        brake_force_n: 0.0,
        brake_torque_nm: 0.0,
        handbrake: 0.0,
        on: None,
        grip_friction: 1.0,
        soft: None,
    };
}

/// The wheel's axle in the world as the chassis is turned `q` and the wheel steered by
/// `steer` radians about the body's up: the body's +x, turned to the left by the steering.
fn steered_axle(q: [f64; 4], steer: f64) -> V3 {
    let turned = from_axis_angle(rotate(q, UP), steer).map_or(q, |turn| quat_mul(turn, q));
    rotate(turned, RIGHT)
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
            // The grip of step 2: any wheel's, each number in its range or its default.
            let given = |field: &str,
                         value: Option<f64>,
                         default: f64,
                         range: (f64, f64),
                         unit: &str|
             -> Result<f64, ModelError> {
                match value {
                    Some(v) if v.is_finite() && v >= range.0 && v <= range.1 => Ok(v),
                    Some(v) => Err(bad(
                        at(field),
                        v,
                        format!("a finite number from {} to {}{unit}", range.0, range.1),
                    )),
                    None => Ok(default),
                }
            };
            let peak_friction = given(
                "peak_friction",
                wheel.peak_friction,
                TYRE_PEAK_FRICTION_DEFAULT,
                (TYRE_PEAK_FRICTION_MIN, TYRE_PEAK_FRICTION_MAX),
                "",
            )?;
            let load_sensitivity = given(
                "load_sensitivity",
                wheel.load_sensitivity,
                TYRE_LOAD_SENSITIVITY_DEFAULT,
                (0.0, TYRE_LOAD_SENSITIVITY_MAX),
                "",
            )?;
            let reference_load_n = given(
                "reference_load_n",
                wheel.reference_load_n,
                TYRE_REFERENCE_LOAD_DEFAULT_N,
                (TYRE_REFERENCE_LOAD_MIN_N, TYRE_REFERENCE_LOAD_MAX_N),
                " newtons",
            )?;
            let cornering = given(
                "cornering_stiffness_n_per_rad",
                wheel.cornering_stiffness_n_per_rad,
                TYRE_CORNERING_STIFFNESS_DEFAULT_N_PER_RAD,
                (
                    TYRE_CORNERING_STIFFNESS_MIN_N_PER_RAD,
                    TYRE_CORNERING_STIFFNESS_MAX_N_PER_RAD,
                ),
                " newtons per radian",
            )?;
            let slip_stiffness = given(
                "slip_stiffness",
                wheel.slip_stiffness,
                TYRE_SLIP_STIFFNESS_DEFAULT,
                (TYRE_SLIP_STIFFNESS_MIN, TYRE_SLIP_STIFFNESS_MAX),
                "",
            )?;
            let relaxation = given(
                "relaxation_length_m",
                wheel.relaxation_length_m,
                TYRE_RELAXATION_LENGTH_DEFAULT_M,
                (TYRE_RELAXATION_LENGTH_MIN_M, TYRE_RELAXATION_LENGTH_MAX_M),
                " metres",
            )?;
            let shape = |field: &str, value: Option<f64>, default: f64| {
                given(field, value, default, (TYRE_SHAPE_MIN, TYRE_SHAPE_MAX), "")
            };
            let curvature = |field: &str, value: Option<f64>| {
                given(
                    field,
                    value,
                    TYRE_CURVATURE_DEFAULT,
                    (TYRE_CURVATURE_MIN, TYRE_CURVATURE_MAX),
                    "",
                )
            };
            let lateral_shape = shape(
                "lateral_shape",
                wheel.lateral_shape,
                TYRE_LATERAL_SHAPE_DEFAULT,
            )?;
            let lateral_curvature = curvature("lateral_curvature", wheel.lateral_curvature)?;
            let longitudinal_shape = shape(
                "longitudinal_shape",
                wheel.longitudinal_shape,
                TYRE_LONGITUDINAL_SHAPE_DEFAULT,
            )?;
            let longitudinal_curvature =
                curvature("longitudinal_curvature", wheel.longitudinal_curvature)?;
            // The pneumatic trail: given, else the share of the radius (step 8).
            let pneumatic_trail_m = given(
                "pneumatic_trail_m",
                wheel.pneumatic_trail_m,
                (PNEUMATIC_TRAIL_SHARE * wheel.radius).max(0.0),
                (TYRE_PNEUMATIC_TRAIL_MIN_M, TYRE_PNEUMATIC_TRAIL_MAX_M),
                " metres",
            )?;
            // A wheel's inertia: most of it is far from the axle; a tyre-less wheel has no
            // mass of its own, and turns like the default one.
            let spinning_kg = if mass_kg > 0.0 {
                mass_kg
            } else {
                WHEEL_MASS_DEFAULT_KG
            };
            let grip = GripModel {
                peak_friction,
                load_sensitivity,
                reference_load_n,
                cornering_stiffness_n_per_rad: cornering,
                slip_stiffness,
                relaxation_length_m: relaxation,
                lateral_shape,
                lateral_curvature,
                longitudinal_shape,
                longitudinal_curvature,
                inertia_kg_m2: WHEEL_INERTIA_SHARE * spinning_kg * wheel.radius * wheel.radius,
                pneumatic_trail_m,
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
                grip,
                drive: wheel.drive,
                steer: wheel.steer,
                band: None,
                spring_given,
                damper_given,
            });
        }
        // The bands bind their road wheels: a wheel is on one band, and steers for no one,
        // since a tracked vehicle steers by its bands.
        let mut bands: Vec<BandModel> = Vec::new();
        if let Some(tracks) = &spec.tracks {
            let mut band_of: Vec<Option<usize>> = vec![None; wheels.len()];
            for (name, band) in [("left", &tracks.left), ("right", &tracks.right)] {
                let model = BandModel::resolve(band, name, &spec.wheels)?;
                for &station in &model.stations {
                    match band_of.get(station).copied().flatten() {
                        Some(other) => {
                            return Err(ModelError::Bad(format!(
                                "tracks.{name} names wheel {station}, a road wheel of \
                                 tracks.{} already: a wheel is on one band only",
                                bands.get(other).map_or("left", |band| band.name)
                            )));
                        }
                        None => {
                            if let Some(slot) = band_of.get_mut(station) {
                                *slot = Some(bands.len());
                            }
                        }
                    }
                }
                bands.push(model);
            }
            for (index, wheel) in wheels.iter_mut().enumerate() {
                wheel.band = band_of.get(index).copied().flatten();
                if wheel.band.is_some() {
                    wheel.steer = false;
                }
            }
        }
        // A tracked vehicle's axles are its bands: each is one locked axle over all its road
        // wheels, whatever axles the document's `drivetrain` block names, and the transfer
        // case shares the engine between the two as it is given.
        let drivetrain = match (&spec.drivetrain, spec.tracks.as_ref()) {
            (Some(drivetrain), Some(tracks)) => Some(DrivetrainModel::resolve(
                &DrivetrainSpec {
                    given: drivetrain.given.clone(),
                    axles: [(&tracks.left, "left"), (&tracks.right, "right")]
                        .into_iter()
                        .map(|(band, _)| gamecraft_world::Axle {
                            wheels: band.wheels.clone(),
                            differential: gamecraft_world::Differential {
                                kind: gamecraft_world::DifferentialKind::Locked,
                                ..gamecraft_world::Differential::default()
                            },
                        })
                        .collect(),
                },
                wheels.len(),
            )?),
            (Some(drivetrain), None) => Some(DrivetrainModel::resolve(drivetrain, wheels.len())?),
            (None, _) => None,
        };
        let steering = match &spec.steering {
            Some(steering) => {
                if !(steering.inertia_kg_m2.is_finite() && steering.inertia_kg_m2 > 0.0) {
                    return Err(bad(
                        "steering.inertia_kg_m2".into(),
                        steering.inertia_kg_m2,
                        "a finite number above 0 kilograms times metres squared".to_string(),
                    ));
                }
                if !(steering.damping_nm_s.is_finite() && steering.damping_nm_s >= 0.0) {
                    return Err(bad(
                        "steering.damping_nm_s".into(),
                        steering.damping_nm_s,
                        "a finite number from 0 newton-metre-seconds up".to_string(),
                    ));
                }
                Some(SteeringModel {
                    inertia_kg_m2: steering.inertia_kg_m2,
                    damping_nm_s: steering.damping_nm_s,
                    max_steer_rad: spec.max_steer,
                })
            }
            None => None,
        };
        Ok(VehicleModel {
            wheels,
            bands,
            substeps: spec.substeps,
            drivetrain,
            steering,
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
                    spin_rad_s: 0.0,
                    slip_longitudinal: 0.0,
                    slip_lateral: 0.0,
                    soft: SoftState::NONE,
                })
                .collect(),
            drivetrain: self.drivetrain.as_ref().map(DrivetrainModel::new_state),
            steer_rad: 0.0,
            steer_rate_rad_s: 0.0,
            place: None,
        }
    }

    /// Whether the springs and the dampers can be stepped at `dt / substeps` on a body of
    /// `body_mass` kilograms under `gravity_mps2`: the wheel's own springs against the
    /// wheel's mass, each corner's share of the body against its spring at the end of its
    /// stop, its bar and its damper, and the tyre's grip, whose stored slip is a spring on
    /// the wheel's spin and on the corner at the corner's static load. The bound is 1 where
    /// the symplectic step diverges at 4. An error names the field to change and the nearest
    /// valid value, or the substeps that would do instead.
    pub fn check(&self, body_mass: f64, gravity_mps2: f64, dt: f64) -> Result<(), ModelError> {
        let substeps = self.substeps.max(1);
        let h = dt / f64::from(substeps);
        let corner = body_mass / self.wheels.len() as f64;
        let g = if gravity_mps2.is_finite() && gravity_mps2 > 0.0 {
            gravity_mps2
        } else {
            0.0
        };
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
            // The grip: the lengthways spring of the stored slip on the wheel's spin and on
            // the corner, the sideways one on the corner, each as a rate to step.
            let load = (corner * g).max(0.0);
            let grip = &wheel.grip;
            let arm2 = wheel.radius_m * wheel.radius_m;
            let along_n_per_m = grip.slip_stiffness * load / LONGITUDINAL_RELAXATION_M;
            let across_n_per_m = grip.cornering_stiffness_n(load) / grip.relaxation_length_m;
            // A band's road wheel has no slip spring of a tyre's: its shear spring, over all
            // the band's stations, on the sprocket's one turn, and its own on its corner.
            let band_rates = wheel.band.and_then(|b| self.band_rates(b, load, corner));
            let grip_rates = match band_rates {
                Some([on_spin, on_corner]) => [on_spin, on_corner, on_corner],
                None => [
                    (along_n_per_m * arm2 / grip.inertia_kg_m2).max(0.0).sqrt(),
                    (across_n_per_m / corner).max(0.0).sqrt(),
                    (along_n_per_m / corner).max(0.0).sqrt(),
                ],
            };
            let needs = wheel_springs
                .map(|stiffness| substeps_for_rate((stiffness / wheel.mass_kg).sqrt(), dt))
                .into_iter()
                .chain([
                    substeps_for_rate((spring / corner).sqrt(), dt),
                    substeps_for_rate(damper / corner, dt),
                ])
                .chain(grip_rates.map(|rate| substeps_for_rate(rate, dt)));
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
            // The tyre's stored slip is a spring on the wheel's spin, and the spin is the
            // wheel's mass over `WHEEL_INERTIA_SHARE`: the least mass keeps both springs
            // from ringing, and a wheel given too light is named for what it is.
            let slip_spring = along_n_per_m / WHEEL_INERTIA_SHARE;
            if let Some(stiffness) = wheel_springs {
                let on_spin = slip_spring > stiffness;
                let rings = stiffness.max(slip_spring);
                let least_mass = h * h * rings;
                if wheel.mass_kg < least_mass {
                    return Err(ModelError::Unstable {
                        field: at("wheel_mass_kg"),
                        message: format!(
                            "the wheel weighs {} kg, and {} ({} newtons per metre) would ring on \
                             it at {substeps} substeps: give at least {} kg{or}",
                            wheel.mass_kg,
                            if on_spin {
                                "its tyre's stored slip"
                            } else {
                                "its springs"
                            },
                            rings,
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
            let bound = 1.0 / (h * h);
            // A wheel with a tyre had its spin checked with its mass above; one without
            // (whose spin is the default wheel's) and the corner are checked here.
            if wheel.band.is_none()
                && along_n_per_m > 0.0
                && (wheel.tyre.is_none() && along_n_per_m * arm2 / grip.inertia_kg_m2 > bound
                    || along_n_per_m / corner > bound)
            {
                let mut most = (grip.inertia_kg_m2 * bound * LONGITUDINAL_RELAXATION_M
                    / (load * arm2))
                    .min(corner * bound * LONGITUDINAL_RELAXATION_M / load);
                if wheel.tyre.is_some() {
                    most = corner * bound * LONGITUDINAL_RELAXATION_M / load;
                }
                return Err(ModelError::Unstable {
                    field: at("slip_stiffness"),
                    message: format!(
                        "the tyre's lengthways slip spring is {} newtons per metre of stored \
                         slip, and it would ring on the wheel's spin or on a corner of {} kg \
                         at {substeps} substeps: give at most {}{or}",
                        ceil_to(along_n_per_m, 1.0),
                        corner,
                        ceil_to(most, 0.1)
                    ),
                });
            }
            if wheel.band.is_none() && across_n_per_m / corner > bound {
                let most = corner * bound * grip.relaxation_length_m;
                return Err(ModelError::Unstable {
                    field: at("cornering_stiffness_n_per_rad"),
                    message: format!(
                        "the tyre's sideways slip spring is {} newtons per metre of stored \
                         slip, and it would ring on a corner of {} kg at {substeps} substeps: \
                         give cornering_stiffness_n_per_rad at most {}, or relaxation_length_m \
                         at least {}{or}",
                        ceil_to(across_n_per_m, 1.0),
                        corner,
                        ceil_to(most, 1.0),
                        ceil_to(grip.cornering_stiffness_n(load) / (corner * bound), 0.001)
                    ),
                });
            }
        }
        // A band's shear is a spring: each station's on its corner, and all the stations'
        // together on the sprocket's one turn. The bound is the same 1. An error names the
        // shear to give, the least that does, or the substeps that would instead.
        let bound = 1.0 / (h * h);
        let station_load = (corner * g).max(0.0);
        for (index, band) in self.bands.iter().enumerate() {
            let Some(rates) = self.band_rates(index, station_load, corner) else {
                continue;
            };
            let [on_spin, on_corner] = rates;
            if on_spin <= bound && on_corner <= bound {
                continue;
            }
            let needs = [
                substeps_for_rate(on_spin, dt),
                substeps_for_rate(on_corner, dt),
            ];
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
            let rings = on_spin.max(on_corner);
            let most = band.grip.shear_m * rings * rings / bound;
            return Err(ModelError::Unstable {
                field: format!("tracks.{}.shear_m", band.name),
                message: format!(
                    "the band's shear spring is {} newtons per metre of shear at each of its {} \
                     road wheels, and it would ring on the sprocket's turn or on a corner of {} \
                     kg at {substeps} substeps: give shear_m at least {} metres{or}",
                    ceil_to(band.grip.stiffness_n_per_m(station_load), 1.0),
                    band.stations.len(),
                    corner,
                    ceil_to(most, 0.0001)
                ),
            });
        }
        if let Some(drivetrain) = &self.drivetrain {
            drivetrain.check(h)?;
        }
        if let Some(steering) = &self.steering {
            self.check_steering(steering, corner * g, substeps, h, dt)?;
        }
        Ok(())
    }

    /// How fast the band `index`'s shear spring rings, radians per second: over all its
    /// stations on the sprocket's one turn, with the inertia of the wheel of each, and one
    /// station's on a corner of `corner` kilograms, each under the load `load_n`. `None`
    /// when the model does not have that band or one of its stations.
    fn band_rates(&self, index: usize, load_n: f64, corner: f64) -> Option<[f64; 2]> {
        let band = self.bands.get(index)?;
        let stiffness = band.grip.stiffness_n_per_m(load_n);
        let mut inertia = 0.0;
        for station in &band.stations {
            inertia += self.wheels.get(*station)?.grip.inertia_kg_m2;
        }
        let arm2 = band.sprocket_radius_m * band.sprocket_radius_m;
        let on_spin = if inertia > 0.0 {
            stiffness * band.stations.len() as f64 * arm2 / inertia
        } else {
            0.0
        };
        let on_corner = if corner > 0.0 {
            stiffness / corner
        } else {
            0.0
        };
        Some([on_spin.max(0.0).sqrt(), on_corner.max(0.0).sqrt()])
    }

    /// Whether the steering can be stepped at a substep of `h` on tyres loaded with
    /// `load_n`: its spring is the aligning moment of each steering wheel's tyre per radian
    /// (the trail over the cornering stiffness), and its damper the block's damping, each
    /// against the inertia. The bounds are 1, where the step diverges at 4. An error names
    /// the field to change and the least inertia or the substeps that would do.
    fn check_steering(
        &self,
        steering: &SteeringModel,
        load_n: f64,
        substeps: u32,
        h: f64,
        dt: f64,
    ) -> Result<(), ModelError> {
        let load_n = if load_n.is_finite() && load_n > 0.0 {
            load_n
        } else {
            0.0
        };
        let spring: f64 = self
            .wheels
            .iter()
            .filter(|wheel| wheel.steer)
            .map(|wheel| {
                (wheel.grip.pneumatic_trail_m * wheel.grip.cornering_stiffness_n(load_n)).max(0.0)
            })
            .sum();
        let inertia = steering.inertia_kg_m2;
        let ring = (spring / inertia).max(0.0).sqrt();
        let damp = (steering.damping_nm_s / inertia).max(0.0);
        if h * ring <= 1.0 && h * damp <= 1.0 {
            return Ok(());
        }
        let needs = [substeps_for_rate(ring, dt), substeps_for_rate(damp, dt)];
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
            _ => {
                format!(", or wheel_substeps above {VEHICLE_WHEEL_SUBSTEPS_MAX}, which is the most")
            }
        };
        let least_inertia = (spring * h * h).max(steering.damping_nm_s * h);
        Err(ModelError::Unstable {
            field: "steering.inertia_kg_m2".into(),
            message: format!(
                "the steering's inertia is {} kilograms times metres squared, and the \
                 tyres' aligning moment ({} newton-metres per radian) with a damping of {} \
                 newton-metre-seconds would ring on it at {substeps} substeps: give at least \
                 {}{or}",
                steering.inertia_kg_m2,
                ceil_to(spring, 1.0),
                ceil_to(steering.damping_nm_s, 1.0),
                ceil_to(least_inertia, 0.01)
            ),
        })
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
    along: f64,
    across: f64,
    spin: f64,
    ratio: f64,
    tangent: f64,
    side: f64,
    kept: f64,
    asked: f64,
    drive: f64,
    brake: f64,
    compaction: f64,
    aligning: f64,
}

impl VehicleModel {
    /// How far the wheel furthest from the centre of the chassis stands from it over the
    /// ground, metres: the reach of the vehicle, for the parking brake
    /// (`docs/design/vehicle-dynamics.md`, *The parking brake*), which lets it turn no
    /// faster than that wheel's contact creeps. 0 without wheels.
    pub fn reach_m(&self) -> f64 {
        self.wheels
            .iter()
            .map(|wheel| {
                (wheel.position[0] * wheel.position[0] + wheel.position[2] * wheel.position[2])
                    .sqrt()
            })
            .fold(0.0_f64, f64::max)
    }
}

impl VehicleModel {
    /// Steps the wheels, and with them a copy of the chassis, over `dt`: `ground` holds the
    /// plane each wheel's cast met, in the order of the model, `asks` what the engine and
    /// the brakes ask of each wheel's tyre, and `chassis` is the body as it stands at the
    /// start of the tick. The force and the torque are the means over the tick of what the
    /// wheels gave the chassis, without its weight; the torque is about its centre of mass.
    /// `state` is left as the tick ended it. A body the step cannot make sense of (not
    /// finite) changes nothing: the state is as it was and the error says so.
    pub fn step(
        &self,
        state: &mut Dynamics,
        chassis: &Chassis,
        ground: &[Option<ContactPlane>],
        asks: &[TyreAsk],
        gravity: V3,
        dt: f64,
    ) -> Result<VehicleTick, DynamicsError> {
        self.step_driven(
            state,
            chassis,
            ground,
            asks,
            &Drive::COAST,
            SteeringAsk::HELD,
            gravity,
            dt,
        )
    }

    /// As [`VehicleModel::step`], with what the driver asks of the drivetrain over the tick
    /// (`drive`): the throttle's way and the clutch pedal, and the buttons, and of the
    /// steering (`steering`): whether the driver has let go of it. A vehicle without a
    /// `drivetrain` block makes nothing of the drive, and one without a `steering` block
    /// nothing of a released steering: both step as `step` does, to the bit.
    #[allow(clippy::too_many_arguments)]
    pub fn step_driven(
        &self,
        state: &mut Dynamics,
        chassis: &Chassis,
        ground: &[Option<ContactPlane>],
        asks: &[TyreAsk],
        drive: &Drive,
        steering: SteeringAsk,
        gravity: V3,
        dt: f64,
    ) -> Result<VehicleTick, DynamicsError> {
        let count = self.wheels.len();
        if ground.len() != count || state.wheels.len() != count || asks.len() != count {
            return Err(DynamicsError::Mismatch);
        }
        if self.drivetrain.is_some() != state.drivetrain.is_some() {
            return Err(DynamicsError::Mismatch);
        }
        let saved = state.clone();
        match self.step_inner(state, chassis, ground, asks, drive, steering, gravity, dt) {
            Ok(tick) => Ok(tick),
            Err(error) => {
                *state = saved;
                Err(error)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step_inner(
        &self,
        state: &mut Dynamics,
        chassis: &Chassis,
        ground: &[Option<ContactPlane>],
        asks: &[TyreAsk],
        drive: &Drive,
        steering: SteeringAsk,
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
            || !finite(chassis.offset)
            || !finite(chassis.load)
            || !finite(chassis.load_torque)
            || !finite(gravity)
            || !chassis
                .inverse_inertia
                .iter()
                .flatten()
                .all(|c| c.is_finite())
            || !asks.iter().all(|ask| {
                ask.steer.is_finite()
                    && ask.drive_force_n.is_finite()
                    && ask.brake_force_n.is_finite()
                    && ask.brake_torque_nm.is_finite()
                    && ask.handbrake.is_finite()
                    && ask.on.is_none_or(|on| {
                        finite(on.position) && finite(on.velocity) && finite(on.angular)
                    })
            })
        {
            return Err(DynamicsError::NotFinite);
        }
        // Where the body stands against where the copy left it at the last tick.
        let own_place = |p: V3, q: [f64; 4]| Place {
            position: add(p, rotate(q, chassis.offset)),
            rotation: q,
        };
        let stands = own_place(chassis.position, q0);
        let mut left = state.place.take();
        let mut holds = false;
        // The copy.
        let loaded = chassis.loaded();
        let mut p = chassis.position;
        let mut q = q0;
        let mut v = chassis.velocity;
        let mut w = chassis.angular;
        let inv_mass = 1.0 / chassis.mass;
        let mut force_sum = V3::default();
        let mut torque_sum = V3::default();
        let mut sums: Vec<WheelSums> = (0..count).map(|_| WheelSums::default()).collect();
        // The drivetrain: what this tick holds for the clutch, decided once, by the gear,
        // the buttons and the throttle; the substeps solve the rest.
        let mut clutch = ClutchHeld {
            engagement: 0.0,
            share: 0.0,
            power: 1.0,
        };
        let mut drivetrain_sums = crate::drivetrain::Sums::new(count);
        if let (Some(model), Some(drivetrain)) =
            (self.drivetrain.as_ref(), state.drivetrain.as_mut())
        {
            let (mut case, mut road, mut seen) = (0.0, 0.0, 0usize);
            for &wheel in model.driven() {
                if let (Some(dynamic), Some(wheel_model)) =
                    (state.wheels.get(wheel), self.wheels.get(wheel))
                {
                    case += dynamic.spin_rad_s;
                    road += (dynamic.spin_rad_s * wheel_model.radius_m).abs();
                    seen += 1;
                }
            }
            let over = seen.max(1) as f64;
            clutch = model.before_tick(drivetrain, drive, case / over, road / over, dt);
        }
        // Soft ground (step 4): what each wheel stands in, worked out once a tick from the
        // load its tyre gave the ground at the last. Nothing for a tyre-less wheel, a wheel in
        // the air or a wheel on firm ground, which forgets the rut it was in.
        let mut soft: Vec<Option<SoftPlan>> = Vec::with_capacity(count);
        for (i, wheel) in self.wheels.iter().enumerate() {
            let found = match (
                wheel.tyre.as_ref(),
                asks.get(i).and_then(|ask| ask.soft),
                ground.get(i).copied().flatten(),
                state.wheels.get_mut(i),
            ) {
                (Some(tyre), Some(stand), Some(plane), Some(dynamic)) if finite(plane.point) => {
                    // The rut as it was when the wheel came into its cell, kept while it is
                    // in it: the layer is pressed at once, and what is left to pay is paid
                    // over the ground the wheel still has to roll over there.
                    let (entry_m, came_now) = match dynamic.soft.rut {
                        Some((cell, entry_m)) if cell == stand.cell => (entry_m, false),
                        _ => (stand.depth_m, true),
                    };
                    dynamic.soft.rut = Some((stand.cell, entry_m));
                    let diameter = 2.0 * wheel.radius_m;
                    match stand.loose {
                        None => {
                            let modulus = stand.ground.modulus_pa(tyre.width_m);
                            let sink = sinkage(
                                dynamic.soft.load_n,
                                tyre.width_m,
                                diameter,
                                tyre.pressure_kpa * 1000.0,
                                carcass_pressure_pa(dynamic.soft.load_n, diameter),
                                modulus,
                                stand.ground.n,
                            );
                            // The loop's gain: how the sinkage answers the load, and the load the sinkage.
                            let answer = |load_n: f64| {
                                sinkage(
                                    load_n,
                                    tyre.width_m,
                                    diameter,
                                    tyre.pressure_kpa * 1000.0,
                                    carcass_pressure_pa(load_n, diameter),
                                    modulus,
                                    stand.ground.n,
                                )
                                .depth_m
                            };
                            let per_load = if dynamic.soft.load_n > 0.0 {
                                (answer(dynamic.soft.load_n * 1.01)
                                    - answer(dynamic.soft.load_n * 0.99))
                                    / (0.02 * dynamic.soft.load_n)
                            } else {
                                0.0
                            };
                            // (The tyre is taken as touching: where it does not, the ground's answer
                            // waits for the load, and a slower follow costs nothing.)
                            let stiffness = contact_stiffness(wheel, dynamic.compression_m, true);
                            let follow = if per_load.is_finite()
                                && per_load > 0.0
                                && stiffness.is_finite()
                                && stiffness > 0.0
                            {
                                (SOFT_FOLLOW_GAIN / (per_load * stiffness)).min(1.0)
                            } else {
                                1.0
                            };
                            let soil = soil_friction(stand.ground, sink.pressure_pa);
                            let tyre_friction = wheel.grip.friction(dynamic.soft.load_n);
                            let share_cap = soil
                                .filter(|_| tyre_friction > 0.0)
                                .map(|soil| (soil / tyre_friction).max(f64::MIN_POSITIVE));
                            let depth_m = sink.depth_m.max(stand.depth_m).max(0.0);
                            if came_now || !dynamic.soft.fresh_m.is_finite() {
                                dynamic.soft.fresh_m = fresh_ground_m(entry_m, depth_m);
                            }
                            Some(SoftPlan {
                                depth_m,
                                pressure_pa: sink.pressure_pa,
                                flat: sink.flat,
                                modulus_pa: modulus,
                                n: stand.ground.n,
                                entry_m,
                                slip_sinkage_m: stand.ground.slip_sinkage_m,
                                share_cap,
                                soil_friction: soil,
                                soil_gives: share_cap.is_some(),
                                follow: if follow.is_finite() && follow > 0.0 {
                                    follow.min(1.0)
                                } else {
                                    1.0
                                },
                                share: 1.0,
                                own_work: None,
                            })
                        }
                        Some(loose) => {
                            // Loose soil of the document lies under the wheel
                            // (`docs/design/soil.md`, *Loose soil under a wheel*): the wheel
                            // stands in the loose soil with the loose soil's share and in the
                            // surface's own under it with the rest, and everything the ground
                            // answers its load with is the two answers so shared: the sinkage,
                            // the pressure, the grip the soil leaves, the rut's compaction. A
                            // wheel sinks no further than the loose soil it lies on, and than
                            // what the surface under it gives.
                            let share = if loose.share.is_finite() {
                                loose.share.clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let load_n = dynamic.soft.load_n;
                            let answer = |ground: SoftGround, at: f64| {
                                sinkage(
                                    at,
                                    tyre.width_m,
                                    diameter,
                                    tyre.pressure_kpa * 1000.0,
                                    carcass_pressure_pa(at, diameter),
                                    ground.modulus_pa(tyre.width_m),
                                    ground.n,
                                )
                            };
                            let own = stand.own.map(|own| answer(own, load_n));
                            let found = answer(stand.ground, load_n);
                            let blended = |at: f64| {
                                let found = answer(stand.ground, at);
                                match stand.own.map(|own| answer(own, at)) {
                                    None => Sinkage {
                                        depth_m: share * found.depth_m,
                                        pressure_pa: share * found.pressure_pa,
                                        flat: found.flat,
                                    },
                                    Some(own) => Sinkage {
                                        depth_m: own.depth_m
                                            + (found.depth_m - own.depth_m) * share,
                                        pressure_pa: own.pressure_pa
                                            + (found.pressure_pa - own.pressure_pa) * share,
                                        flat: found.flat,
                                    },
                                }
                            };
                            let sink = blended(load_n);
                            let depth_at = |at: f64| blended(at).depth_m;
                            let per_load = if load_n > 0.0 {
                                (depth_at(load_n * 1.01) - depth_at(load_n * 0.99))
                                    / (0.02 * load_n)
                            } else {
                                0.0
                            };
                            let stiffness = contact_stiffness(wheel, dynamic.compression_m, true);
                            let follow = if per_load.is_finite()
                                && per_load > 0.0
                                && stiffness.is_finite()
                                && stiffness > 0.0
                            {
                                (SOFT_FOLLOW_GAIN / (per_load * stiffness)).min(1.0)
                            } else {
                                1.0
                            };
                            let positive = |m: f64| if m.is_finite() { m.max(0.0) } else { 0.0 };
                            let cap = positive(loose.depth_m)
                                + own.map_or(0.0, |sunk| positive(sunk.depth_m));
                            let depth_m = sink.depth_m.min(cap).max(stand.depth_m).max(0.0);
                            let depth_m = if depth_m.is_finite() { depth_m } else { 0.0 };
                            let tyre_friction = wheel.grip.friction(load_n);
                            // What the soil leaves of the tyre's grip, as a friction: the loose
                            // soil's, shared with the surface's own under it; over firm ground
                            // the tyre's own peak is what the rest of the ground leaves.
                            let mu_own = match (stand.own, own) {
                                (Some(own_ground), Some(sunk)) => {
                                    soil_friction(own_ground, sunk.pressure_pa)
                                }
                                _ => None,
                            };
                            let mu_loose = soil_friction(stand.ground, found.pressure_pa);
                            let soil = match (mu_own, stand.own.is_some()) {
                                (Some(mu), _) => mu_loose.map(|l| mu + (l - mu) * share),
                                (None, true) => None,
                                (None, false) => {
                                    mu_loose.map(|l| tyre_friction + (l - tyre_friction) * share)
                                }
                            };
                            let share_cap = soil
                                .filter(|_| tyre_friction > 0.0)
                                .map(|soil| (soil / tyre_friction).max(f64::MIN_POSITIVE));
                            let slip_sinkage_m = match stand.own {
                                Some(own_ground) => {
                                    own_ground.slip_sinkage_m
                                        + (stand.ground.slip_sinkage_m - own_ground.slip_sinkage_m)
                                            * share
                                }
                                None => share * stand.ground.slip_sinkage_m,
                            };
                            let own_work = match (stand.own, own) {
                                (Some(own_ground), Some(sunk)) => Some((
                                    own_ground.modulus_pa(tyre.width_m),
                                    own_ground.n,
                                    sunk.pressure_pa,
                                    sunk.flat,
                                )),
                                _ => None,
                            };
                            if came_now || !dynamic.soft.fresh_m.is_finite() {
                                dynamic.soft.fresh_m = fresh_ground_m(entry_m, depth_m);
                            }
                            Some(SoftPlan {
                                depth_m,
                                pressure_pa: sink.pressure_pa,
                                flat: sink.flat,
                                modulus_pa: stand.ground.modulus_pa(tyre.width_m),
                                n: stand.ground.n,
                                entry_m,
                                slip_sinkage_m,
                                share_cap,
                                soil_friction: soil,
                                soil_gives: share_cap.is_some(),
                                follow: if follow.is_finite() && follow > 0.0 {
                                    follow.min(1.0)
                                } else {
                                    1.0
                                },
                                share,
                                own_work,
                            })
                        }
                    }
                }
                _ => {
                    if let Some(dynamic) = state.wheels.get_mut(i) {
                        dynamic.soft.rut = None;
                    }
                    None
                }
            };
            soft.push(found);
        }
        // What each wheel's slip digs this substep, in metres: the slip ratio of the substep before.
        let mut dug: Vec<f64> = vec![0.0; count];
        // How far the body rolls forward in a substep: what a wheel pays its rut's work over.
        let rolled_m = dot(v, rotate(q, FORWARD)).abs() * h;
        for _ in 0..substeps {
            let axis = rotate(q, DOWN);
            // The sinkage of each wheel on soft ground follows the depth it stands in, its
            // digging included, at its rate; a wheel off soft ground climbs out.
            for (i, _wheel) in self.wheels.iter().enumerate() {
                let (Some(dynamic), Some(wheel)) = (state.wheels.get_mut(i), self.wheels.get(i))
                else {
                    return Err(DynamicsError::Mismatch);
                };
                let sinkage = dynamic.soft.sinkage_m;
                let stand = soft.get(i).copied().flatten();
                if stand.is_none() && sinkage == 0.0 {
                    continue;
                }
                let target = stand.map_or(0.0, |plan| {
                    (plan.depth_m + dug.get(i).copied().unwrap_or(0.0)).min(wheel.radius_m)
                });
                let follow = stand.map_or(1.0, |plan| plan.follow);
                let gap = target - sinkage;
                let step = (SINKAGE_RATE_M_PER_S * h).min(follow * gap.abs());
                // A wheel that is within a tenth of a micron of the ground's answer stands in
                // it: a spring that shivers by a bit does not move the rut, and a parked car's
                // state holds still.
                dynamic.soft.sinkage_m = if gap.abs() <= 1.0e-7 {
                    sinkage
                } else {
                    sinkage + gap.clamp(-step, step)
                };
            }
            // Where each wheel stands, and how far its spring is compressed.
            let mut placing: Vec<Placing> = Vec::with_capacity(count);
            for (i, wheel) in self.wheels.iter().enumerate() {
                // The wheel hangs from the body: its place from the body's own centre of mass,
                // which is `chassis.offset` from the copy's when the copy carries more.
                let mount = if chassis.offset == [0.0; 3] {
                    add(p, rotate(q, wheel.position))
                } else {
                    add(p, rotate(q, add(wheel.position, chassis.offset)))
                };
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
                // The ground a wheel has sunk into stands that much lower. Nothing is done to
                // a wheel that sank nowhere, so firm ground is stepped to the bit as before.
                let sinkage = state.wheels.get(i).map_or(0.0, |d| d.soft.sinkage_m);
                let point = if sinkage == 0.0 {
                    point
                } else {
                    sub(point, scale(n, sinkage))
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
                        let mut hit_here: Option<V3> = None;
                        if at.on_plane {
                            let along_axis = dot(axis, at.n);
                            if along_axis < 0.0 {
                                let ray = dot(sub(at.point, at.mount), at.n) / along_axis;
                                let hit = add(at.mount, scale(axis, ray));
                                hit_here = Some(hit);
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
                            hit: hit_here.unwrap_or(at.mount),
                            compression: at.compression,
                        });
                    }
                }
            }
            // The grip: what each tyre gives from its slip at its contact; the engine's and
            // the brake's torque on the wheel's spin and the slip the tyre store wait for
            // every tyre, a substep further down, so the drivetrain can decide with all of
            // them. A wheel in the air keeps its spin, braked or driven, and stores nothing.
            let mut grips: Vec<Option<(bool, f64, ContactSlip, TyreForce)>> = vec![None; count];
            // Where a band's road wheels touch, with their axle and rolling direction: the
            // band's shear is wound there after the copy's step, from the velocity that
            // moved it (`BandWound`).
            let mut band_planes: Vec<Option<(V3, V3, V3)>> = vec![None; count];
            // The tyres a brake holds: how much, and where each touches with its axle and
            // rolling direction. Their springs are stepped at the end of the substep
            // ([`hold_back`]) and wound with what moved the body; a wheel that nothing holds
            // is stepped to the bit as ever.
            let mut held_planes: Vec<Option<(f64, V3, V3, V3)>> = vec![None; count];
            let mut grips_held: Vec<Grips> = Vec::new();
            // The steering the driver has let go of is moved by the tyres below, a substep
            // at a time: its wheels point where it stands now, and what they give adds up.
            let (released, steering_rad, steering_rate) = match self.steering {
                Some(_) if steering.released => (true, state.steer_rad, state.steer_rate_rad_s),
                _ => (false, 0.0, 0.0),
            };
            let mut steering_moment = 0.0;
            for (i, wheel) in self.wheels.iter().enumerate() {
                let (Some(at), Some(sums_i), Some(ask), Some(dynamic)) = (
                    placing.get(i).copied(),
                    sums.get_mut(i),
                    asks.get(i),
                    state.wheels.get_mut(i),
                ) else {
                    return Err(DynamicsError::Mismatch);
                };
                // The tyre's curve on the surface it stands on: the whole of it, times the
                // share the surface and the rain leave of its grip, and on soft ground no
                // more than the soil's shear strength leaves.
                let share = match soft
                    .get(i)
                    .and_then(|plan| plan.and_then(|plan| plan.share_cap))
                {
                    Some(cap) if cap < ask.grip_friction => cap,
                    _ => ask.grip_friction,
                };
                let on_surface = wheel.grip.on_surface(share);
                let grip = &on_surface;
                // The band it is a road wheel of: its grip on this surface, and the length
                // its shear renews over, which the stored shear is kept by.
                let band = wheel
                    .band
                    .and_then(|b| self.bands.get(b))
                    .map(|band| (band.grip.on_surface(share), band.grip.relaxation_length_m));
                // Where the wheel touches, with what load and on what moment arm: a tyre's
                // is its radius less its squash, down to the contact under its centre; a
                // tyre-less wheel's is its radius, to the end of the strut's ray.
                let standing = match held.get(i) {
                    Some(Held::Tyre {
                        f_tyre,
                        touching,
                        deflection,
                        contact,
                        ..
                    }) if *touching => Some((*contact, *f_tyre, wheel.radius_m - *deflection)),
                    Some(Held::Rigid {
                        f_n, hit, contact, ..
                    }) if *contact => Some((
                        *hit,
                        *f_n,
                        // A band's road wheel takes the sprocket's radius for its arm.
                        wheel.band.map_or(wheel.radius_m, |b| {
                            self.bands.get(b).map_or(0.0, |band| band.sprocket_radius_m)
                        }),
                    )),
                    _ => None,
                };
                let steered = steered_axle(
                    q,
                    if released && wheel.steer {
                        steering_rad
                    } else {
                        ask.steer
                    },
                );
                let frame = standing.and_then(|(contact, load, arm)| {
                    // The axle, level with the ground, and the wheel's rolling direction.
                    let axle = unit3(sub(steered, scale(at.n, dot(steered, at.n))))?;
                    let forward = unit3(cross(at.n, axle))?;
                    let least = wheel.radius_m * MOMENT_ARM_MIN_SHARE;
                    Some((contact, load, arm.max(least), axle, forward))
                });
                // How the contact moves over what it stands on, in the wheel's plane.
                let (slip, gave) = match frame {
                    Some((contact, load, arm, axle, forward)) => {
                        let arm_v = sub(contact, p);
                        let mut v_c = add(v, cross(w, arm_v));
                        if let Some(on) = ask.on {
                            v_c = sub(
                                v_c,
                                add(on.velocity, cross(on.angular, sub(contact, on.position))),
                            );
                        }
                        let (forward_mps, side_mps) = (dot(v_c, forward), dot(v_c, axle));
                        let slip = ContactSlip {
                            forward_mps,
                            side_mps,
                            rim_mps: dynamic.spin_rad_s * arm,
                            speed_mps: (forward_mps * forward_mps + side_mps * side_mps).sqrt(),
                        };
                        // How much its brake holds it, and at the start of a tick how far the
                        // body moved it besides what the copy knew.
                        let by_brake = if band.is_none() {
                            held_share(ask.brake_force_n * arm + ask.brake_torque_nm, &slip)
                        } else {
                            0.0
                        };
                        if by_brake > 0.0
                            && let Some(left) = left
                        {
                            let by = left.missed(&stands, contact, dt);
                            let wound = |stored: f64, along: V3, relaxation_m: f64, slides: f64| {
                                let most = (ADHESION_SLIP_SHARE * slides).abs();
                                let next = stored - by_brake * dot(by, along) / relaxation_m;
                                if next.is_finite() && most.is_finite() {
                                    next.clamp(-most, most)
                                } else {
                                    stored
                                }
                            };
                            dynamic.slip_longitudinal = wound(
                                dynamic.slip_longitudinal,
                                forward,
                                LONGITUDINAL_RELAXATION_M,
                                grip.longitudinal_curve(load).linear_slip(),
                            );
                            dynamic.slip_lateral = wound(
                                dynamic.slip_lateral,
                                axle,
                                grip.relaxation_length_m,
                                grip.lateral_curve(load).linear_slip(),
                            );
                        }
                        // Where the soil gives way before the rubber does, a sliding contact
                        // shears it: its thrust grows with the slip to the soil's full
                        // strength, not to the share of its peak the tyre's curve leaves a
                        // slide.
                        let soil_shear = soft
                            .get(i)
                            .copied()
                            .flatten()
                            .filter(|plan| plan.soil_gives)
                            .map(|_| SOIL_SHEAR_RATIO);
                        let gave = match band {
                            // The band's law: Coulomb friction over a shear displacement,
                            // on the sprocket's arm ([`crate::tracks`]).
                            Some((band_grip, relaxation_m)) => band_grip.force(
                                load,
                                arm,
                                [
                                    dynamic.slip_longitudinal * relaxation_m,
                                    dynamic.slip_lateral * relaxation_m,
                                ],
                                &slip,
                            ),
                            None => grip.force_keeping(
                                load,
                                arm,
                                [dynamic.slip_longitudinal, dynamic.slip_lateral],
                                &slip,
                                soil_shear,
                                ask.handbrake,
                            ),
                        };
                        let f = add(
                            scale(forward, gave.longitudinal_n),
                            scale(axle, -gave.lateral_n),
                        );
                        add_to(&mut force, f);
                        add_to(&mut torque, cross(arm_v, f));
                        if band.is_some()
                            && let Some(slot) = band_planes.get_mut(i)
                        {
                            *slot = Some((contact, axle, forward));
                        }
                        if by_brake > 0.0 {
                            if let Some(slot) = held_planes.get_mut(i) {
                                *slot = Some((by_brake, contact, axle, forward));
                            }
                            // Within the friction ellipse the force is the curve's at the
                            // stored slip and its damping; outside it, the share of both.
                            let within = if gave.asked > 1.0 {
                                by_brake / gave.asked
                            } else {
                                by_brake
                            };
                            let damping = GripModel::slip_damping(slip.speed_mps);
                            for (way, speed_mps, sticks, curve, stored, relaxation_m) in [
                                (
                                    forward,
                                    slip.forward_mps,
                                    gave.adhesion_longitudinal,
                                    grip.longitudinal_curve(load),
                                    dynamic.slip_longitudinal,
                                    LONGITUDINAL_RELAXATION_M,
                                ),
                                (
                                    axle,
                                    slip.side_mps,
                                    gave.adhesion_lateral,
                                    grip.lateral_curve(load),
                                    dynamic.slip_lateral,
                                    grip.relaxation_length_m,
                                ),
                            ] {
                                let share = within * sticks;
                                let spring = curve.slope(stored).max(0.0) / relaxation_m;
                                if share > 0.0 && spring.is_finite() {
                                    grips_held.push(Grips {
                                        arm: arm_v,
                                        along: way,
                                        speed_mps,
                                        ground_mps: dot(add(v, cross(w, arm_v)), way) - speed_mps,
                                        damping: share * damping,
                                        spring: share * spring,
                                    });
                                }
                            }
                        }
                        // The tyre's moment about its steering axis from its pneumatic trail:
                        // what turns a steering the driver has let go of back towards
                        // straight, and is read on every wheel.
                        // A band has no pneumatic trail: nothing of it turns a steering.
                        if band.is_none() {
                            let across = grip.lateral_curve(load);
                            let peak_tangent = if across.stiffness > 0.0 && across.shape > 0.0 {
                                (core::f64::consts::FRAC_PI_2 / across.shape).ptan()
                                    / across.stiffness
                            } else {
                                0.0
                            };
                            let trail = if peak_tangent > 0.0 {
                                wheel.grip.pneumatic_trail_m
                                    * (1.0 - gave.slip_tangent.abs() / peak_tangent).max(0.0)
                            } else {
                                0.0
                            };
                            let aligning = -trail * gave.lateral_n;
                            if aligning.is_finite() {
                                sums_i.aligning += aligning * h;
                                if wheel.steer {
                                    steering_moment += aligning;
                                }
                            }
                        }
                        // What the wheel's slip digs into the ground, for the next substep.
                        if let Some(plan) = soft.get(i).copied().flatten() {
                            let dig = plan.slip_sinkage_m * gave.slip_ratio.abs().clamp(0.0, 1.0);
                            if let Some(dug) = dug.get_mut(i) {
                                *dug = if dig.is_finite() { dig } else { 0.0 };
                            }
                        }
                        (slip, gave)
                    }
                    None => (
                        ContactSlip {
                            forward_mps: 0.0,
                            side_mps: 0.0,
                            rim_mps: 0.0,
                            speed_mps: 0.0,
                        },
                        TyreForce::NOTHING,
                    ),
                };
                let arm = frame.map_or(wheel.radius_m, |(_, _, arm, _, _)| arm);
                // What the tyre gives is kept for the spin, which waits for the drivetrain
                // once every tyre has spoken: a differential decides with all of them.
                let Some(slot) = grips.get_mut(i) else {
                    return Err(DynamicsError::Mismatch);
                };
                *slot = Some((frame.is_some(), arm, slip, gave));
                sums_i.along += gave.longitudinal_n * h;
                sums_i.across += gave.lateral_n * h;
                sums_i.ratio += gave.slip_ratio * h;
                sums_i.tangent += gave.slip_tangent * h;
                sums_i.side -= slip.side_mps * h;
                sums_i.kept += gave.kept * h;
                sums_i.asked = sums_i.asked.max(gave.asked);
            }
            // What the body moved besides is wound once, at the start of the tick.
            left = None;
            // A steering the driver has let go of takes a substep under the moment of its
            // tyres ([`SteeringModel::after`]). Held, or without the block, it stays where the
            // adapter put it.
            // Under [`STEERING_STILL_MPS`] over the ground it stands, and is still.
            let [over_x, _, over_z] = chassis.velocity;
            let over = (over_x * over_x + over_z * over_z).sqrt();
            let rolling = over.is_finite() && over >= STEERING_STILL_MPS;
            if let (Some(model), true) = (self.steering.as_ref(), released) {
                match model.after(steering_rad, steering_rate, steering_moment, h) {
                    Some((angle, rate)) => {
                        state.steer_rad = if rolling { angle } else { steering_rad };
                        state.steer_rate_rad_s = if rolling { rate } else { 0.0 };
                    }
                    None => return Err(DynamicsError::NotFinite),
                }
            }
            // The engine's and the brakes' torque on each wheel's spin. Without a drivetrain
            // the engine's force at the contact is the torque it makes with the tyre's arm;
            // with one, the drivetrain says what each driven wheel gets, against what every
            // tyre holds now, and the engine takes the difference through the clutch. A
            // wheel a lock fixes outright has its spin from the drivetrain, its brake applied.
            let mut drive_nm: Vec<f64> = Vec::with_capacity(count);
            let mut final_spin: Vec<Option<f64>> = vec![None; count];
            for (ask, grip) in asks.iter().zip(grips.iter()) {
                let drive = match grip {
                    Some((_, arm, _, _)) => ask.drive_force_n * arm,
                    None => 0.0,
                };
                drive_nm.push(drive);
            }
            let mut follow = false;
            if let (Some(model), Some(drivetrain)) =
                (self.drivetrain.as_ref(), state.drivetrain.as_mut())
            {
                let mut loads: Vec<WheelLoad> = Vec::with_capacity(count);
                for (i, wheel) in self.wheels.iter().enumerate() {
                    let (Some(dynamic), Some(ask)) = (state.wheels.get(i), asks.get(i)) else {
                        return Err(DynamicsError::Mismatch);
                    };
                    let grip = grips.get(i).copied().flatten();
                    let arm = grip.map_or(wheel.radius_m, |(_, arm, _, _)| arm);
                    loads.push(WheelLoad {
                        inertia_kg_m2: wheel.grip.inertia_kg_m2,
                        arm_m: arm,
                        spin_rad_s: dynamic.spin_rad_s,
                        force_n: grip.map_or(0.0, |(_, _, _, gave)| gave.longitudinal_n),
                        brake_torque_nm: ask.brake_force_n * arm + ask.brake_torque_nm,
                        spin_damping: grip.map_or(0.0, |(_, _, _, gave)| gave.spin_damping),
                    });
                }
                follow = model.solve(
                    drivetrain,
                    clutch,
                    &loads,
                    h,
                    &mut drive_nm,
                    &mut final_spin,
                    &mut drivetrain_sums,
                )?;
            }
            let mut band_wounds: Vec<Option<BandWound>> = vec![None; count];
            // A band's road wheels turn together on one sprocket. Where no drivetrain says
            // their turn (the engine is a force at the driven wheels), the band's turn is
            // one equation over all its stations: the engine's and the brakes' torque on
            // each, what each one's contact gives along its rolling direction and the
            // damping of each, on the sum of their inertias. One turn for the whole band,
            // from the band's spin, which every station of it is given: a station in the
            // air turns with the rest, or it keeps a spin of its own for ever after (a band
            // that landed nose-high did: its front road wheel 46 rad/s backwards while the
            // others rolled).
            let mut band_turn: Vec<Option<f64>> = vec![None; self.bands.len()];
            if self.drivetrain.is_none() {
                for (b, band) in self.bands.iter().enumerate() {
                    let Some(first) = band.stations.first() else {
                        continue;
                    };
                    let Some(start) = state.wheels.get(*first).map(|d| d.spin_rad_s) else {
                        return Err(DynamicsError::Mismatch);
                    };
                    let arm = band.sprocket_radius_m;
                    let mut inertia = 0.0;
                    let mut turning = Turning {
                        drive_torque_nm: 0.0,
                        force_n: 0.0,
                        arm_m: arm,
                        brake_torque_nm: 0.0,
                        spin_damping: 0.0,
                    };
                    for station in &band.stations {
                        let (Some(model), Some(ask)) =
                            (self.wheels.get(*station), asks.get(*station))
                        else {
                            return Err(DynamicsError::Mismatch);
                        };
                        inertia += model.grip.inertia_kg_m2;
                        turning.drive_torque_nm += ask.drive_force_n * arm;
                        turning.brake_torque_nm += ask.brake_force_n * arm + ask.brake_torque_nm;
                        if let Some((_, _, _, gave)) = grips.get(*station).copied().flatten() {
                            turning.force_n += gave.longitudinal_n;
                            turning.spin_damping += gave.spin_damping;
                        }
                    }
                    if let Some(slot) = band_turn.get_mut(b) {
                        *slot = Some(spin_after(start, h, inertia, &turning));
                    }
                }
            }
            for (i, wheel) in self.wheels.iter().enumerate() {
                let (Some(dynamic), Some(ask), Some(sums_i)) =
                    (state.wheels.get_mut(i), asks.get(i), sums.get_mut(i))
                else {
                    return Err(DynamicsError::Mismatch);
                };
                // The band this wheel is a road wheel of, if any: how far its shear renews
                // over.
                let band = wheel
                    .band
                    .and_then(|b| self.bands.get(b))
                    .map(|band| band.grip.relaxation_length_m);
                let Some((on_ground, arm, slip, gave)) = grips.get(i).copied().flatten() else {
                    // In the air a tyre keeps its turn and its slip, as it always did. A road
                    // wheel of a band turns with the band, or with the drivetrain where there
                    // is one, and loses its slip: a station that left the ground while it
                    // slid must not come back with what it stored.
                    if wheel.band.is_some() {
                        if let Some(spin) = final_spin.get(i).copied().flatten().or_else(|| {
                            wheel.band.and_then(|b| band_turn.get(b)).copied().flatten()
                        }) {
                            dynamic.spin_rad_s = spin;
                            sums_i.spin += spin * h;
                        }
                        dynamic.slip_longitudinal = 0.0;
                        dynamic.slip_lateral = 0.0;
                    }
                    continue;
                };
                let grip = wheel.grip.on_surface(ask.grip_friction);
                let inertia = grip.inertia_kg_m2;
                let drive = drive_nm.get(i).copied().unwrap_or(0.0);
                let brake = ask.brake_force_n * arm + ask.brake_torque_nm;
                sums_i.drive += drive * h;
                sums_i.brake += brake * h;
                let spin = final_spin
                    .get(i)
                    .copied()
                    .flatten()
                    .or_else(|| wheel.band.and_then(|b| band_turn.get(b)).copied().flatten())
                    .unwrap_or_else(|| {
                        spin_after(
                            dynamic.spin_rad_s,
                            h,
                            inertia,
                            &Turning {
                                drive_torque_nm: drive,
                                force_n: gave.longitudinal_n,
                                arm_m: arm,
                                brake_torque_nm: brake,
                                spin_damping: gave.spin_damping,
                            },
                        )
                    });
                dynamic.spin_rad_s = spin;
                sums_i.spin += spin * h;
                if band.is_some() {
                    if on_ground {
                        // Wound after the copy's step, with the velocity that moved it.
                        if let Some(slot) = band_wounds.get_mut(i) {
                            *slot = band_planes.get(i).copied().flatten().map(
                                |(contact, axle, forward)| BandWound {
                                    contact,
                                    axle,
                                    forward,
                                    arm,
                                    spin,
                                    limits: [
                                        gave.store_limit_longitudinal,
                                        gave.store_limit_lateral,
                                    ],
                                    on: ask.on,
                                },
                            );
                        }
                    } else {
                        dynamic.slip_longitudinal = 0.0;
                        dynamic.slip_lateral = 0.0;
                    }
                } else if on_ground && held_planes.get(i).is_some_and(Option::is_some) {
                    // Wound after the copy's step, with the velocity that moved it.
                } else if on_ground {
                    let s_x = spin * arm - slip.forward_mps;
                    dynamic.slip_longitudinal = stored_slip(
                        dynamic.slip_longitudinal,
                        s_x,
                        slip.speed_mps,
                        LONGITUDINAL_RELAXATION_M,
                        h,
                        gave.store_limit_longitudinal,
                    );
                    dynamic.slip_lateral = stored_slip(
                        dynamic.slip_lateral,
                        -slip.side_mps,
                        slip.speed_mps,
                        grip.relaxation_length_m,
                        h,
                        gave.store_limit_lateral,
                    );
                } else {
                    dynamic.slip_longitudinal = 0.0;
                    dynamic.slip_lateral = 0.0;
                }
            }
            // How the copy accelerates under all of that, its weight and what the tyres gave:
            // a wheel with a tyre is stepped in that accelerating frame. The struts come
            // after the grip on purpose: in a turn or a stop the tyres' grip is most of what
            // the body feels sideways, and a wheel stepped without it would take its mount
            // for accelerating in a roll or a pitch that is not there, and the two struts of
            // an axle would share their tyre's load wrongly (`tests/it/limit_circle.rs`).
            // What rests on the copy pushes it as its weight does ([`Chassis::load`]).
            let (pushed, turned) = if loaded {
                (add(force, chassis.load), add(torque, chassis.load_torque))
            } else {
                (force, torque)
            };
            let (a_c, alpha) = match &chassis.gives {
                Some(gives) => gives.gains(force, torque),
                None => (
                    scale(add(pushed, scale(gravity, chassis.mass)), inv_mass),
                    mat_vec(chassis.inverse_inertia, turned),
                ),
            };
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
                        hit: _,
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
                        // The rut the wheel compacts beyond the one it came into, paid for
                        // over the fresh ground it rolls over: the work of the rut is a force
                        // on a wheel that moves, and none on one that stands and spins.
                        if *touching && let Some(plan) = soft.get(i).copied().flatten() {
                            let fresh = if dynamic.soft.fresh_m.is_finite() {
                                dynamic.soft.fresh_m.max(0.0)
                            } else {
                                0.0
                            };
                            let paid = if rolled_m > 0.0 {
                                fresh.min(rolled_m) / rolled_m
                            } else {
                                0.0
                            };
                            dynamic.soft.fresh_m = (fresh - rolled_m).max(0.0);
                            let width = tyre.width_m;
                            let rut = match plan.own_work {
                                // The wheel stands in two grounds, the loose soil with its share
                                // and the surface's own under it with the rest: the work of the
                                // rut is the two's so shared.
                                Some((own_modulus, own_n, own_pressure, own_flat)) => {
                                    let own_rut = compaction_n(
                                        dynamic.soft.sinkage_m,
                                        plan.entry_m,
                                        width,
                                        own_modulus,
                                        own_n,
                                        own_pressure,
                                        own_flat,
                                    );
                                    let loose_rut = compaction_n(
                                        dynamic.soft.sinkage_m,
                                        plan.entry_m,
                                        width,
                                        plan.modulus_pa,
                                        plan.n,
                                        plan.pressure_pa,
                                        plan.flat,
                                    );
                                    own_rut + (loose_rut - own_rut) * plan.share
                                }
                                None => compaction_n(
                                    dynamic.soft.sinkage_m,
                                    plan.entry_m,
                                    width,
                                    plan.modulus_pa,
                                    plan.n,
                                    plan.pressure_pa,
                                    plan.flat,
                                ),
                            };
                            if rut.is_finite() && rut > 0.0 && paid > 0.0 {
                                sums_i.compaction += rut * paid * h;
                            }
                        }
                    }
                    None => return Err(DynamicsError::Mismatch),
                }
            }
            if follow
                && let (Some(model), Some(drivetrain)) =
                    (self.drivetrain.as_ref(), state.drivetrain.as_mut())
            {
                let spins: Vec<f64> = state.wheels.iter().map(|d| d.spin_rad_s).collect();
                model.settle(drivetrain, &spins, h, &mut drivetrain_sums);
            }
            // What the held tyres give at the end of the substep besides what they gave at
            // its start.
            if !grips_held.is_empty() {
                let free = match &chassis.gives {
                    Some(gives) => {
                        let (going, turning) = gives.gains(force, torque);
                        [add(v, scale(going, h)), add(w, scale(turning, h))]
                    }
                    None => {
                        let pushed = add(force, chassis.load);
                        let turned = add(torque, chassis.load_torque);
                        let total = add(pushed, scale(gravity, chassis.mass));
                        [
                            add(v, scale(total, h * inv_mass)),
                            add(w, scale(mat_vec(chassis.inverse_inertia, turned), h)),
                        ]
                    }
                };
                let weighs = chassis.gives.map(|gives| gives.weighs);
                let weighs =
                    weighs.or_else(|| weighs_as_one(chassis.mass, chassis.inverse_inertia));
                let (more, turns) = hold_back(&grips_held, weighs, free, h);
                add_to(&mut force, more);
                add_to(&mut torque, turns);
            }
            // The copy's step: what the wheels gave it and its weight.
            // What rests on it, too; the library's body feels that through its contacts, so
            // the copy gives back only what the wheels gave.
            let (pushed, turned) = if loaded {
                (add(force, chassis.load), add(torque, chassis.load_torque))
            } else {
                (force, torque)
            };
            let (v_new, w_new) = match &chassis.gives {
                Some(gives) => {
                    let (going, turning) = gives.gains(force, torque);
                    (add(v, scale(going, h)), add(w, scale(turning, h)))
                }
                None => {
                    let total = add(pushed, scale(gravity, chassis.mass));
                    (
                        add(v, scale(total, h * inv_mass)),
                        add(w, scale(mat_vec(chassis.inverse_inertia, turned), h)),
                    )
                }
            };
            p = add(p, scale(v_new, h));
            let Some(q_new) = integrate(q, w_new, h) else {
                return Err(DynamicsError::NotFinite);
            };
            q = q_new;
            v = v_new;
            w = w_new;
            // A band's shear is wound by the way its contact slides over the ground, along
            // the band and across it, with the velocity that carried the body through the
            // substep: the copy's at its end, the same that moved it, so that a band the
            // brakes hold winds exactly what the body turns, each station its own share, and
            // a train of small impulses cannot walk it around by winding more one way than it
            // unwinds the other. A tyre's slip is wound from the start of the substep, as it
            // always was. The shear renews only as the sprocket lays fresh band under the
            // station, at the band's speed over its road wheels, not the contact's over the
            // ground: a band the brakes hold slides on the same ground the whole way, and
            // what it has wound stays wound.
            for (i, wound) in band_wounds.iter_mut().enumerate() {
                let Some(wound) = std::mem::take(wound) else {
                    continue;
                };
                let (Some(dynamic), Some(wheel)) = (state.wheels.get_mut(i), self.wheels.get(i))
                else {
                    return Err(DynamicsError::Mismatch);
                };
                let Some(relaxation_m) = wheel
                    .band
                    .and_then(|b| self.bands.get(b))
                    .map(|band| band.grip.relaxation_length_m)
                else {
                    continue;
                };
                let mut v_c = add(v, cross(w, sub(wound.contact, p)));
                if let Some(on) = wound.on {
                    v_c = sub(
                        v_c,
                        add(
                            on.velocity,
                            cross(on.angular, sub(wound.contact, on.position)),
                        ),
                    );
                }
                let renew_mps = (wound.spin * wound.arm).abs();
                dynamic.slip_longitudinal = stored_slip(
                    dynamic.slip_longitudinal,
                    dot(v_c, wound.forward) - wound.spin * wound.arm,
                    renew_mps,
                    relaxation_m,
                    h,
                    wound.limits[0],
                );
                dynamic.slip_lateral = stored_slip(
                    dynamic.slip_lateral,
                    dot(v_c, wound.axle),
                    renew_mps,
                    relaxation_m,
                    h,
                    wound.limits[1],
                );
            }
            // A held tyre winds with the velocity that carried the body through the substep,
            // by as much as it is held, and with the substep's first by the rest, as a tyre
            // that rolls does; and it renews only what is not stuck ([`held_renewal`]).
            holds = held_planes.iter().any(Option::is_some);
            for (i, held) in held_planes.iter().enumerate() {
                let Some((by_brake, contact, axle, forward)) = *held else {
                    continue;
                };
                let (Some(dynamic), Some(ask), Some(wheel), Some((_, arm, slip, gave))) = (
                    state.wheels.get_mut(i),
                    asks.get(i),
                    self.wheels.get(i),
                    grips.get(i).copied().flatten(),
                ) else {
                    return Err(DynamicsError::Mismatch);
                };
                let mut v_c = add(v, cross(w, sub(contact, p)));
                if let Some(on) = ask.on {
                    v_c = sub(
                        v_c,
                        add(on.velocity, cross(on.angular, sub(contact, on.position))),
                    );
                }
                let over = |start: f64, end: f64| start + (end - start) * by_brake;
                let forward_mps = over(slip.forward_mps, dot(v_c, forward));
                let side_mps = over(slip.side_mps, dot(v_c, axle));
                let limits = [gave.store_limit_longitudinal, gave.store_limit_lateral];
                let renews = held_renewal(
                    by_brake,
                    [
                        stored_share(dynamic.slip_longitudinal, limits[0]),
                        stored_share(dynamic.slip_lateral, limits[1]),
                    ],
                ) * slip.speed_mps;
                dynamic.slip_longitudinal = stored_slip(
                    dynamic.slip_longitudinal,
                    dynamic.spin_rad_s * arm - forward_mps,
                    renews,
                    LONGITUDINAL_RELAXATION_M,
                    h,
                    limits[0],
                );
                dynamic.slip_lateral = stored_slip(
                    dynamic.slip_lateral,
                    -side_mps,
                    renews,
                    wheel.grip.relaxation_length_m,
                    h,
                    limits[1],
                );
            }
            add_to(&mut force_sum, scale(force, h));
            add_to(&mut torque_sum, scale(torque, h));
        }
        // Where the copy leaves the body, while a brake holds a tyre.
        if holds {
            state.place = Some(own_place(p, q));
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
                spin_rad_s: s.spin / dt,
                slip_ratio: s.ratio / dt,
                slip_angle: (s.tangent / dt).patan(),
                side_speed_mps: s.side / dt,
                longitudinal_force_n: s.along / dt,
                lateral_force_n: s.across / dt,
                skid: s.kept / dt,
                asked: s.asked,
                drive_torque_nm: s.drive / dt,
                brake_torque_nm: s.brake / dt,
                sinkage_m: state.wheels.get(i).map_or(0.0, |d| d.soft.sinkage_m),
                // What the layer under the wheel is pressed to as the tick ended: its sinkage,
                // but never past what the ground answers to its load and to the rut it came
                // into. What a wheel's slip digs is gone when the slip is: the rut keeps the
                // load's depth, and a wheel that stands in it does not dig it deeper again.
                rut_depth_m: match (soft.get(i).copied().flatten(), state.wheels.get(i)) {
                    (Some(plan), Some(d)) => d
                        .soft
                        .sinkage_m
                        .clamp(plan.entry_m.min(plan.depth_m), plan.depth_m.max(0.0)),
                    _ => 0.0,
                },
                compaction_n: s.compaction / dt,
                ground_pressure_pa: match soft.get(i).copied().flatten() {
                    Some(plan) => plan.pressure_pa,
                    // A band's road wheel: its load over its share of the band on the ground.
                    None => self
                        .wheels
                        .get(i)
                        .and_then(|wheel| wheel.band)
                        .and_then(|b| self.bands.get(b))
                        .map_or(0.0, |band| {
                            let area = band.station_area_m2();
                            if area > 0.0 {
                                (s.normal / dt) / area
                            } else {
                                0.0
                            }
                        }),
                },
                soil_friction: soft
                    .get(i)
                    .and_then(|plan| plan.and_then(|plan| plan.soil_friction)),
                aligning_torque_nm: s.aligning / dt,
            });
            // The load the soft ground answers at the next tick: the elastic part of what the
            // tyre gave the ground over the tick (the damper's push is a motion, not a load
            // that packs it), followed at no more than [`SOFT_LOAD_RATE_N_PER_S`].
            if soft.get(i).is_some_and(|plan| plan.is_some())
                && let (Some(dynamic), Some(s)) = (state.wheels.get_mut(i), sums.get(i))
            {
                let elastic = ((s.spring + s.stop + s.bar) / dt).max(0.0);
                let step = SOFT_LOAD_RATE_N_PER_S * dt;
                let kept = dynamic.soft.load_n;
                dynamic.soft.load_n = if kept.is_finite() && step.is_finite() {
                    (kept + (elastic - kept).clamp(-step, step)).max(0.0)
                } else {
                    0.0
                };
            }
        }
        // Per band: over its road wheels' readings.
        let bands: Vec<BandTick> = self.bands.iter().map(|band| band.read(&wheels)).collect();
        let tick = VehicleTick {
            force: scale(force_sum, 1.0 / dt),
            torque: scale(torque_sum, 1.0 / dt),
            wheels,
            copy_position: p,
            copy_rotation: q,
            copy_velocity: v,
            copy_angular: w,
            drivetrain: self
                .drivetrain
                .as_ref()
                .map(|_| drivetrain_sums.read(dt, clutch.engagement)),
            bands,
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
                    wheel.spin_rad_s,
                    wheel.slip_ratio,
                    wheel.slip_angle,
                    wheel.side_speed_mps,
                    wheel.longitudinal_force_n,
                    wheel.lateral_force_n,
                    wheel.skid,
                    wheel.asked,
                    wheel.drive_torque_nm,
                    wheel.brake_torque_nm,
                    wheel.sinkage_m,
                    wheel.rut_depth_m,
                    wheel.compaction_n,
                    wheel.ground_pressure_pa,
                    wheel.aligning_torque_nm,
                ]
                .into_iter()
                .all(|c| c.is_finite())
            })
            || !tick.bands.iter().all(|band| {
                [
                    band.sprocket_mps,
                    band.slip,
                    band.load_n,
                    band.sinkage_m,
                    band.ground_pressure_pa,
                ]
                .into_iter()
                .all(f64::is_finite)
            })
            || tick.drivetrain.as_ref().is_some_and(|drivetrain| {
                ![
                    drivetrain.engine_rad_s,
                    drivetrain.engine_torque_nm,
                    drivetrain.clutch_torque_nm,
                    drivetrain.engagement,
                ]
                .into_iter()
                .all(|c| c.is_finite())
                    || !drivetrain.drive_torque_nm.iter().all(|c| c.is_finite())
            })
        {
            return Err(DynamicsError::NotFinite);
        }
        Ok(tick)
    }
}

/// What winds a band station's shear after the copy's substep: where the station touches,
/// with its axle and rolling direction, the sprocket's turn, and how the shear renews.
#[derive(Clone, Copy)]
struct BandWound {
    contact: V3,
    axle: V3,
    forward: V3,
    arm: f64,
    spin: f64,
    limits: [f64; 2],
    on: Option<Chassis>,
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
        /// The point of the plane the strut's ray meets: where a tyre-less wheel touches.
        hit: V3,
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
    /// Nothing asked of a wheel.
    const QUIET: [TyreAsk; 4] = [TyreAsk::FREE; 4];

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
            peak_friction: None,
            load_sensitivity: None,
            reference_load_n: None,
            cornering_stiffness_n_per_rad: None,
            slip_stiffness: None,
            relaxation_length_m: None,
            lateral_shape: None,
            lateral_curvature: None,
            longitudinal_shape: None,
            longitudinal_curvature: None,
            pneumatic_trail_m: None,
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
            drivetrain: None,
            brakes: None,
            steering: None,
            zones: Vec::new(),
            tracks: None,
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
            offset: [0.0; 3],
            load: [0.0; 3],
            gives: None,
            load_torque: [0.0; 3],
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
        let result = model
            .step(
                state,
                body,
                ground,
                &QUIET[..model.wheels.len()],
                GRAVITY,
                DT,
            )
            .unwrap();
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
        let tick = model
            .step(
                state,
                body,
                ground,
                &QUIET[..model.wheels.len()],
                GRAVITY,
                DT,
            )
            .unwrap();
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
            spin_rad_s: 0.0,
            slip_longitudinal: 0.0,
            slip_lateral: 0.0,
            soft: SoftState::NONE,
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
                        let tick = model
                            .step(
                                &mut state,
                                &body,
                                &ground,
                                &QUIET[..model.wheels.len()],
                                GRAVITY,
                                DT,
                            )
                            .unwrap();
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
                    .step(
                        &mut state_a,
                        &body_a,
                        &ground,
                        &QUIET[..model.wheels.len()],
                        GRAVITY,
                        DT,
                    )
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
        let tick = model
            .step(
                &mut state,
                &body,
                &ground,
                &QUIET[..model.wheels.len()],
                GRAVITY,
                DT,
            )
            .unwrap();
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

    #[test]
    fn a_load_resting_on_the_copy_sags_its_spring_by_the_load() {
        // Something of 100 kg rests on the body: the library's body feels its weight through
        // their contact, and the copy is given it as its load. The spring carries both, the
        // tyre both and the wheel, and the body lands where the copy did, so nothing is lent.
        const LOAD_KG: f64 = 100.0;
        let model = quarter(8, 6000.0, 6000.0, 220.0, 200.0);
        let mut state = model.new_state();
        let mut body = chassis(Y0, 0.0);
        body.load = [0.0, -LOAD_KG * G, 0.0];
        let ground = [flat(0.0)];
        let mut last = None;
        for _ in 0..900 {
            let tick = model
                .step(&mut state, &body, &ground, &QUIET[..1], GRAVITY, DT)
                .unwrap();
            let lent = landing(&body, &tick, GRAVITY, 4, DT);
            body.velocity = add(body.velocity, lent.linear);
            let pushed = add(tick.force, body.load);
            library(&mut body, pushed, tick.torque);
            body.velocity = sub(body.velocity, lent.linear);
            last = Some((tick, lent));
        }
        let (tick, lent) = last.unwrap();
        let carried = (M_S + LOAD_KG) * G;
        let sag = carried / K_W;
        assert!(
            (tick.wheels[0].compression_m - sag).abs() < 1.0e-3 * sag.max(1.0),
            "{} vs {sag}",
            tick.wheels[0].compression_m
        );
        assert!((tick.wheels[0].strut_force_n - carried).abs() < 0.01 * carried);
        let on_tyre = carried + M_U * G;
        assert!((tick.wheels[0].normal_force_n - on_tyre).abs() < 0.01 * on_tyre);
        // What the wheels give back is what holds the body and its load up.
        assert!((tick.force[1] - carried).abs() < 0.01 * carried);
        assert!(norm(lent.linear) < 1.0e-4, "{lent:?}");
        // The landing's own arithmetic counts the load: a body at rest under its load and
        // nothing else falls faster by the load over its mass.
        let mut still = chassis(Y0, 0.0);
        still.load = [0.0, -LOAD_KG * G, 0.0];
        let (fallen, _) = library_landing(&still, [0.0; 3], [0.0; 3], GRAVITY, 4, DT);
        let drop = 10.0 * (DT / 4.0) * (DT / 4.0) * G * (M_S + LOAD_KG) / M_S;
        assert!((Y0 - fallen[1] - drop).abs() < 1.0e-12, "{fallen:?}");
    }

    #[test]
    fn a_load_that_is_not_finite_is_refused() {
        let model = quarter(8, 6000.0, 6000.0, 220.0, 200.0);
        let mut state = model.new_state();
        let ground = [flat(0.0)];
        for bad in [f64::NAN, f64::INFINITY] {
            let mut body = chassis(Y0, 0.0);
            body.load = [0.0, bad, 0.0];
            assert!(
                model
                    .step(&mut state, &body, &ground, &QUIET[..1], GRAVITY, DT)
                    .is_err()
            );
            let mut body = chassis(Y0, 0.0);
            body.load_torque = [bad, 0.0, 0.0];
            assert!(
                model
                    .step(&mut state, &body, &ground, &QUIET[..1], GRAVITY, DT)
                    .is_err()
            );
        }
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
        let err = model.check(M_S, G, DT).unwrap_err();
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
        model.check(M_S, G, DT).unwrap();
        // A stiff spring rings on the corner.
        let stiff = wheel([0.0; 3], 5.0e6, 6000.0, 6000.0, None, 0.0);
        let model = VehicleModel::resolve(&vehicle(vec![stiff], 8, vec![]), M_S).unwrap();
        let err = model.check(M_S, G, DT).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].spring_n_per_m"));
        assert!(err.message().contains("give at most"), "{}", err.message());
        // Given for each kilogram, it is named that way.
        let mut per_kg = wheel([0.0; 3], K_W, 6000.0, 6000.0, None, 0.0);
        per_kg.spring_n_per_m = None;
        per_kg.stiffness = 10_000.0;
        let model = VehicleModel::resolve(&vehicle(vec![per_kg, per_kg], 8, vec![]), M_S).unwrap();
        let err = model.check(M_S, G, DT).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].stiffness"));
        assert!(err.message().contains("for each kilogram of the body"));
        // More substeps is the other way out.
        let mut strong = wheel([0.0; 3], K_W, 6000.0, 6000.0, None, 0.0);
        strong.rebound_n_s_per_m = Some(300_000.0);
        let model = VehicleModel::resolve(&vehicle(vec![strong], 8, vec![]), M_S).unwrap();
        let err = model.check(M_S, G, DT).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].rebound_n_s_per_m"));
        assert!(
            err.message().contains("wheel_substeps"),
            "{}",
            err.message()
        );
        let model = VehicleModel::resolve(&vehicle(vec![strong], 32, vec![]), M_S).unwrap();
        model.check(M_S, G, DT).unwrap();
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
        model.check(M_S, G, DT).unwrap();
    }

    #[test]
    fn nothing_handed_over_is_trusted() {
        let model = quarter(8, 6000.0, 6000.0, 220.0, 200.0);
        let (mut state, mut body) = resting(&model);
        let before = state.clone();
        let ground = [flat(0.0)];
        body.velocity[1] = f64::NAN;
        assert_eq!(
            model.step(
                &mut state,
                &body,
                &ground,
                &QUIET[..model.wheels.len()],
                GRAVITY,
                DT
            ),
            Err(DynamicsError::NotFinite)
        );
        assert_eq!(state, before);
        body.velocity[1] = 0.0;
        assert_eq!(
            model.step(&mut state, &body, &[], &[], GRAVITY, DT),
            Err(DynamicsError::Mismatch)
        );
        assert_eq!(
            model.step(
                &mut state,
                &body,
                &ground,
                &QUIET[..model.wheels.len()],
                GRAVITY,
                0.0
            ),
            Err(DynamicsError::NotFinite)
        );
        assert_eq!(state, before);
        // A wall is not ground.
        let wall = [Some(ContactPlane {
            point: [0.0, 0.0, 0.0],
            normal: [1.0, 0.0, 0.0],
        })];
        let tick = model
            .step(
                &mut state,
                &body,
                &wall,
                &QUIET[..model.wheels.len()],
                GRAVITY,
                DT,
            )
            .unwrap();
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
        let tick = model
            .step(
                &mut state,
                &body,
                &ground,
                &QUIET[..model.wheels.len()],
                GRAVITY,
                DT,
            )
            .unwrap();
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
    fn a_wheel_hangs_from_the_body_s_own_centre_however_far_the_copy_s_centre_is() {
        // The copy carries bodies whose centre is 2.25 m behind and 0.5 m above the body's
        // own: `offset` is the body's centre from the copy's, and a wheel whose place is
        // counted from the body's own centre hangs from the body still.
        let mut body = chassis(Y0, 0.0);
        body.offset = [0.0, -0.5, -2.25];
        let frame = wheel_frame(&body, [1.0, -0.3, 0.05], 0.0);
        assert_eq!(frame.mount, [1.0, Y0 - 0.8, -2.2]);
        assert_eq!(frame.axis, DOWN);
        // Turned a quarter about +y the offset turns with the body: z comes to -x and x to z.
        let half = core::f64::consts::FRAC_1_SQRT_2;
        body.rotation = [0.0, half, 0.0, half];
        let turned = wheel_frame(&body, [1.0, -0.3, 0.05], 0.0);
        for (got, want) in turned.mount.into_iter().zip([-2.2, Y0 - 0.8, -1.0]) {
            assert!((got - want).abs() < 1.0e-12, "{:?}", turned.mount);
        }
        // Nothing carried beyond the body: no offset, and the frame is what it was.
        let plain = chassis(Y0, 0.0);
        assert_eq!(plain.offset, [0.0; 3]);
        assert_eq!(
            wheel_frame(&plain, [1.0, -0.3, 0.05], 0.0).mount,
            [1.0, Y0 - 0.3, 0.05]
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
        // The car as it starts: at rest on its tyres, tipped by a ten-thousandth of a radian.
        let start = || {
            let (mut state, mut body) = resting(&model);
            for d in state.wheels.iter_mut() {
                *d = WheelDynamic {
                    compression_m: X_EQ,
                    rate_mps: 0.0,
                    rim_strikes: 0,
                    spin_rad_s: 0.0,
                    slip_longitudinal: 0.0,
                    slip_lateral: 0.0,
                    soft: SoftState::NONE,
                };
            }
            body.mass = 1200.0;
            body.inverse_inertia = [
                [1.0 / 1636.0, 0.0, 0.0],
                [0.0, 1.0 / 1924.0, 0.0],
                [0.0, 0.0, 1.0 / 360.0],
            ];
            body.rotation = [1.0e-4_f64.psin(), 0.0, 0.0, 1.0];
            (state, body)
        };
        let mut copy = start();
        let turn = |copy: &mut (Dynamics, Chassis), landed: bool| {
            let mut most = 0.0f64;
            for _ in 0..37 {
                for _ in 0..4 {
                    let tick = model
                        .step(
                            &mut copy.0,
                            &copy.1,
                            &ground,
                            &QUIET[..model.wheels.len()],
                            GRAVITY,
                            DT,
                        )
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
        let first = turn(&mut copy, true);
        assert!((first / 2.0e-4 - 1.0).abs() < 0.05, "{first}");
        // The loop adds nothing and takes nothing of the swing itself: what the tyres' grip
        // takes (the creep of each contact under a pitch is damped with the slip) the copy
        // alone takes just so, period by period. In the first period they agree to a part in
        // a billion; after five the landed body is within ten microns of the copy; after
        // forty, within a centimetre, for a car that bounces off the road every period
        // grows the round-off of each landing fortyfold in that time.
        let mut pure = start();
        let near = |pure: &(Dynamics, Chassis), copy: &(Dynamics, Chassis)| {
            sub(pure.1.position, copy.1.position)
                .iter()
                .any(|c| c.abs() >= 1.0e-5)
        };
        let first_pure = turn(&mut pure, false);
        assert!(
            (first_pure / first - 1.0).abs() < 1.0e-9,
            "{first_pure} vs {first}"
        );
        assert!(
            !near(&pure, &copy),
            "{:?} vs {:?}",
            pure.1.position,
            copy.1.position
        );
        let mut drifted = 0.0f64;
        for period in 1..40 {
            let landed = turn(&mut copy, true);
            let alone = turn(&mut pure, false);
            assert!(
                (alone / landed - 1.0).abs() < 0.05,
                "period {period}: {alone} vs {landed}"
            );
            if period == 4 {
                assert!(
                    !near(&pure, &copy),
                    "{:?} vs {:?}",
                    pure.1.position,
                    copy.1.position
                );
            }
            drifted = drifted.max((landed / first - 1.0).abs());
        }
        assert!(drifted < 0.25, "{drifted}");
        let apart = sub(pure.1.position, copy.1.position);
        assert!(apart.iter().all(|c| c.abs() < 1.0e-2), "{apart:?}");
    }

    /// A one-wheeled body of 600 kg that steers through a block of `inertia` and `damping`.
    fn steered(inertia_kg_m2: f64, damping_nm_s: f64, substeps: u32) -> VehicleModel {
        let mut front = wheel(
            [0.0, 0.0, -0.8],
            36_000.0,
            6000.0,
            6000.0,
            Some(220.0),
            200.0,
        );
        front.steer = true;
        // Heavy enough for the wheel's own fence to stand at one substep, and with a lengthways
        // slip spring a corner of 600 kg carries there, so that only the steering's is left to
        // refuse.
        front.wheel_mass_kg = Some(1000.0);
        front.slip_stiffness = Some(10.0);
        let mut spec = vehicle(vec![front], substeps, Vec::new());
        spec.steering = Some(gamecraft_world::Steering {
            rate_dps: 60.0,
            half_rate_mps: 10.0,
            inertia_kg_m2,
            damping_nm_s,
        });
        VehicleModel::resolve(&spec, 600.0).unwrap()
    }

    #[test]
    fn the_steering_s_numbers_are_refused_by_name_when_they_make_no_sense() {
        let refused = |inertia_kg_m2: f64, damping_nm_s: f64| {
            let mut front = wheel(
                [0.0, 0.0, -0.8],
                36_000.0,
                6000.0,
                6000.0,
                Some(220.0),
                200.0,
            );
            front.steer = true;
            let mut spec = vehicle(vec![front], 8, Vec::new());
            spec.steering = Some(gamecraft_world::Steering {
                rate_dps: 60.0,
                half_rate_mps: 10.0,
                inertia_kg_m2,
                damping_nm_s,
            });
            VehicleModel::resolve(&spec, 600.0).map(|_| ()).unwrap_err()
        };
        for (inertia, damping, field) in [
            (0.0, 200.0, "steering.inertia_kg_m2"),
            (f64::NAN, 200.0, "steering.inertia_kg_m2"),
            (4.0, -1.0, "steering.damping_nm_s"),
            (4.0, f64::INFINITY, "steering.damping_nm_s"),
        ] {
            let err = refused(inertia, damping);
            assert!(
                err.message().contains(&format!("`{field}` is")),
                "{field}: {}",
                err.message()
            );
            assert!(err.field().is_none());
        }
        // Without a block there is nothing to refuse, and no steering to move.
        assert!(
            vehicle(
                vec![wheel(
                    [0.0, 0.0, 0.0],
                    36_000.0,
                    6000.0,
                    6000.0,
                    Some(220.0),
                    200.0
                )],
                8,
                Vec::new()
            )
            .steering
            .is_none()
        );
        assert!(steered(4.0, 200.0, 8).steering.is_some());
    }

    #[test]
    fn a_steering_too_light_for_its_tyres_is_refused_naming_the_least_inertia() {
        // The default steering stands at one substep.
        let good = steered(
            gamecraft_world::limits::STEER_INERTIA_DEFAULT_KG_M2,
            gamecraft_world::limits::STEER_DAMPING_DEFAULT_NM_S,
            1,
        );
        good.check(600.0, G, DT).unwrap();
        // Too light: the damping's rate over the inertia rings first. 200 N·m·s over
        // 0.05 kg·m² needs 3.34 to stand at a sixtieth of a second.
        let light = steered(0.05, 200.0, 1);
        let err = light.check(600.0, G, DT).unwrap_err();
        assert_eq!(err.field(), Some("steering.inertia_kg_m2"));
        let message = err.message();
        assert!(
            message.contains("would ring on it at 1 substeps: give at least 3.34"),
            "{message}"
        );
        assert!(message.contains("newton-metres per radian"), "{message}");
        // With no damping the tyres' spring rings: 1072 N·m per radian (the trail of 2.5 cm
        // over 42.7 kN/rad) on 0.05 kg·m² wants three substeps, or 0.30 kg·m².
        let err = steered(0.05, 0.0, 1).check(600.0, G, DT).unwrap_err();
        assert!(
            err.message()
                .contains("give at least 0.30, or wheel_substeps 3 or more"),
            "{}",
            err.message()
        );
        steered(0.05, 0.0, 3).check(600.0, G, DT).unwrap();
        // And the advice holds: at the least inertia named, with one substep, it stands.
        steered(3.34, 200.0, 1).check(600.0, G, DT).unwrap();
    }

    #[test]
    fn a_released_steering_takes_a_step_under_the_tyres_moment_and_stays_at_its_lock() {
        let steering = steered(4.0, 200.0, 8).steering.unwrap();
        let h = DT / 8.0;
        assert_eq!(steering.max_steer_rad, 0.785);
        // Nothing asked and no damping: the rate it has carries it on.
        let free = SteeringModel {
            damping_nm_s: 0.0,
            ..steering
        };
        assert_eq!(free.after(0.1, 0.5, 0.0, h), Some((0.1 + h * 0.5, 0.5)));
        // A moment to the left against the damping: the rate takes the net moment over the
        // inertia, the angle the new rate.
        let expected = 0.5 + h * (80.0 - 200.0 * 0.5) / 4.0;
        assert_eq!(
            steering.after(0.1, 0.5, 80.0, h),
            Some((0.1 + h * expected, expected))
        );
        // The steering's friction: a moment under the stiction moves nothing that is still,
        // and one that has come back to rest is still.
        assert_eq!(steering.after(0.1, 0.0, 1.0, h), Some((0.1, 0.0)));
        assert_eq!(steering.after(0.0, 0.0, -4.0, h), Some((0.0, 0.0)));
        assert_eq!(
            steering.after(0.1, STEERING_STILL_RAD_S, 5.0, h),
            Some((0.1, 0.0))
        );
        let creeping = 0.002 + h * (5.0 - 200.0 * 0.002) / 4.0;
        assert_eq!(
            steering.after(0.1, 0.002, 5.0, h),
            Some((0.1 + h * creeping, creeping))
        );
        let pushed = 0.002 + h * (80.0 - 200.0 * 0.002) / 4.0;
        assert_eq!(
            steering.after(0.1, 0.002, 80.0, h),
            Some((0.1 + h * pushed, pushed))
        );
        // Balanced, it turns at an even rate; from rest, the moment speeds it up.
        assert_eq!(
            steering.after(0.1, 0.4, 80.0, h),
            Some((0.1 + h * 0.4, 0.4))
        );
        let rate = h * 80.0 / 4.0;
        assert_eq!(steering.after(0.0, 0.0, 80.0, h), Some((h * rate, rate)));
        // Pushed on into the lock: still there, and still.
        assert_eq!(
            steering.after(0.785 - 1.0e-9, 0.5, 0.0, h),
            Some((0.785, 0.0))
        );
        assert_eq!(steering.after(-0.785, -0.5, 0.0, h), Some((-0.785, 0.0)));
        // Inwards from the lock: on its way.
        let back = 0.3 + h * (0.0 - 200.0 * 0.3) / 4.0;
        assert_eq!(
            steering.after(-0.785, 0.3, 0.0, h),
            Some((-0.785 + h * back, back))
        );
        // A steering that cannot turn does not.
        let fixed = SteeringModel {
            max_steer_rad: 0.0,
            ..steering
        };
        assert_eq!(fixed.after(0.3, 0.5, 80.0, h), Some((0.0, 0.0)));
        // Nothing is trusted: not a time, a moment or a number of the model.
        assert_eq!(steering.after(0.1, 0.0, 0.0, 0.0), None);
        assert_eq!(steering.after(0.1, 0.0, 0.0, -h), None);
        assert_eq!(steering.after(f64::NAN, 0.0, 0.0, h), None);
        assert_eq!(steering.after(0.1, f64::NAN, 0.0, h), None);
        assert_eq!(steering.after(0.1, 0.0, f64::INFINITY, h), None);
        let broken = SteeringModel {
            inertia_kg_m2: 0.0,
            damping_nm_s: f64::NAN,
            max_steer_rad: f64::NAN,
        };
        assert_eq!(broken.after(0.1, 0.0, 0.0, h), None);
        let broken = SteeringModel {
            damping_nm_s: f64::NAN,
            ..steering
        };
        assert_eq!(broken.after(0.1, 0.0, 0.0, h), None);
        let broken = SteeringModel {
            max_steer_rad: f64::NAN,
            ..steering
        };
        assert_eq!(broken.after(0.1, 0.0, 0.0, h), None);
    }

    #[test]
    fn a_steering_let_go_of_stands_while_the_vehicle_does() {
        let model = steered(4.0, 200.0, 8);
        let (mut state, mut body) = resting(&model);
        // The tyre wound up sideways as its body settled, and pushes: rolling, the steering
        // would give way to its moment.
        state.steer_rad = 0.1;
        state.wheels[0].slip_lateral = 0.02;
        let ground = [flat(0.0)];
        let mut asks = [TyreAsk::FREE];
        asks[0].steer = 0.1;
        let step = |state: &mut Dynamics, body: &Chassis, asks: &[TyreAsk; 1]| {
            model.step_driven(
                state,
                body,
                &ground,
                asks,
                &crate::drivetrain::Drive::COAST,
                SteeringAsk::RELEASED,
                GRAVITY,
                DT,
            )
        };
        let tick = step(&mut state, &body, &asks).unwrap();
        let wheel = &tick.wheels[0];
        assert!(
            wheel.lateral_force_n.abs() > 100.0 && wheel.aligning_torque_nm > STEERING_STICTION_NM,
            "{} newton, {} newton-metres",
            wheel.lateral_force_n,
            wheel.aligning_torque_nm
        );
        assert_eq!((state.steer_rad, state.steer_rate_rad_s), (0.1, 0.0));
        // One still turning when its vehicle came to rest is still too.
        state.steer_rate_rad_s = 0.3;
        step(&mut state, &body, &asks).unwrap();
        assert_eq!((state.steer_rad, state.steer_rate_rad_s), (0.1, 0.0));
        // Rolling on, over [`STEERING_STILL_MPS`], a steering held a little off straight turns
        // back: the wheel rolls freely, at the speed of its contact, and its tyre's moment is
        // against the angle it holds. (At a tenth of a radian it is past its peak, where the
        // trail is nothing: the oracles of a steering coming home keep away from it.)
        let speed = STEERING_STILL_MPS + 3.0;
        body.velocity = [0.0, 0.0, -speed];
        state.steer_rad = 0.03;
        asks[0].steer = 0.03;
        state.wheels[0].slip_lateral = 0.0;
        state.wheels[0].spin_rad_s = speed / RADIUS;
        step(&mut state, &body, &asks).unwrap();
        assert!(
            state.steer_rad < 0.03 && state.steer_rate_rad_s < 0.0,
            "{} {}",
            state.steer_rad,
            state.steer_rate_rad_s
        );
    }
}

/// The tyre's grip of step 2 on its own: the curve, the ellipse, adhesion, the stored slip
/// and the spin.
#[cfg(test)]
mod grip_tests {
    use super::*;
    use crate::physics::{AntiRollSpec, VehicleSpec, WheelSpec};
    use gamecraft_math::Portable;

    /// A wheel of the default car, without a tyre, `grip` its grip's numbers.
    fn bare(grip: &[(&str, Option<f64>)]) -> WheelSpec {
        let mut wheel = WheelSpec {
            position: [0.0, 0.0, 0.0],
            radius: 0.35,
            rest_length: 0.3,
            stiffness: 30.0,
            damping: 5.0,
            friction_slip: 10.5,
            drive: false,
            steer: false,
            spring_n_per_m: None,
            bump_n_s_per_m: None,
            rebound_n_s_per_m: None,
            travel_m: None,
            bump_stop_m: None,
            wheel_mass_kg: None,
            tyre_pressure_kpa: None,
            tyre_width_m: None,
            tyre_sidewall_m: None,
            tyre_damping_n_s_per_m: None,
            peak_friction: None,
            load_sensitivity: None,
            reference_load_n: None,
            cornering_stiffness_n_per_rad: None,
            slip_stiffness: None,
            relaxation_length_m: None,
            lateral_shape: None,
            lateral_curvature: None,
            longitudinal_shape: None,
            longitudinal_curvature: None,
            pneumatic_trail_m: None,
        };
        for (field, value) in grip {
            match *field {
                "peak_friction" => wheel.peak_friction = *value,
                "load_sensitivity" => wheel.load_sensitivity = *value,
                "reference_load_n" => wheel.reference_load_n = *value,
                "cornering_stiffness_n_per_rad" => wheel.cornering_stiffness_n_per_rad = *value,
                "slip_stiffness" => wheel.slip_stiffness = *value,
                "relaxation_length_m" => wheel.relaxation_length_m = *value,
                "lateral_shape" => wheel.lateral_shape = *value,
                "lateral_curvature" => wheel.lateral_curvature = *value,
                "longitudinal_shape" => wheel.longitudinal_shape = *value,
                "longitudinal_curvature" => wheel.longitudinal_curvature = *value,
                "pneumatic_trail_m" => wheel.pneumatic_trail_m = *value,
                _ => {}
            }
        }
        wheel
    }

    /// A one-wheel vehicle of `wheel` on `substeps` substeps.
    fn spec(wheel: WheelSpec, substeps: u32) -> VehicleSpec {
        VehicleSpec {
            wheels: vec![wheel],
            substeps,
            anti_roll: Vec::<AntiRollSpec>::new(),
            max_steer: 0.785,
            engine_force_n: 5000.0,
            brake_force_n: 10_000.0,
            rolling_resistance: 0.015,
            drag: 0.5,
            drivetrain: None,
            brakes: None,
            steering: None,
            zones: Vec::new(),
            tracks: None,
        }
    }

    /// `wheel` resolved on a body of 300 kg.
    fn resolved(wheel: WheelSpec, substeps: u32) -> VehicleModel {
        VehicleModel::resolve(&spec(wheel, substeps), 300.0).unwrap()
    }

    /// The grip of a model's only wheel.
    fn grip_of(model: &VehicleModel) -> GripModel {
        model.wheels.first().map(|wheel| wheel.grip).unwrap()
    }

    #[test]
    fn a_brake_holds_a_wheel_by_how_little_its_rim_turns() {
        let slip = |rim_mps: f64, speed_mps: f64| ContactSlip {
            forward_mps: speed_mps,
            side_mps: 0.0,
            rim_mps,
            speed_mps,
        };
        assert_eq!(held_share(100.0, &slip(0.0, 0.0)), 1.0);
        // Half of what lets go of it, a slide or a turn: the middle of the smooth step.
        assert!((held_share(100.0, &slip(0.0, 0.25)) - 0.5).abs() < 1.0e-12);
        assert!((held_share(100.0, &slip(1.25e-5, 1.0e-4)) - 0.5).abs() < 1.0e-6);
        // A locked wheel that slides at speed, a braked one that rolls and any wheel nothing
        // brakes: not at all, exactly.
        assert_eq!(held_share(100.0, &slip(0.0, 0.5)), 0.0);
        assert_eq!(held_share(100.0, &slip(0.0, 3.0)), 0.0);
        assert_eq!(held_share(100.0, &slip(0.1, 0.1)), 0.0);
        assert_eq!(held_share(0.0, &slip(0.0, 0.0)), 0.0);
        assert_eq!(held_share(f64::NAN, &slip(0.0, 0.0)), 0.0);
        assert_eq!(held_share(100.0, &slip(f64::NAN, 1.0)), 0.0);
        assert_eq!(held_share(100.0, &slip(1.0, 0.0)), 0.0);
        // One that is not held renews all its contact; one that is, nothing while it sticks
        // and all of it at its limit.
        assert_eq!(held_renewal(0.0, [0.1, 0.1]), 1.0);
        assert_eq!(held_renewal(1.0, [0.6, 0.6]), 0.0);
        assert_eq!(held_renewal(1.0, [1.0, 0.0]), 1.0);
        let between = held_renewal(1.0, [0.95, 0.0]);
        assert!((between - 0.5).abs() < 1.0e-9, "{between}");
        assert_eq!(stored_share(-0.03, 0.06), 0.5);
        assert_eq!(stored_share(0.01, 0.0), 1.0);
    }

    #[test]
    fn a_held_tyre_steps_its_spring_backward_and_never_gains() {
        // One spring under a mass that slides along it: the backward Euler step in closed
        // form, `v' = (v + h f / m) / (1 + h c / m + h^2 k / m)` where `f` leaves the damper out.
        let (mass, damping, spring, h) = (28_000.0, 10_000.0, 1.1e8, 1.0 / 960.0);
        let mut inverse_inertia = [[0.0; 3]; 3];
        for (i, row) in inverse_inertia.iter_mut().enumerate() {
            row[i] = 1.0 / 50_000.0;
        }
        let (mut x, mut v) = (0.001_f64, 0.0_f64);
        let energy = |x: f64, v: f64| 0.5 * spring * x * x + 0.5 * mass * v * v;
        let start = energy(x, v);
        let mut before = start;
        for _ in 0..960 {
            let f = -spring * x - damping * v;
            let grip = Grips {
                arm: [0.0; 3],
                along: [1.0, 0.0, 0.0],
                speed_mps: v,
                ground_mps: 0.0,
                damping,
                spring,
            };
            let free = [[v + h * f / mass, 0.0, 0.0], [0.0; 3]];
            let (more, turns) = hold_back(&[grip], weighs_as_one(mass, inverse_inertia), free, h);
            assert_eq!(turns, [0.0; 3]);
            let closed =
                (v - h * spring * x / mass) / (1.0 + h * damping / mass + h * h * spring / mass);
            let next = v + h * (f + more[0]) / mass;
            assert!((next - closed).abs() < 1.0e-12, "{next} for {closed}");
            v = next;
            x += h * v;
            let now = energy(x, v);
            assert!(now <= before, "it gained: {before} to {now}");
            before = now;
        }
        // What a backward step takes from a spring a second is `h k / m`, and the damper `c / m`.
        let closed = start * (-(h * spring + damping) / mass).pexp();
        assert!(
            (before / closed - 1.0).abs() < 0.05,
            "{before} for {closed}"
        );
        // Two tyres of a pair across a turn, on ground that moves with the body: nothing.
        let pair = [-1.0, 1.0].map(|side| Grips {
            arm: [side, 0.0, 0.0],
            along: [0.0, 0.0, 1.0],
            speed_mps: 0.0,
            ground_mps: 0.0,
            damping,
            spring,
        });
        let (force, torque) = hold_back(
            &pair,
            weighs_as_one(mass, inverse_inertia),
            [[0.0; 3], [0.0, 0.1, 0.0]],
            h,
        );
        assert!(
            norm(force) < 1.0e-6 && torque[1] < 0.0,
            "{force:?} {torque:?}"
        );
        // What cannot be solved adds nothing.
        let nothing = ([0.0; 3], [0.0; 3]);
        assert_eq!(
            hold_back(&[], weighs_as_one(mass, inverse_inertia), [[1.0; 3]; 2], h),
            nothing
        );
        assert_eq!(
            hold_back(&pair, weighs_as_one(mass, [[0.0; 3]; 3]), [[1.0; 3]; 2], h),
            nothing
        );
        assert_eq!(
            hold_back(
                &pair,
                weighs_as_one(f64::NAN, inverse_inertia),
                [[1.0; 3]; 2],
                h
            ),
            nothing
        );
    }

    #[test]
    fn what_the_body_moved_besides_is_read_at_the_contact() {
        let place = |x: f64, turn: f64| Place {
            position: [x, 1.0, 0.0],
            rotation: [0.0, (turn / 2.0).psin(), 0.0, (turn / 2.0).pcos()],
        };
        // A turn of a thousandth about the up moves a contact two metres ahead sideways.
        let by = place(0.0, 0.0).missed(&place(0.001, 0.001), [0.001, 0.0, -2.0], 0.016);
        assert!((by[0] - (0.001 - 0.002)).abs() < 1.0e-9, "{by:?}");
        // A body at rest creeps less than this, and it winds nothing.
        let still = PLACE_STILL_MPS * 0.016 * 0.9;
        assert_eq!(
            place(0.0, 0.0).missed(&place(still, 0.0), [0.0; 3], 0.016),
            [0.0; 3]
        );
        assert_eq!(
            place(0.0, 0.0).missed(&place(f64::NAN, 0.0), [0.0; 3], 0.016),
            [0.0; 3]
        );
    }

    #[test]
    fn a_force_curve_is_the_magic_formula_with_its_slope_at_zero_and_its_peak() {
        let curve = ForceCurve::new(100.0, 200.0, 1.65, 0.0);
        assert!((curve.stiffness - 200.0 / 165.0).abs() < 1.0e-12);
        assert!((curve.slope(0.0) - 200.0).abs() < 1.0e-9);
        // By hand at 0.1: `100 sin(1.65 atan(0.121212))` = 19.77 N.
        assert!((curve.at(0.1) - 19.77).abs() < 0.01, "{}", curve.at(0.1));
        assert!((curve.at(-0.1) + curve.at(0.1)).abs() < 1.0e-12);
        // Its peak where `C atan(B x)` is a right angle.
        let at_peak = (core::f64::consts::FRAC_PI_2 / 1.65).ptan() / curve.stiffness;
        assert!((curve.at(at_peak) - 100.0).abs() < 1.0e-9);
        for step in -200..=200 {
            let x = f64::from(step) * 0.02;
            assert!(curve.at(x).abs() <= 100.0 + 1.0e-9, "{x}");
        }
        // Past its peak it gives way slowly with no curvature: 0.99 of the peak at a slip
        // of 1 and, far beyond, the sine of `C` right angles; the slope is the curve's own.
        assert!(curve.at(1.0) < curve.at(at_peak) && curve.at(1.0) > 0.98 * 100.0);
        let far = 100.0 * (1.65 * core::f64::consts::FRAC_PI_2).psin();
        assert!((curve.at(1.0e6) - far).abs() < 0.01, "{}", curve.at(1.0e6));
        assert!(curve.slope(at_peak).abs() < 1.0e-6);
        let x = 0.037;
        let by_difference = (curve.at(x + 1.0e-7) - curve.at(x - 1.0e-7)) / 2.0e-7;
        assert!((curve.slope(x) - by_difference).abs() < 1.0e-5 * 200.0);
        // With curvature the slope at zero is the same and the peak no higher.
        let bent = ForceCurve::new(100.0, 200.0, 1.65, -2.0);
        assert!((bent.slope(0.0) - 200.0).abs() < 1.0e-9);
        for step in -200..=200 {
            let x = f64::from(step) * 0.02;
            assert!(bent.at(x).abs() <= 100.0 + 1.0e-9, "{x}");
        }
        // No peak or no slope: nothing.
        assert_eq!(ForceCurve::new(0.0, 200.0, 1.65, 0.0).at(0.5), 0.0);
        assert_eq!(ForceCurve::new(100.0, 0.0, 1.65, 0.0).slope(0.5), 0.0);
    }

    #[test]
    fn a_tyre_gives_from_its_slope_to_its_peak_and_nothing_without_a_load() {
        let grip = grip_of(&resolved(bare(&[]), 8));
        assert_eq!(
            grip,
            GripModel {
                peak_friction: 1.0,
                load_sensitivity: 0.1,
                reference_load_n: 4000.0,
                cornering_stiffness_n_per_rad: 46_000.0,
                slip_stiffness: 20.0,
                relaxation_length_m: 0.2,
                lateral_shape: 1.3,
                lateral_curvature: 0.0,
                longitudinal_shape: 1.65,
                longitudinal_curvature: 0.0,
                inertia_kg_m2: WHEEL_INERTIA_SHARE * WHEEL_MASS_DEFAULT_KG * 0.35 * 0.35,
                pneumatic_trail_m: PNEUMATIC_TRAIL_SHARE * 0.35,
            }
        );
        // Lengthways: the slope is `slip_stiffness x load`, the peak the friction x load.
        let along = grip.longitudinal_curve(3000.0);
        assert!((along.slope(0.0) - 60_000.0).abs() < 1.0e-6);
        assert!((along.peak_n - 3075.0).abs() < 1.0e-9, "{}", along.peak_n);
        assert!((grip.longitudinal_curve(4000.0).peak_n - 7200.0 / 1.8).abs() < 1.0e-9);
        assert!((grip.longitudinal_curve(8000.0).peak_n - 7200.0).abs() < 1.0e-9);
        // Sideways: the cornering stiffness is greatest at the reference load.
        assert!((grip.cornering_stiffness_n(4000.0) - 46_000.0).abs() < 1.0e-6);
        assert!((grip.cornering_stiffness_n(2000.0) - 36_800.0).abs() < 1.0e-6);
        assert!((grip.cornering_stiffness_n(8000.0) - 36_800.0).abs() < 1.0e-6);
        let across = grip.lateral_curve(4000.0);
        assert!((across.slope(0.0) - 46_000.0).abs() < 1.0e-6);
        assert!((across.peak_n - 4000.0).abs() < 1.0e-9);
        // A curve is near its peak before the adhesion limit ends (twice the linear slip:
        // 0.1 lengthways, 0.17 sideways), so adhesion reaches the peak.
        assert!(along.at(0.1) > 0.9 * along.peak_n);
        assert!(across.at(0.17) > 0.95 * across.peak_n);
        // Without a load, nothing, whatever the slip.
        let sliding = ContactSlip {
            forward_mps: 10.0,
            side_mps: 5.0,
            rim_mps: 0.0,
            speed_mps: 11.18,
        };
        let gave = grip.force(0.0, 0.3, [0.05, 0.05], &sliding);
        assert_eq!((gave.longitudinal_n, gave.lateral_n), (0.0, 0.0));
        assert_eq!(gave.kept, 1.0);
    }

    #[test]
    fn a_tyre_that_adheres_follows_its_stored_slip_and_one_that_slides_the_moment_s() {
        let grip = grip_of(&resolved(bare(&[]), 8));
        let rolling = ContactSlip {
            forward_mps: 10.0,
            side_mps: 0.0,
            rim_mps: 10.0,
            speed_mps: 10.0,
        };
        // Rolling at 10 m/s with a slip of 0.05 stored: the curve's force at it.
        let gave = grip.force(4000.0, 0.3, [0.05, 0.0], &rolling);
        assert_eq!(gave.adhesion_longitudinal, 1.0);
        assert!((gave.longitudinal_n - grip.longitudinal_curve(4000.0).at(0.05)).abs() < 1.0e-9);
        assert_eq!(gave.lateral_n, 0.0);
        assert_eq!(gave.kept, 1.0);
        // A locked wheel at 10 m/s slides: the force is the curve's at a slip of -1, which
        // is 0.63 of its peak.
        let locked = ContactSlip {
            rim_mps: 0.0,
            ..rolling
        };
        let gave = grip.force(4000.0, 0.3, [0.05, 0.0], &locked);
        assert_eq!(gave.adhesion_longitudinal, 0.0);
        assert!((gave.slip_ratio + 1.0).abs() < 1.0e-12);
        let slide = grip.longitudinal_curve(4000.0).at(-1.0);
        assert!((gave.longitudinal_n - slide).abs() < 1.0e-9);
        assert!((slide / -4000.0 - 0.63).abs() < 0.01, "{slide}");
        assert!((gave.kept - 0.63).abs() < 0.01);
        // Sideways the same: a contact that slides at 30 degrees has left the adhesion
        // limit and gives the curve's at that angle, to its left.
        let drifting = ContactSlip {
            forward_mps: 10.0,
            side_mps: 11.18 * 0.5,
            rim_mps: 10.0,
            speed_mps: 11.18,
        };
        let gave = grip.force(4000.0, 0.3, [0.0, 0.05], &drifting);
        assert_eq!(gave.adhesion_lateral, 0.0);
        assert!((gave.lateral_n - grip.lateral_curve(4000.0).at(0.5)).abs() < 1.0e-9);
        assert!(gave.slip_tangent < -0.49 && gave.slip_tangent > -0.51);
        // The slip velocity of an adhering contact is damped.
        let creeping = ContactSlip {
            rim_mps: 10.02,
            ..rolling
        };
        let gave = grip.force(4000.0, 0.3, [0.0, 0.0], &creeping);
        let damping = SLIP_DAMPING_N_S_PER_M / (11.0_f64 * 11.0);
        assert!((gave.longitudinal_n - damping * 0.02).abs() < 1.0e-9);
        assert!((gave.spin_damping - damping * 0.3).abs() < 1.0e-9);
    }

    #[test]
    fn two_forces_that_ask_more_than_the_ellipse_are_scaled_onto_it() {
        let grip = grip_of(&resolved(bare(&[]), 8));
        // Braking near the peak while sliding sideways well past the adhesion limit.
        let slip = ContactSlip {
            forward_mps: 10.0,
            side_mps: -5.0,
            rim_mps: 10.0,
            speed_mps: 125.0_f64.sqrt(),
        };
        let gave = grip.force(4000.0, 0.3, [-0.08, 0.0], &slip);
        assert!(gave.asked > 1.1, "{}", gave.asked);
        let share_x = gave.longitudinal_n / 4000.0;
        let share_y = gave.lateral_n / 4000.0;
        let on_it = share_x * share_x + share_y * share_y;
        assert!((on_it - 1.0).abs() < 1.0e-12, "{on_it}");
        assert!(
            (gave.kept - 1.0 / gave.asked).abs() < 5.0e-3,
            "{}",
            gave.kept
        );
        // Both shrink by the same share, and so keep their direction.
        let asked_x = grip.longitudinal_curve(4000.0).at(-0.08);
        let asked_y = grip.lateral_curve(4000.0).at(gave.slip_tangent);
        assert!(
            (gave.longitudinal_n / asked_x + gave.lateral_n / asked_y).abs() < 1.0e-9,
            "{} {} {} {} tangent {} asked {}",
            gave.longitudinal_n,
            asked_x,
            gave.lateral_n,
            asked_y,
            gave.slip_tangent,
            gave.asked
        );
        // Within the ellipse nothing is scaled.
        let slip = ContactSlip {
            forward_mps: 10.0,
            side_mps: -0.1,
            rim_mps: 9.9,
            speed_mps: 10.0,
        };
        let gave = grip.force(4000.0, 0.3, [0.0, 0.0], &slip);
        assert!(gave.asked < 0.01, "{}", gave.asked);
        assert_eq!(gave.kept, 1.0);
    }

    #[test]
    fn the_stored_slip_winds_up_with_the_slip_velocity_and_relaxes_as_the_tyre_rolls() {
        // At a standstill the contact is a spring: `h / relaxation` of the slip velocity.
        let wound = stored_slip(0.0, 0.1, 0.0, 0.2, 1.0 / 480.0, 1.0);
        assert!(
            (wound - 0.1 * (1.0 / 480.0) / 0.2).abs() < 1.0e-15,
            "{wound}"
        );
        // Rolling: the closed form of `dx = (s - u x) / relaxation`, to the last bit.
        for (x0, s, u) in [(0.03, 0.2, 10.0), (0.0, -0.5, 3.0), (0.1, 0.01, 0.3)] {
            let h = 1.0 / 480.0;
            let decay = (-(u * h / 0.2)).pexp();
            let closed = x0 * decay + (s / u) * (1.0 - decay);
            let found = stored_slip(x0, s, u, 0.2, h, 1.0);
            assert!(
                (found - closed).abs() < 1.0e-12 * closed.abs().max(1.0),
                "{found} {closed}"
            );
        }
        // A tyre that rolls on at a steady slip velocity stores that slip: the fixed point.
        for u in [1.0, 5.0, 30.0] {
            let x = 0.03;
            let found = stored_slip(x, u * x, u, 0.2, 1.0 / 480.0, 1.0);
            assert!((found - x).abs() < 1.0e-13, "{found} at {u}");
        }
        // Stored no further than the adhesion limit.
        assert_eq!(stored_slip(0.0, 5.0, 0.0, 0.2, 0.1, 0.1), 0.1);
        assert_eq!(stored_slip(0.0, -5.0, 0.0, 0.2, 0.1, 0.1), -0.1);
        // A contact that stands still does not wind up: the noise of a resting car is not
        // a slip.
        assert_eq!(stored_slip(0.02, 1.0e-9, 0.0, 0.2, 0.1, 1.0), 0.02);
    }

    #[test]
    fn the_brake_stops_a_wheel_s_spin_and_never_reverses_it() {
        let h = 1.0 / 480.0;
        let free = Turning {
            drive_torque_nm: 0.0,
            force_n: 0.0,
            arm_m: 0.3,
            brake_torque_nm: 0.0,
            spin_damping: 0.0,
        };
        // The engine turns it: `T h / I`.
        let driven = spin_after(
            0.0,
            h,
            3.0,
            &Turning {
                drive_torque_nm: 300.0,
                ..free
            },
        );
        assert!((driven - 300.0 * h / 3.0).abs() < 1.0e-12);
        // A brake larger than what stops it in the substep leaves it at rest, never
        // turning backwards; a smaller one takes its share.
        for spin in [5.0, -5.0] {
            assert_eq!(
                spin_after(
                    spin,
                    h,
                    3.0,
                    &Turning {
                        brake_torque_nm: 10_000.0,
                        ..free
                    }
                ),
                0.0
            );
        }
        let slowed = spin_after(
            5.0,
            h,
            3.0,
            &Turning {
                brake_torque_nm: 10.0,
                ..free
            },
        );
        assert!((slowed - (5.0 - 10.0 * h / 3.0)).abs() < 1.0e-12);
        // A tyre's damping taken at the end of the substep is stable at any size, and
        // still turns with the engine.
        let damped = spin_after(
            5.0,
            h,
            3.0,
            &Turning {
                drive_torque_nm: 300.0,
                spin_damping: 1.0e12,
                ..free
            },
        );
        assert!(
            damped.is_finite() && damped.abs() <= 5.0 + 1.0e-9,
            "{damped}"
        );
        let still = spin_after(
            5.0,
            h,
            3.0,
            &Turning {
                drive_torque_nm: 0.0,
                spin_damping: 1.0e12,
                ..free
            },
        );
        assert!((still - 5.0).abs() < 1.0e-9);
        // The rim never turns faster than the cap over the ground.
        let fast = spin_after(
            0.0,
            h,
            0.001,
            &Turning {
                drive_torque_nm: 1.0e9,
                ..free
            },
        );
        assert!((fast * 0.3 - RIM_SPEED_MAX_MPS).abs() < 1.0e-6);
    }

    #[test]
    fn a_grip_number_out_of_its_range_is_refused_by_name_with_the_nearest_valid_value() {
        let refused = |grip: &[(&str, Option<f64>)]| {
            VehicleModel::resolve(&spec(bare(grip), 8), 300.0)
                .map(|_| ())
                .unwrap_err()
        };
        let err = refused(&[("peak_friction", Some(0.0))]);
        assert!(
            err.message().contains("`wheels[0].peak_friction` is 0"),
            "{}",
            err.message()
        );
        assert!(
            err.message().contains("from 0.01 to 5"),
            "{}",
            err.message()
        );
        for (field, value) in [
            ("lateral_shape", 2.5),
            ("load_sensitivity", -0.1),
            ("relaxation_length_m", f64::NAN),
            ("longitudinal_curvature", 1.0),
            ("reference_load_n", -1.0),
            ("cornering_stiffness_n_per_rad", 0.0),
            ("pneumatic_trail_m", 6.0),
            ("pneumatic_trail_m", -0.1),
        ] {
            let err = refused(&[(field, Some(value))]);
            assert!(
                err.message().contains(&format!("`wheels[0].{field}`")),
                "{}",
                err.message()
            );
            assert!(err.message().contains("must be"), "{}", err.message());
        }
        // In range, each is taken as given.
        let grip = grip_of(&resolved(
            bare(&[
                ("peak_friction", Some(1.2)),
                ("load_sensitivity", Some(0.0)),
                ("reference_load_n", Some(3000.0)),
                ("cornering_stiffness_n_per_rad", Some(50_000.0)),
                ("slip_stiffness", Some(15.0)),
                ("relaxation_length_m", Some(0.3)),
                ("lateral_shape", Some(1.4)),
                ("lateral_curvature", Some(-1.0)),
                ("longitudinal_shape", Some(1.5)),
                ("longitudinal_curvature", Some(0.5)),
                ("pneumatic_trail_m", Some(0.06)),
            ]),
            8,
        ));
        assert_eq!(
            grip,
            GripModel {
                peak_friction: 1.2,
                load_sensitivity: 0.0,
                reference_load_n: 3000.0,
                cornering_stiffness_n_per_rad: 50_000.0,
                slip_stiffness: 15.0,
                relaxation_length_m: 0.3,
                lateral_shape: 1.4,
                lateral_curvature: -1.0,
                longitudinal_shape: 1.5,
                longitudinal_curvature: 0.5,
                inertia_kg_m2: WHEEL_INERTIA_SHARE * WHEEL_MASS_DEFAULT_KG * 0.35 * 0.35,
                pneumatic_trail_m: 0.06,
            }
        );
        // Left out, the trail is the share of the radius; none given is none, a tyre whose
        // steering does not align itself, and not an error.
        assert!(
            (grip_of(&resolved(bare(&[]), 8)).pneumatic_trail_m - PNEUMATIC_TRAIL_SHARE * 0.35)
                .abs()
                < 1.0e-12
        );
        assert_eq!(
            grip_of(&resolved(bare(&[("pneumatic_trail_m", Some(0.0))]), 8)).pneumatic_trail_m,
            0.0
        );
    }

    #[test]
    fn a_slip_spring_too_stiff_for_its_wheel_is_refused_naming_the_number_and_the_way_out() {
        // `slip_stiffness` 500 on the default wheel: its stored slip is a spring on the
        // wheel's spin that would ring at 8 substeps; at 32 it is stepped.
        let stiff = |substeps| resolved(bare(&[("slip_stiffness", Some(500.0))]), substeps);
        let err = stiff(8).check(300.0, 9.81, 1.0 / 60.0).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].slip_stiffness"));
        assert!(
            err.message().contains("would ring on the wheel's spin"),
            "{}",
            err.message()
        );
        assert!(err.message().contains("at most "), "{}", err.message());
        assert!(
            err.message().contains("or wheel_substeps"),
            "{}",
            err.message()
        );
        assert!(stiff(32).check(300.0, 9.81, 1.0 / 60.0).is_ok());
        // Sideways: a relaxation length of a centimetre under a cornering stiffness of
        // 1e7 rings on the corner; the sentence names the stiffness and the length.
        let across = resolved(
            bare(&[
                ("relaxation_length_m", Some(0.01)),
                ("cornering_stiffness_n_per_rad", Some(1.0e7)),
            ]),
            8,
        );
        let err = across.check(300.0, 9.81, 1.0 / 60.0).unwrap_err();
        assert_eq!(err.field(), Some("wheels[0].cornering_stiffness_n_per_rad"));
        assert!(
            err.message().contains("relaxation_length_m"),
            "{}",
            err.message()
        );
        // A world without gravity has no load on its tyres, and so no spring to ring.
        assert!(across.check(300.0, 0.0, 1.0 / 60.0).is_ok());
        // The default car is fine, well inside.
        assert!(
            resolved(bare(&[]), 8)
                .check(300.0, 9.81, 1.0 / 60.0)
                .is_ok()
        );
    }

    #[test]
    fn a_wheel_the_handbrake_holds_at_a_standstill_slides_as_a_whole() {
        let grip = grip_of(&resolved(bare(&[]), 8));
        // A wheel locked, sliding forward at 10 m/s with a metre a second of that sideways,
        // its slip stored as it would be in a steady slide.
        let locked = ContactSlip {
            forward_mps: 10.0,
            side_mps: 1.0,
            rim_mps: 0.0,
            speed_mps: 101.0f64.sqrt(),
        };
        let stored = [0.0, -1.0 / 101.0f64.sqrt()];
        let plain = grip.force_keeping(4000.0, 0.3, stored, &locked, None, 0.0);
        let held = grip.force_keeping(4000.0, 0.3, stored, &locked, None, 1.0);
        // Step 2's ellipse leaves the locked wheel 0.79 of its load to hold a turn with.
        assert!(
            (plain.lateral_n / 4000.0 - 0.79).abs() < 0.01,
            "{}",
            plain.lateral_n
        );
        // The sliding contact has the friction of a slide along the way it slides: a tenth
        // of 0.95 of the load, and its sideways adhesion reads as none.
        assert!(
            (held.lateral_n / 4000.0 - 0.094).abs() < 0.002,
            "{}",
            held.lateral_n
        );
        assert_eq!((plain.adhesion_lateral, held.adhesion_lateral), (1.0, 0.0));
        assert!(held.kept < plain.kept, "{} {}", held.kept, plain.kept);
        // Its braking force is the curve's own: nothing of the ellipse is spent sideways.
        assert!(
            plain.asked > 1.0 && held.asked < 1.0,
            "{} {}",
            plain.asked,
            held.asked
        );
        assert!(
            (held.longitudinal_n - plain.longitudinal_n).abs() < 0.03 * 4000.0,
            "{} {}",
            held.longitudinal_n,
            plain.longitudinal_n
        );
        assert_eq!(held.slip_ratio, plain.slip_ratio);
        // Sliding sideways as a whole it keeps what it had.
        let sideways = ContactSlip {
            forward_mps: 0.0,
            side_mps: 3.0,
            rim_mps: 0.0,
            speed_mps: 3.0,
        };
        let plain = grip.force(4000.0, 0.3, [0.0, -1.0], &sideways);
        let held = grip.force_keeping(4000.0, 0.3, [0.0, -1.0], &sideways, None, 1.0);
        assert!(
            (held.lateral_n - plain.lateral_n).abs() < 1.0e-9,
            "{held:?}"
        );
        assert!((held.lateral_n - 3790.0).abs() < 10.0, "{}", held.lateral_n);
        // Between locked and rolling, and between a creep and a slide, it passes smoothly.
        let at = |forward_mps: f64, side_mps: f64, rim_mps: f64| {
            let slip = ContactSlip {
                forward_mps,
                side_mps,
                rim_mps,
                speed_mps: (forward_mps * forward_mps + side_mps * side_mps).sqrt(),
            };
            grip.force_keeping(4000.0, 0.3, stored, &slip, None, 1.0)
                .adhesion_lateral
        };
        assert_eq!(at(10.0, 1.0, 0.0), 0.0);
        assert!((at(10.0, 1.0, 1.25) - 0.5).abs() < 0.01);
        assert!(at(10.0, 1.0, 2.5) > 0.999 && at(10.0, 1.0, 2.5) < 1.0);
        assert_eq!(at(10.0, 1.0, 10.0), 1.0);
        assert!((at(0.0, 0.2, 0.0) - 0.61).abs() < 0.01);
        assert_eq!(at(0.0, 0.0, 0.0), 1.0);
        // A wheel the handbrake does not hold is step 2's tyre, to the bit, locked or not.
        for slip in [&locked, &sideways] {
            assert_eq!(
                grip.force(4000.0, 0.3, stored, slip),
                grip.force_keeping(4000.0, 0.3, stored, slip, None, 0.0)
            );
        }
        assert_eq!(
            grip.force_keeping(4000.0, 0.3, stored, &locked, None, f64::NAN),
            grip.force_keeping(4000.0, 0.3, stored, &locked, None, 0.0)
        );
        assert_eq!(
            grip.force_keeping(4000.0, 0.3, stored, &locked, None, -1.0),
            grip.force_keeping(4000.0, 0.3, stored, &locked, None, 0.0)
        );
        // Nothing given that is not finite makes anything of it.
        let broken = ContactSlip {
            forward_mps: f64::NAN,
            side_mps: 1.0,
            rim_mps: 0.0,
            speed_mps: f64::NAN,
        };
        let gave = grip.force_keeping(4000.0, 0.3, stored, &broken, None, 1.0);
        assert_eq!(gave.adhesion_lateral, 0.0);
        assert_eq!(locked_share(0.0, f64::NAN, 10.0), 0.0);
        assert_eq!(locked_share(f64::NAN, 10.0, 10.0), 0.0);
        assert_eq!(locked_share(0.0, 0.0, 10.0), 0.0);
        assert_eq!(locked_share(0.0, 10.0, f64::NAN), 0.0);
        assert_eq!(locked_share(0.0, 10.0, 10.0), 1.0);
        assert_eq!(locked_share(-0.0, 10.0, 10.0), 1.0);
        // A contact that stands, or only jitters as a standing car's does, slides as a
        // locked one not at all, exactly: the spring's force is the tyre's, to the bit.
        assert_eq!(locked_share(0.0, 10.0, 0.0), 0.0);
        assert_eq!(locked_share(0.0, 10.0, 1.0e-9), 0.0);
        assert_eq!(locked_share(0.0, 10.0, LOCKED_SLIDE_STILL_MPS * 0.5), 0.0);
        let standing = ContactSlip {
            forward_mps: 1.0e-9,
            side_mps: -2.0e-9,
            rim_mps: 0.0,
            speed_mps: 0.0,
        };
        assert_eq!(
            grip.force_keeping(4000.0, 0.3, stored, &standing, None, 1.0),
            grip.force_keeping(4000.0, 0.3, stored, &standing, None, 0.0),
            "a wheel the handbrake holds at a standstill is step 2's tyre, to the bit"
        );
    }
}

#[cfg(test)]
mod soft_tests {
    use super::*;

    /// The default car's wheel: a 1200 kg car on four wheels of 0.205 m by 0.7 m, at 220 kPa.
    const W: f64 = 1200.0 * 9.81 / 4.0;
    const B: f64 = 0.205;
    const D: f64 = 0.7;

    fn sink(soil: SoftGround, load_n: f64, width_m: f64, pressure_kpa: f64) -> Sinkage {
        sinkage(
            load_n,
            width_m,
            D,
            pressure_kpa * 1000.0,
            carcass_pressure_pa(load_n, D),
            soil.modulus_pa(width_m),
            soil.n,
        )
    }

    #[test]
    fn the_engine_s_grounds_sink_the_default_car_as_the_table_says() {
        let near =
            |found: f64, want: f64| assert!((found - want).abs() < 2.0e-4, "{found} vs {want}");
        let near_kpa = |found: f64, want: f64| {
            assert!((found - want).abs() < 0.05, "{found} kPa vs {want}");
        };
        // Dry sand: 8 cm, the ground carrying 95.6 kPa at the bottom of the rut.
        let sand = sink(SoftGround::SAND, W, B, 220.0);
        near(sand.depth_m, 0.0803);
        assert!(!sand.flat);
        near_kpa(sand.pressure_pa / 1000.0, 95.63);
        // A damp loam: 2.9 cm, the ground carrying 130.5 kPa at the bottom of the rut; a
        // saturated loam: 20.6 cm, to the wheel's shoulder.
        let mud = sink(SoftGround::MUD, W, B, 220.0);
        near(mud.depth_m, 0.0294);
        assert!(!mud.flat);
        near_kpa(mud.pressure_pa / 1000.0, 130.51);
        near(sink(SoftGround::DEEP_MUD, W, B, 220.0).depth_m, 0.2057);
        // A firm tilled loam: 1.5 cm.
        near(
            sink(SoftGround::PLOUGHED_FIELD, W, B, 220.0).depth_m,
            0.0151,
        );
        // A snow road: 2.3 cm, and there the tyre flattens.
        let snow = sink(SoftGround::SNOW, W, B, 220.0);
        near(snow.depth_m, 0.0234);
        assert!(snow.flat);
        near_kpa(snow.pressure_pa / 1000.0, 220.27);
    }

    #[test]
    fn a_lower_pressure_lowers_the_sinkage_only_where_the_tyre_is_the_softer() {
        // On snow the tyre flattens: half the pressure sinks 35 % less.
        let full = sink(SoftGround::SNOW, W, B, 220.0);
        let half = sink(SoftGround::SNOW, W, B, 110.0);
        assert!(
            half.depth_m < 0.7 * full.depth_m,
            "{} {}",
            full.depth_m,
            half.depth_m
        );
        // On sand and in deep mud the tyre stays round at either pressure, well over what the
        // ground bears: the same rut, the ground's and the load's, not the tyre's.
        for soil in [SoftGround::SAND, SoftGround::DEEP_MUD] {
            let full = sink(soil, W, B, 220.0);
            let half = sink(soil, W, B, 110.0);
            assert!(!full.flat && !half.flat, "{soil:?}");
            assert_eq!(full.depth_m, half.depth_m, "{soil:?}");
        }
        // On the mud the tyre is round at 220 kPa and flattens at 110 kPa, below what the
        // ground bears (122 kPa): there it sinks less.
        let full = sink(SoftGround::MUD, W, B, 220.0);
        let half = sink(SoftGround::MUD, W, B, 110.0);
        assert!(!full.flat && half.flat, "{full:?} {half:?}");
        assert!(half.depth_m < full.depth_m, "{full:?} {half:?}");
        // A 3 t vehicle on the mud: flattened at either pressure, since the ground bears less
        // than a tyre carries under that load (6.2 cm at 220 kPa), and half the pressure sinks
        // 2.3 cm: under a heavier vehicle the pressure reaches further.
        let heavy = 3000.0 * 9.81 / 4.0;
        let full = sink(SoftGround::MUD, heavy, B, 220.0);
        let half = sink(SoftGround::MUD, heavy, B, 110.0);
        assert!(full.flat && half.flat);
        assert!(
            full.depth_m > 0.06 && half.depth_m < 0.03,
            "{full:?} {half:?}"
        );
    }

    #[test]
    fn a_narrow_tyre_and_a_heavier_load_sink_deeper() {
        let wide = sink(SoftGround::MUD, W, B, 220.0);
        let narrow = sink(SoftGround::MUD, W, 0.1, 220.0);
        assert!(
            narrow.depth_m > 1.5 * wide.depth_m,
            "{} {}",
            wide.depth_m,
            narrow.depth_m
        );
        let heavy = sink(SoftGround::DEEP_MUD, 2.0 * W, B, 220.0);
        assert!(heavy.depth_m > sink(SoftGround::DEEP_MUD, W, B, 220.0).depth_m);
    }

    #[test]
    fn only_new_depth_is_paid_for() {
        let mud = SoftGround::MUD;
        let modulus = mud.modulus_pa(B);
        let full = compaction_n(0.0294, 0.0, B, modulus, mud.n, 130_500.0, false);
        // `b k' z^(n+1) / (n+1)` of a 2.9 cm rut: about 460 N.
        assert!((full - 462.8).abs() < 2.5, "{full}");
        // The same depth in a rut that was already that deep: nothing.
        assert_eq!(
            compaction_n(0.0294, 0.0294, B, modulus, mud.n, 130_500.0, false),
            0.0
        );
        // Falling into a deeper rut: nothing.
        assert_eq!(
            compaction_n(0.02, 0.2, B, modulus, mud.n, 125_000.0, false),
            0.0
        );
        // Deeper than the rut it came into: the difference.
        let more = compaction_n(0.04, 0.0272, B, modulus, mud.n, 125_000.0, false);
        assert!(more > 0.0 && more < full, "{more}");
        // A tyre that flattens compacts `b p z`.
        let flat = compaction_n(0.02, 0.0, B, modulus, 1.6, 220_000.0, true);
        assert!((flat - B * 220_000.0 * 0.02).abs() < 1e-9, "{flat}");
        // Nothing hostile is a force.
        assert_eq!(
            compaction_n(f64::NAN, 0.0, B, modulus, 0.5, 1.0, false),
            0.0
        );
        assert_eq!(
            compaction_n(0.1, f64::NAN, B, modulus, 0.5, 1.0, false),
            0.0
        );
        assert_eq!(compaction_n(0.1, 0.0, 0.0, modulus, 0.5, 1.0, false), 0.0);
        assert_eq!(compaction_n(0.1, 0.0, B, f64::NAN, 0.5, 1.0, false), 0.0);
    }

    #[test]
    fn the_soil_leaves_less_grip_the_harder_the_tyre_presses_on_it() {
        let mud = SoftGround::MUD;
        // `c / p + tan(phi)`: 1.72 kPa over 130.5 kPa and 29 degrees.
        let soft = soil_friction(mud, 130_500.0).unwrap();
        assert!((soft - (1720.0 / 130_500.0 + 29.0_f64.to_radians().ptan())).abs() < 1e-12);
        // A narrow tyre in a deeper rut, at 164 kPa: less cohesion over the pressure.
        let hard = soil_friction(mud, 164_000.0).unwrap();
        assert!(hard < soft);
        // Dry sand: its angle is everything.
        assert!(soil_friction(SoftGround::SAND, 96_000.0).unwrap() > 0.5);
        assert_eq!(soil_friction(mud, 0.0), None);
        assert_eq!(soil_friction(mud, f64::NAN), None);
    }

    #[test]
    fn the_soil_s_shear_grows_with_the_slip_to_its_full_strength() {
        assert_eq!(shear_share(0.0), 0.0);
        assert_eq!(shear_share(-1.0), 0.0);
        assert_eq!(shear_share(f64::NAN), 0.0);
        assert!((shear_share(1.0e-4) - 5.0e-5).abs() < 1.0e-8);
        assert!((shear_share(1.0) - (1.0 - (1.0 - (-1.0_f64).pexp()))).abs() < 1.0e-12);
        assert!((shear_share(1.0e6) - 1.0).abs() < 1.0e-5);
        // Full slip: 93 % of the strength; a third: 78 %; a twentieth: under a third.
        let full = shear_share(SOIL_SHEAR_RATIO);
        assert!(full > 0.93 && full < 0.94, "{full}");
        assert!(shear_share(SOIL_SHEAR_RATIO * 0.3) > 0.75);
        assert!(shear_share(SOIL_SHEAR_RATIO * 0.05) < 0.3);
    }

    #[test]
    fn nothing_hostile_sinks_anything() {
        for (load, width, diameter, inflation, modulus, n) in [
            (0.0, B, D, 220_000.0, 1.0e6, 0.5),
            (W, 0.0, D, 220_000.0, 1.0e6, 0.5),
            (W, B, 0.0, 220_000.0, 1.0e6, 0.5),
            (W, B, D, f64::NAN, 1.0e6, 0.5),
            (W, B, D, 220_000.0, 0.0, 0.5),
            (W, B, D, 220_000.0, 1.0e6, 0.0),
            (W, B, D, 220_000.0, 1.0e6, 3.0),
            (f64::NAN, B, D, 220_000.0, 1.0e6, 0.5),
        ] {
            assert_eq!(
                sinkage(load, width, diameter, inflation, 0.0, modulus, n),
                Sinkage::NONE
            );
        }
        assert_eq!(carcass_pressure_pa(0.0, D), 0.0);
        assert!((carcass_pressure_pa(W, D) - 270.8).abs() < 0.2);
        assert!(!SoftState::NONE.is_kept());
        assert!(
            SoftState {
                sinkage_m: 0.0,
                rut: Some(([0, 0], 0.0)),
                fresh_m: 0.0,
                load_n: 0.0
            }
            .is_kept()
        );
        assert!(
            SoftState {
                sinkage_m: 0.01,
                rut: None,
                fresh_m: 0.0,
                load_n: 0.0
            }
            .is_kept()
        );
    }
}
