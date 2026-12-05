//! A vehicle of a rigid body: the `vehicle` component, which has the entity's body roll on
//! wheels that are data (`docs/design/physics.md`, *Vehicles*).
//!
//! The component is `{"type": "vehicle", "wheels": [...], ...}`: each wheel stands at a
//! `position` in the entity's own frame and hangs on a spring of a rest length, a stiffness
//! and a damping; a wheel `drive`n by the engine takes a share of `engine_force_n`, a wheel
//! that `steer`s turns by up to `max_steer_deg`. What a driver asks (`throttle`, `steer`,
//! `brake`) is an input record of the simulation ([`gamecraft_sim`]'s `sim.input`), not
//! document data. The entity must have a `body` component: the vehicle is that body, on its
//! wheels.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    MAX_COORDINATE_M, VEHICLE_BRAKE_FORCE_DEFAULT_N, VEHICLE_DRAG_DEFAULT, VEHICLE_DRAG_MAX,
    VEHICLE_ENGINE_FORCE_DEFAULT_N, VEHICLE_FORCE_MAX_N, VEHICLE_MAX_STEER_DEFAULT_DEG,
    VEHICLE_MAX_STEER_LIMIT_DEG, VEHICLE_ROLLING_RESISTANCE_DEFAULT, VEHICLE_WHEELS_MAX,
    WHEEL_DAMPING_DEFAULT, WHEEL_DAMPING_MAX, WHEEL_FRICTION_SLIP_DEFAULT, WHEEL_FRICTION_SLIP_MAX,
    WHEEL_RADIUS_DEFAULT_M, WHEEL_RADIUS_MAX_M, WHEEL_RADIUS_MIN_M, WHEEL_STIFFNESS_DEFAULT,
    WHEEL_STIFFNESS_MAX, WHEEL_SUSPENSION_DEFAULT_M, WHEEL_SUSPENSION_MAX_M,
    WHEEL_SUSPENSION_MIN_M,
};
use serde::{Deserialize, Serialize};

/// A wheel of a vehicle: where it hangs on the entity's body, and how its spring and its tyre
/// behave. It has no collider of its own: the physics casts a ray down from `position` each
/// tick, and the spring holds the body over whatever the ray meets.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wheel {
    /// Where the wheel hangs, in the entity's own frame: metres from its base along its own
    /// axes. The ray of the suspension starts there and goes down the entity's own y; a
    /// wheel on the bottom face of a body has y 0 here. Required.
    pub position: [f64; 3],
    /// The wheel's radius, metres, [`WHEEL_RADIUS_MIN_M`] to [`WHEEL_RADIUS_MAX_M`]. Left out:
    /// [`WHEEL_RADIUS_DEFAULT_M`]. Written only when not the default.
    #[serde(default = "default_radius", skip_serializing_if = "is_default_radius")]
    pub radius_m: f64,
    /// The rest length of its suspension, metres, [`WHEEL_SUSPENSION_MIN_M`] to
    /// [`WHEEL_SUSPENSION_MAX_M`]: how far the spring reaches below `position` when nothing
    /// loads it. The spring travels as far again before it is fully compressed or fully
    /// extended. Left out: [`WHEEL_SUSPENSION_DEFAULT_M`]. Written only when not the default.
    #[serde(
        default = "default_suspension",
        skip_serializing_if = "is_default_suspension"
    )]
    pub suspension_m: f64,
    /// How stiff the spring is: the force it pushes with, per metre it is compressed, for
    /// each kilogram of the body (so every vehicle sags by the same `g / (wheels x
    /// stiffness)` whatever its mass). Above 0 and at most [`WHEEL_STIFFNESS_MAX`]. Left
    /// out: [`WHEEL_STIFFNESS_DEFAULT`]. Written only when not the default.
    #[serde(
        default = "default_stiffness",
        skip_serializing_if = "is_default_stiffness"
    )]
    pub stiffness: f64,
    /// How much the spring resists being compressed or released: the force, per metre per
    /// second of that motion, for each kilogram of the body. 0 (none) to
    /// [`WHEEL_DAMPING_MAX`]. Left out: [`WHEEL_DAMPING_DEFAULT`]. Written only when not the
    /// default.
    #[serde(
        default = "default_damping",
        skip_serializing_if = "is_default_damping"
    )]
    pub damping: f64,
    /// The tyre's grip in the library's model: the most friction impulse (forward or
    /// sideways) the wheel may take for each unit of suspension impulse it gives, so 1 is a
    /// tyre that holds a force equal to what it carries and more is a wider slip circle.
    /// Above 0 and at most [`WHEEL_FRICTION_SLIP_MAX`]. Left out:
    /// [`WHEEL_FRICTION_SLIP_DEFAULT`]. Written only when not the default.
    #[serde(
        default = "default_friction_slip",
        skip_serializing_if = "is_default_friction_slip"
    )]
    pub friction_slip: f64,
    /// Whether the engine drives it: `engine_force_n` is split evenly over the driven wheels.
    /// Left out: false. Written only when true.
    #[serde(default, skip_serializing_if = "is_false")]
    pub drive: bool,
    /// Whether it steers: it turns by `steer` of the input times `max_steer_deg`. Left out:
    /// false. Written only when true.
    #[serde(default, skip_serializing_if = "is_false")]
    pub steer: bool,
}

