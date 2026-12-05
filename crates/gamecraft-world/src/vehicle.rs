//! A vehicle of a rigid body: the `vehicle` component, which has the entity's body roll on
//! wheels that are data (`docs/design/physics.md`, *Vehicles*), and the seats a character
//! sits in while it moves (*Seats*).
//!
//! The component is `{"type": "vehicle", "wheels": [...], ...}`: each wheel stands at a
//! `position` in the entity's own frame and hangs on a spring of a rest length, a stiffness
//! and a damping; a wheel `drive`n by the engine takes a share of `engine_force_n`, a wheel
//! that `steer`s turns by up to `max_steer_deg`. What a driver asks (`throttle`, `steer`,
//! `brake`) is an input record of the simulation ([`gamecraft_sim`]'s `sim.input`), not
//! document data. The entity must have a `body` component: the vehicle is that body, on its
//! wheels. Its `seats` are places in the entity's own frame: a character seated in one moves
//! with the vehicle, and one in a seat whose role is `driver` drives it with its input.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    MAX_COORDINATE_M, MAX_TEXT_CHARS, SEAT_ROLE_DEFAULT, SEAT_ROLE_MAX_CHARS,
    VEHICLE_BRAKE_FORCE_DEFAULT_N, VEHICLE_DRAG_DEFAULT, VEHICLE_DRAG_MAX,
    VEHICLE_ENGINE_FORCE_DEFAULT_N, VEHICLE_ENTER_PROMPT_DEFAULT, VEHICLE_ENTER_REACH_DEFAULT_M,
    VEHICLE_ENTER_REACH_MAX_M, VEHICLE_FORCE_MAX_N, VEHICLE_MAX_STEER_DEFAULT_DEG,
    VEHICLE_MAX_STEER_LIMIT_DEG, VEHICLE_ROLLING_RESISTANCE_DEFAULT, VEHICLE_SEATS_MAX,
    VEHICLE_WHEELS_MAX, WHEEL_DAMPING_DEFAULT, WHEEL_DAMPING_MAX, WHEEL_FRICTION_SLIP_DEFAULT,
    WHEEL_FRICTION_SLIP_MAX, WHEEL_RADIUS_DEFAULT_M, WHEEL_RADIUS_MAX_M, WHEEL_RADIUS_MIN_M,
    WHEEL_STIFFNESS_DEFAULT, WHEEL_STIFFNESS_MAX, WHEEL_SUSPENSION_DEFAULT_M,
    WHEEL_SUSPENSION_MAX_M, WHEEL_SUSPENSION_MIN_M,
};
use crate::world_camera::{CameraMode, CameraTarget, WorldCamera};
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

/// The roles of a seat the engine understands.
pub const SEAT_ROLES: [&str; 3] = ["driver", "gunner", "passenger"];

/// A seat of a vehicle: a place a character sits while the vehicle moves
/// (`docs/design/physics.md`, *Seats*). Its `position` and `exit` are in the entity's own
/// frame, as a wheel's; the character seated in it stands with its base at `position`, facing
/// the vehicle's -z turned by `yaw_deg`. One whose role is `driver` drives the vehicle with
/// its input; `gunner` and `passenger` are the other roles the engine names, and any other
/// text is a pack's own (shown, understood no further). The optional `camera` is what the
/// player seated there sees, in the world camera's format (`docs/design/camera.md`) with its
/// points in the entity's own frame.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Seat {
    /// Its id, as `vehicle.enter` names it: 1 to 64 characters, a lowercase letter, then
    /// lowercase letters, digits and `_` (the rule of an action's name). Unique in a vehicle.
    pub id: String,
    /// Its role, 1 to 32 characters: `driver`, `gunner`, `passenger` or a pack's own. Left
    /// out: `passenger`. Written only when not the default.
    #[serde(skip_serializing_if = "is_default_role")]
    pub role: String,
    /// Where the seated character's base is, in the entity's own frame: metres from its base
    /// along its own axes. Required.
    pub position: [f64; 3],
    /// Where a character leaving the seat is put, in the entity's own frame: the ground under
    /// it when it is free, else the nearest free ground beside it. Required.
    pub exit: [f64; 3],
    /// How far the seated character faces apart from the vehicle's own facing, degrees -180
    /// to 180 (a bench turned backwards is 180). Left out: 0. Written only when not 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub yaw_deg: f64,
    /// The camera of a player seated here: `first_person`, `third_person` (the player's rig at
    /// the seat, with the block's field of view and clipping) or `fixed` (an eye at `position`
    /// looking at `look_at`, both in the entity's own frame, turning with the vehicle). Left
    /// out: the player's usual camera at the seat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<WorldCamera>,
}