impl Wheel {
    /// A wheel hanging at `position`, everything else as it comes.
    pub fn at(position: [f64; 3]) -> Wheel {
        Wheel {
            position,
            ..Wheel::default()
        }
    }

    /// Its own fields, each within its range.
    pub(crate) fn validate(&self, ctx: Ctx, index: usize) -> Result<(), WorldError> {
        for (axis, &v) in self.position.iter().enumerate() {
            ctx.range(
                || format!("vehicle.wheels[{index}].position[{axis}]"),
                v,
                -MAX_COORDINATE_M,
                MAX_COORDINATE_M,
                " metres",
            )?;
        }
        ctx.range(
            || format!("vehicle.wheels[{index}].radius_m"),
            self.radius_m,
            WHEEL_RADIUS_MIN_M,
            WHEEL_RADIUS_MAX_M,
            " metres",
        )?;
        ctx.range(
            || format!("vehicle.wheels[{index}].suspension_m"),
            self.suspension_m,
            WHEEL_SUSPENSION_MIN_M,
            WHEEL_SUSPENSION_MAX_M,
            " metres",
        )?;
        ctx.range(
            || format!("vehicle.wheels[{index}].stiffness"),
            self.stiffness,
            0.0,
            WHEEL_STIFFNESS_MAX,
            " newtons per kilogram of body per metre",
        )?;
        if self.stiffness <= 0.0 {
            return Err(ctx.invalid(
                format!("vehicle.wheels[{index}].stiffness"),
                self.stiffness,
                "it must be above 0: a wheel without a spring holds nothing; give at least 1",
            ));
        }
        ctx.range(
            || format!("vehicle.wheels[{index}].damping"),
            self.damping,
            0.0,
            WHEEL_DAMPING_MAX,
            " newtons per kilogram of body per metre per second",
        )?;
        ctx.range(
            || format!("vehicle.wheels[{index}].friction_slip"),
            self.friction_slip,
            0.0,
            WHEEL_FRICTION_SLIP_MAX,
            "",
        )?;
        if self.friction_slip <= 0.0 {
            return Err(ctx.invalid(
                format!("vehicle.wheels[{index}].friction_slip"),
                self.friction_slip,
                "it must be above 0: a tyre with no grip slides over everything; give at least 0.1",
            ));
        }
        Ok(())
    }
}

impl Default for Wheel {
    /// A wheel of the default radius on the default spring, neither driven nor steering.
    fn default() -> Self {
        Wheel {
            position: [0.0; 3],
            radius_m: default_radius(),
            suspension_m: default_suspension(),
            stiffness: default_stiffness(),
            damping: default_damping(),
            friction_slip: default_friction_slip(),
            drive: false,
            steer: false,
        }
    }
}

fn default_radius() -> f64 {
    WHEEL_RADIUS_DEFAULT_M
}

fn default_suspension() -> f64 {
    WHEEL_SUSPENSION_DEFAULT_M
}

fn default_stiffness() -> f64 {
    WHEEL_STIFFNESS_DEFAULT
}

fn default_damping() -> f64 {
    WHEEL_DAMPING_DEFAULT
}

fn default_friction_slip() -> f64 {
    WHEEL_FRICTION_SLIP_DEFAULT
}

// Only a number that is exactly the default is left out, so a default reads back the same
// and a world that never names the field keeps its text.
fn is_default_radius(v: &f64) -> bool {
    *v == WHEEL_RADIUS_DEFAULT_M
}

fn is_default_suspension(v: &f64) -> bool {
    *v == WHEEL_SUSPENSION_DEFAULT_M
}

fn is_default_stiffness(v: &f64) -> bool {
    *v == WHEEL_STIFFNESS_DEFAULT
}

fn is_default_damping(v: &f64) -> bool {
    *v == WHEEL_DAMPING_DEFAULT
}

fn is_default_friction_slip(v: &f64) -> bool {
    *v == WHEEL_FRICTION_SLIP_DEFAULT
}

fn is_false(set: &bool) -> bool {
    !*set
}

/// The `vehicle` component: while a simulation runs, the entity's rigid body stands on its
/// wheels and is driven, steered and braked by its input (`sim.input {entity, throttle,
/// steer, brake}`). The entity must have a `body` component ([`crate::World::validate`]
/// refuses one without).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vehicle {
    /// Its wheels, 1 to [`VEHICLE_WHEELS_MAX`], in the order they are listed and inspected.
    /// At least one; a vehicle of two wheels balances like a bicycle, one of four like a car.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wheels: Vec<Wheel>,
    /// How far a steering wheel turns at full lock (`steer` of the input 1 or -1), degrees,
    /// 0 (it does not steer) to [`VEHICLE_MAX_STEER_LIMIT_DEG`] (sideways). A positive
    /// `steer` turns it to the left, as a positive yaw does. Left out:
    /// [`VEHICLE_MAX_STEER_DEFAULT_DEG`]. Written only when not the default.
    #[serde(
        default = "default_max_steer",
        skip_serializing_if = "is_default_max_steer"
    )]
    pub max_steer_deg: f64,
    /// The most the engine pushes with, newtons, at `throttle` 1 (and pulls with at -1),
    /// 0 to [`VEHICLE_FORCE_MAX_N`], split evenly over the wheels that `drive`. Left out:
    /// [`VEHICLE_ENGINE_FORCE_DEFAULT_N`]. Written only when not the default.
    #[serde(
        default = "default_engine_force",
        skip_serializing_if = "is_default_engine_force"
    )]
    pub engine_force_n: f64,
    /// The most the brakes hold the wheels back with, newtons, at `brake` 1, 0 to
    /// [`VEHICLE_FORCE_MAX_N`], split evenly over the wheels: a braking distance of
    /// `speed^2 x mass / (2 x brake_force_n)` while the tyres hold. Left out:
    /// [`VEHICLE_BRAKE_FORCE_DEFAULT_N`]. Written only when not the default.
    #[serde(
        default = "default_brake_force",
        skip_serializing_if = "is_default_brake_force"
    )]
    pub brake_force_n: f64,
    /// The rolling resistance of the wheels: the force that holds the vehicle back while
    /// its wheels are on the ground, as a share of its weight (0.015 is a car tyre on
    /// asphalt). 0 to 1. Left out: [`VEHICLE_ROLLING_RESISTANCE_DEFAULT`]. Written only
    /// when not the default.
    #[serde(
        default = "default_rolling_resistance",
        skip_serializing_if = "is_default_rolling_resistance"
    )]
    pub rolling_resistance: f64,
    /// The drag of the air: the force that holds the vehicle back, in newtons, for each
    /// (m/s)^2 of its speed, in the air or on the ground (0.5 is a car; a vehicle of 1200
    /// kg with 4000 N of engine force and a drag of 40 settles at 9.8 m/s). 0 to
    /// [`VEHICLE_DRAG_MAX`]. Left out: [`VEHICLE_DRAG_DEFAULT`]. Written only when not the
    /// default.
    #[serde(default = "default_drag", skip_serializing_if = "is_default_drag")]
    pub drag: f64,
}