/// The fields of a seat as a file names them, before they are checked: the camera is read as
/// a value so that a fault in it is named with the seat's place ([`Seat::validate`]).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeatFields {
    #[serde(default)]
    id: String,
    role: Option<String>,
    position: [f64; 3],
    exit: [f64; 3],
    yaw_deg: Option<f64>,
    camera: Option<serde_json::Value>,
}

impl<'de> Deserialize<'de> for Seat {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = SeatFields::deserialize(deserializer)?;
        let camera = fields
            .camera
            .filter(|value| !value.is_null())
            .map(|value| WorldCamera::read_fields(&value).map_err(serde::de::Error::custom))
            .transpose()?;
        Ok(Seat {
            id: fields.id,
            role: fields.role.unwrap_or_else(|| default_role().to_owned()),
            position: fields.position,
            exit: fields.exit,
            yaw_deg: fields.yaw_deg.unwrap_or(0.0),
            camera,
        })
    }
}

impl Seat {
    /// A seat of role `passenger` at `position`, left at `exit`, everything else as it comes.
    pub fn at(id: &str, position: [f64; 3], exit: [f64; 3]) -> Seat {
        Seat {
            id: id.to_owned(),
            role: default_role().to_owned(),
            position,
            exit,
            yaw_deg: 0.0,
            camera: None,
        }
    }

    /// The same seat with another role.
    pub fn with_role(mut self, role: &str) -> Seat {
        self.role = role.to_owned();
        self
    }

    /// Whether the seat is a driver's: a character in it drives the vehicle with its input.
    pub fn is_driver(&self) -> bool {
        self.role == "driver"
    }