impl Default for Vehicle {
    /// No wheels (not a valid vehicle until it has some), everything else as it comes.
    fn default() -> Self {
        Vehicle {
            wheels: Vec::new(),
            max_steer_deg: default_max_steer(),
            engine_force_n: default_engine_force(),
            brake_force_n: default_brake_force(),
            rolling_resistance: default_rolling_resistance(),
            drag: default_drag(),
        }
    }
}

impl Vehicle {
    /// A vehicle on `wheels`, everything else as it comes.
    pub fn on(wheels: Vec<Wheel>) -> Vehicle {
        Vehicle {
            wheels,
            ..Vehicle::default()
        }
    }

    /// Its own fields and those of its wheels: each within its range.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.wheels.is_empty() {
            return Err(ctx.invalid(
                "vehicle.wheels",
                "[]",
                "a vehicle needs at least one wheel: give the place of each in the entity's own \
                 frame, such as [{\"position\": [0.8, 0, -1.3]}]",
            ));
        }
        if self.wheels.len() > VEHICLE_WHEELS_MAX {
            return Err(ctx.invalid(
                "vehicle.wheels",
                format!("{} wheels", self.wheels.len()),
                format!(
                    "it must hold at most {VEHICLE_WHEELS_MAX} wheels; give fewer or split the \
                     vehicle"
                ),
            ));
        }
        for (index, wheel) in self.wheels.iter().enumerate() {
            wheel.validate(ctx, index)?;
        }
        ctx.range(
            "vehicle.max_steer_deg",
            self.max_steer_deg,
            0.0,
            VEHICLE_MAX_STEER_LIMIT_DEG,
            " degrees",
        )?;
        ctx.range(
            "vehicle.engine_force_n",
            self.engine_force_n,
            0.0,
            VEHICLE_FORCE_MAX_N,
            " newtons",
        )?;
        ctx.range(
            "vehicle.brake_force_n",
            self.brake_force_n,
            0.0,
            VEHICLE_FORCE_MAX_N,
            " newtons",
        )?;
        ctx.range(
            "vehicle.rolling_resistance",
            self.rolling_resistance,
            0.0,
            1.0,
            "",
        )?;
        ctx.range(
            "vehicle.drag",
            self.drag,
            0.0,
            VEHICLE_DRAG_MAX,
            " newtons per (m/s)^2",
        )?;
        Ok(())
    }
}

fn default_max_steer() -> f64 {
    VEHICLE_MAX_STEER_DEFAULT_DEG
}

fn default_engine_force() -> f64 {
    VEHICLE_ENGINE_FORCE_DEFAULT_N
}

fn default_brake_force() -> f64 {
    VEHICLE_BRAKE_FORCE_DEFAULT_N
}

fn default_rolling_resistance() -> f64 {
    VEHICLE_ROLLING_RESISTANCE_DEFAULT
}

fn default_drag() -> f64 {
    VEHICLE_DRAG_DEFAULT
}

fn is_default_max_steer(v: &f64) -> bool {
    *v == VEHICLE_MAX_STEER_DEFAULT_DEG
}

fn is_default_engine_force(v: &f64) -> bool {
    *v == VEHICLE_ENGINE_FORCE_DEFAULT_N
}

fn is_default_brake_force(v: &f64) -> bool {
    *v == VEHICLE_BRAKE_FORCE_DEFAULT_N
}

fn is_default_rolling_resistance(v: &f64) -> bool {
    *v == VEHICLE_ROLLING_RESISTANCE_DEFAULT
}

fn is_default_drag(v: &f64) -> bool {
    *v == VEHICLE_DRAG_DEFAULT
}