    /// Its own fields, each within its range, named as the `index`th of the vehicle's seats.
    pub(crate) fn validate(&self, ctx: Ctx, index: usize) -> Result<(), WorldError> {
        let at = |field: &str| format!("vehicle.seats[{index}].{field}");
        if !crate::limits::is_action_name(&self.id) {
            return Err(ctx.invalid(
                at("id"),
                &self.id,
                "it must be 1 to 64 characters, a lowercase letter, then lowercase letters, \
                 digits and `_`, such as \"driver\"",
            ));
        }
        if self.role.trim().is_empty() {
            return Err(ctx.invalid(
                at("role"),
                "empty",
                format!(
                    "it must hold at least one character other than a space: {} or a \
                     pack's own name for the seat",
                    SEAT_ROLES.join(", ")
                ),
            ));
        }
        ctx.text(at("role"), &self.role, SEAT_ROLE_MAX_CHARS)?;
        for (field, point) in [("position", &self.position), ("exit", &self.exit)] {
            for (axis, &v) in point.iter().enumerate() {
                ctx.range(
                    || at(&format!("{field}[{axis}]")),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        ctx.range(at("yaw_deg"), self.yaw_deg, -180.0, 180.0, " degrees")?;
        // Every mode of a camera block (`docs/design/camera.md`, *A camera per seat*): a
        // following or top-down block follows the entity it names, else the vehicle of the
        // seat, so its target may be left out; it is checked as one that names an entity.
        if let Some(camera) = &self.camera {
            let with_vehicle;
            let camera = if matches!(camera.mode, CameraMode::Follow | CameraMode::TopDown)
                && camera.target.is_none()
            {
                with_vehicle = WorldCamera {
                    target: Some(CameraTarget::Reference("vehicle".to_owned())),
                    ..camera.clone()
                };
                &with_vehicle
            } else {
                camera
            };
            camera.validate().map_err(|why| prefixed(why, index, ctx))?;
        }
        Ok(())
    }
}

/// A fault of a seat's camera, named as the camera of the `index`th seat and of the entity
/// `ctx` names (the world camera's own check names `camera.<field>` and no entity).
fn prefixed(why: WorldError, index: usize, ctx: Ctx) -> WorldError {
    match why {
        WorldError::Invalid {
            field,
            value,
            expected,
            ..
        } => ctx.invalid(format!("vehicle.seats[{index}].{field}"), value, expected),
        other => other,
    }
}

fn default_role() -> &'static str {
    SEAT_ROLE_DEFAULT
}

/// Whether a role is the default one: only another is written.
fn is_default_role(role: &String) -> bool {
    role == SEAT_ROLE_DEFAULT
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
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
    /// Its seats, at most [`VEHICLE_SEATS_MAX`], in the order they are listed and inspected;
    /// none by default. A character sits in one while the vehicle moves
    /// (`docs/design/physics.md`, *Seats*). Left out or empty: nobody can enter it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seats: Vec<Seat>,
    /// How far from a seat's place a character enters it, metres, above 0 and at most
    /// [`VEHICLE_ENTER_REACH_MAX_M`]. Left out: [`VEHICLE_ENTER_REACH_DEFAULT_M`]. Written
    /// only when not the default.
    #[serde(
        default = "default_enter_reach",
        skip_serializing_if = "is_default_enter_reach"
    )]
    pub enter_reach_m: f64,
    /// What the window shows while a character reaches a seat of it, to press `interact`.
    /// Left out: [`VEHICLE_ENTER_PROMPT_DEFAULT`]. Written only when not the default.
    #[serde(
        default = "default_enter_prompt",
        skip_serializing_if = "is_default_enter_prompt"
    )]
    pub enter_prompt: String,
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
            seats: Vec::new(),
            enter_reach_m: default_enter_reach(),
            enter_prompt: default_enter_prompt(),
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
        if self.seats.len() > VEHICLE_SEATS_MAX {
            return Err(ctx.invalid(
                "vehicle.seats",
                format!("{} seats", self.seats.len()),
                format!(
                    "it must hold at most {VEHICLE_SEATS_MAX} seats; give fewer or split the \
                     vehicle"
                ),
            ));
        }
        for (index, seat) in self.seats.iter().enumerate() {
            seat.validate(ctx, index)?;
            // An id named twice: the first is kept, the second refused, naming the first.
            if let Some(first) = self
                .seats
                .get(..index)
                .and_then(|before| before.iter().position(|other| other.id == seat.id))
            {
                return Err(ctx.invalid(
                    format!("vehicle.seats[{index}].id"),
                    &seat.id,
                    format!("it is the id of seats[{first}] already; give each seat its own id"),
                ));
            }
        }
        ctx.range(
            "vehicle.enter_reach_m",
            self.enter_reach_m,
            0.0,
            VEHICLE_ENTER_REACH_MAX_M,
            " metres",
        )?;
        if self.enter_reach_m <= 0.0 {
            return Err(ctx.invalid(
                "vehicle.enter_reach_m",
                self.enter_reach_m,
                "it must be above 0: a seat cannot be entered from nowhere; give at least 0.5",
            ));
        }
        ctx.text("vehicle.enter_prompt", &self.enter_prompt, MAX_TEXT_CHARS)?;
        Ok(())
    }

    /// The seat of `id`, when it has one.
    pub fn seat(&self, id: &str) -> Option<(usize, &Seat)> {
        self.seats
            .iter()
            .enumerate()
            .find(|(_, seat)| seat.id == id)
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

fn default_enter_reach() -> f64 {
    VEHICLE_ENTER_REACH_DEFAULT_M
}

fn default_enter_prompt() -> String {
    VEHICLE_ENTER_PROMPT_DEFAULT.to_owned()
}

fn is_default_enter_reach(v: &f64) -> bool {
    *v == VEHICLE_ENTER_REACH_DEFAULT_M
}

fn is_default_enter_prompt(p: &String) -> bool {
    p == VEHICLE_ENTER_PROMPT_DEFAULT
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
