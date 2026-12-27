//! A vehicle of a rigid body: the `vehicle` component, which has the entity's body roll on
//! wheels that are data (`docs/design/physics.md`, *Vehicles*), and the seats a character
//! sits in while it moves (*Seats*).
//!
//! The component is `{"type": "vehicle", "wheels": [...], ...}`: each wheel stands at a
//! `position` in the entity's own frame and hangs on a spring of a rest length, a stiffness
//! and a damping; a wheel `drive`n by the engine takes a share of `engine_force_n`, a wheel
//! that `steer`s turns by up to `max_steer_deg`. With a `drivetrain` block the driven wheels
//! hang behind an engine, a clutch, a gearbox and differentials instead
//! ([`crate::drivetrain`]), and with a `brakes` block the brakes are a torque on each wheel.
//! What a driver asks (`throttle`, `steer`, `brake`) is an input record of the simulation
//! ([`gamecraft_sim`]'s `sim.input`), not document data. The entity must have a `body` component: the vehicle is that body, on its
//! wheels. Its `seats` are places in the entity's own frame: a character seated in one moves
//! with the vehicle, and one in a seat whose role is `driver` drives it with its input.

use crate::WorldError;
use crate::drivetrain::{Brakes, Drivetrain};
use crate::entity::EntityId;
use crate::error::Ctx;
use crate::limits::{
    ANTI_ROLL_MAX_N_PER_M, FUEL_CAPACITY_MAX_L, FUEL_LEAK_DEFAULT_L_PER_S, FUEL_LEAK_MAX_L_PER_S,
    MAX_COORDINATE_M, MAX_TEXT_CHARS, SEAT_CONTROLS_MAX, SEAT_ROLE_DEFAULT, SEAT_ROLE_MAX_CHARS,
    STEER_DAMPING_DEFAULT_NM_S, STEER_DAMPING_MAX_NM_S, STEER_DAMPING_MIN_NM_S,
    STEER_HALF_RATE_DEFAULT_MPS, STEER_HALF_RATE_MAX_MPS, STEER_HALF_RATE_MIN_MPS,
    STEER_INERTIA_DEFAULT_KG_M2, STEER_INERTIA_MAX_KG_M2, STEER_INERTIA_MIN_KG_M2,
    STEER_RATE_MAX_DPS, STEER_RATE_MIN_DPS, TYRE_CORNERING_STIFFNESS_MAX_N_PER_RAD,
    TYRE_CORNERING_STIFFNESS_MIN_N_PER_RAD, TYRE_CURVATURE_MAX, TYRE_CURVATURE_MIN,
    TYRE_DAMPING_MAX_N_S_PER_M, TYRE_LEAK_MAX_KPA_PER_S, TYRE_LOAD_SENSITIVITY_MAX,
    TYRE_PEAK_FRICTION_MAX, TYRE_PEAK_FRICTION_MIN, TYRE_PNEUMATIC_TRAIL_MAX_M,
    TYRE_PNEUMATIC_TRAIL_MIN_M, TYRE_PRESSURE_MAX_KPA, TYRE_REFERENCE_LOAD_MAX_N,
    TYRE_REFERENCE_LOAD_MIN_N, TYRE_RELAXATION_LENGTH_MAX_M, TYRE_RELAXATION_LENGTH_MIN_M,
    TYRE_SHAPE_MAX, TYRE_SHAPE_MIN, TYRE_SIDEWALL_MAX_M, TYRE_SIDEWALL_MIN_M,
    TYRE_SLIP_STIFFNESS_MAX, TYRE_SLIP_STIFFNESS_MIN, TYRE_WIDTH_MAX_M, TYRE_WIDTH_MIN_M,
    VEHICLE_BRAKE_FORCE_DEFAULT_N, VEHICLE_DRAG_DEFAULT, VEHICLE_DRAG_MAX,
    VEHICLE_ENGINE_FORCE_DEFAULT_N, VEHICLE_ENTER_PROMPT_DEFAULT, VEHICLE_ENTER_REACH_DEFAULT_M,
    VEHICLE_ENTER_REACH_MAX_M, VEHICLE_FORCE_MAX_N, VEHICLE_MAX_STEER_DEFAULT_DEG,
    VEHICLE_MAX_STEER_LIMIT_DEG, VEHICLE_ROLLING_RESISTANCE_DEFAULT, VEHICLE_SEATS_MAX,
    VEHICLE_WHEEL_SUBSTEPS_DEFAULT, VEHICLE_WHEEL_SUBSTEPS_MAX, VEHICLE_WHEELS_MAX,
    VEHICLE_ZONES_MAX, WHEEL_DAMPER_MAX_N_S_PER_M, WHEEL_DAMPING_DEFAULT, WHEEL_DAMPING_MAX,
    WHEEL_FRICTION_SLIP_DEFAULT, WHEEL_FRICTION_SLIP_MAX, WHEEL_MASS_MAX_KG, WHEEL_MASS_MIN_KG,
    WHEEL_RADIUS_DEFAULT_M, WHEEL_RADIUS_MAX_M, WHEEL_RADIUS_MIN_M, WHEEL_SPRING_MAX_N_PER_M,
    WHEEL_STIFFNESS_DEFAULT, WHEEL_STIFFNESS_MAX, WHEEL_SUSPENSION_DEFAULT_M,
    WHEEL_SUSPENSION_MAX_M, WHEEL_SUSPENSION_MIN_M, ZONE_ARMOUR_MAX_MM, ZONE_BOX_MAX_M,
    ZONE_BOX_MIN_M, ZONE_HEALTH_DEFAULT, ZONE_HEALTH_MAX, ZONE_NODE_MAX_CHARS, ZONE_PART_CREW,
    ZONE_PART_ENGINE, ZONE_PART_MAX_CHARS, ZONE_PART_WHEEL, ZONE_PARTS,
    ZONE_PUNCTURE_DEFAULT_BELOW, ZONE_RICOCHET_DEFAULT_DEG, ZONE_TORQUE_POINTS_MAX,
};
use crate::vehicle_sound::VehicleSound;
use crate::world_camera::{CameraMode, CameraTarget, WorldCamera};
use gamecraft_math::Portable;
use serde::{Deserialize, Serialize};

/// A wheel of a vehicle: where it hangs on the entity's body, and how its spring and its tyre
/// behave. It has no collider of its own: the physics casts the wheel's shape down the
/// entity's own y from `position` each tick, and the spring holds the body over whatever the
/// cast meets.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wheel {
    /// Where the wheel hangs, in the entity's own frame: metres from its base along its own
    /// axes. The strut of the suspension starts there and goes down the entity's own y; a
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
    /// The tyre's grip as it was before step 2 of `docs/design/vehicle-dynamics.md`: the most
    /// friction impulse (forward or sideways) the wheel could take for each unit of suspension
    /// impulse it gave. No longer read: the tyre's grip comes from its slip and its
    /// `peak_friction` since step 2 (*Step 2*). Kept so that a world written before still
    /// reads and keeps its text. Above 0 and at most [`WHEEL_FRICTION_SLIP_MAX`]. Left out:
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
    /// The stiffness of its spring, newtons per metre of compression: the spring's own
    /// number, whatever the body weighs. Above 0 and at most [`WHEEL_SPRING_MAX_N_PER_M`].
    /// Left out: `stiffness` for each kilogram of the body. Written only when given.
    /// (`docs/design/vehicle-dynamics.md`, *Step 1*.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spring_n_per_m: Option<f64>,
    /// How the strut resists being compressed (bump): the force per metre per second of
    /// compression. 0 to [`WHEEL_DAMPER_MAX_N_S_PER_M`]. Left out: `damping` for each
    /// kilogram of the body. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bump_n_s_per_m: Option<f64>,
    /// How the strut resists being released (rebound): the force per metre per second of
    /// extension. 0 to [`WHEEL_DAMPER_MAX_N_S_PER_M`]. Left out: as the bump. Written only
    /// when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rebound_n_s_per_m: Option<f64>,
    /// How far the spring travels from its rest to fully compressed, metres; it extends as
    /// far again. Above 0 and at most [`WHEEL_SUSPENSION_MAX_M`]. Left out: the rest length
    /// (`suspension_m`). Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub travel_m: Option<f64>,
    /// Over how many metres before full compression the bump stop stiffens the spring.
    /// Above 0 and below `travel_m` (or the rest length when the travel is not given). Left
    /// out: [`crate::limits::WHEEL_BUMP_STOP_DEFAULT_M`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bump_stop_m: Option<f64>,
    /// The mass of the wheel with its tyre, kilograms, [`WHEEL_MASS_MIN_KG`] to
    /// [`WHEEL_MASS_MAX_KG`]: it is stepped between the spring and the tyre. Giving any
    /// `tyre_...` field or this one gives the wheel a tyre. Left out: no tyre, and the wheel
    /// has no mass of its own (the tyre-less wheel of `docs/design/physics.md`, *Vehicles*).
    /// Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheel_mass_kg: Option<f64>,
    /// The tyre's inflation pressure, kilopascals, 0 (flat) to [`TYRE_PRESSURE_MAX_KPA`]:
    /// with `tyre_width_m` and `tyre_sidewall_m` it sets how stiff the tyre is. It may be
    /// changed while the vehicle is driven (`vehicle.set`). Left out, once the wheel has a
    /// tyre: [`crate::limits::TYRE_PRESSURE_DEFAULT_KPA`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tyre_pressure_kpa: Option<f64>,
    /// The tyre's section width, metres, [`TYRE_WIDTH_MIN_M`] to [`TYRE_WIDTH_MAX_M`]: the
    /// wheel is cast as a cylinder of this width. Left out, once the wheel has a tyre:
    /// [`crate::limits::TYRE_WIDTH_DEFAULT_M`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tyre_width_m: Option<f64>,
    /// The tyre's sidewall height, metres, [`TYRE_SIDEWALL_MIN_M`] to
    /// [`TYRE_SIDEWALL_MAX_M`] and below `radius_m`: how far the tyre deflects before the
    /// rim meets the ground. Left out, once the wheel has a tyre:
    /// [`crate::limits::TYRE_SIDEWALL_DEFAULT_M`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tyre_sidewall_m: Option<f64>,
    /// How much the tyre resists being squashed: the force per metre per second of its
    /// deflection, 0 to [`TYRE_DAMPING_MAX_N_S_PER_M`]. Left out, once the wheel has a tyre:
    /// [`crate::limits::TYRE_DAMPING_DEFAULT_N_S_PER_M`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tyre_damping_n_s_per_m: Option<f64>,
    /// The peak of the tyre's friction against the ground, in either direction, as a share
    /// of its load at `reference_load_n` ([`TYRE_PEAK_FRICTION_MIN`] to
    /// [`TYRE_PEAK_FRICTION_MAX`]): 1 is a road tyre on dry asphalt, 0.1 one on ice. It falls
    /// as the load grows, by `load_sensitivity`. Left out:
    /// [`crate::limits::TYRE_PEAK_FRICTION_DEFAULT`]. Written only when given.
    /// (`docs/design/vehicle-dynamics.md`, *Step 2*.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_friction: Option<f64>,
    /// How much the tyre's friction falls as its load grows: the share of its peak lost for
    /// each unit of load over `reference_load_n`, 0 to [`TYRE_LOAD_SENSITIVITY_MAX`] (twice
    /// the load, a tenth less grip). Left out:
    /// [`crate::limits::TYRE_LOAD_SENSITIVITY_DEFAULT`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_sensitivity: Option<f64>,
    /// The load the tyre's grip numbers are given at, newtons,
    /// [`TYRE_REFERENCE_LOAD_MIN_N`] to [`TYRE_REFERENCE_LOAD_MAX_N`]: its cornering
    /// stiffness is greatest there. Left out:
    /// [`crate::limits::TYRE_REFERENCE_LOAD_DEFAULT_N`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_load_n: Option<f64>,
    /// How hard the tyre resists slipping sideways at small slip angles: its sideways force
    /// per radian of slip angle at `reference_load_n`,
    /// [`TYRE_CORNERING_STIFFNESS_MIN_N_PER_RAD`] to [`TYRE_CORNERING_STIFFNESS_MAX_N_PER_RAD`]
    /// (a fifth of the load for each degree). Left out:
    /// [`crate::limits::TYRE_CORNERING_STIFFNESS_DEFAULT_N_PER_RAD`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cornering_stiffness_n_per_rad: Option<f64>,
    /// How hard the tyre resists slipping lengthways at small slip ratios: its force for each
    /// unit of slip ratio and each newton of its load, [`TYRE_SLIP_STIFFNESS_MIN`] to
    /// [`TYRE_SLIP_STIFFNESS_MAX`]. Left out: [`crate::limits::TYRE_SLIP_STIFFNESS_DEFAULT`].
    /// Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slip_stiffness: Option<f64>,
    /// How far the tyre rolls before its sideways force follows a new slip, metres,
    /// [`TYRE_RELAXATION_LENGTH_MIN_M`] to [`TYRE_RELAXATION_LENGTH_MAX_M`]: of the order of
    /// the wheel's radius. Left out:
    /// [`crate::limits::TYRE_RELAXATION_LENGTH_DEFAULT_M`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relaxation_length_m: Option<f64>,
    /// The shape of the tyre's sideways force curve (the `C` of the Magic Formula),
    /// [`TYRE_SHAPE_MIN`] to [`TYRE_SHAPE_MAX`]: how far the force has fallen once the tyre
    /// slides sideways. Left out: [`crate::limits::TYRE_LATERAL_SHAPE_DEFAULT`]. Written only
    /// when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lateral_shape: Option<f64>,
    /// The curvature of the sideways force curve near its peak (the `E` of the Magic
    /// Formula), [`TYRE_CURVATURE_MIN`] to [`TYRE_CURVATURE_MAX`]. Left out:
    /// [`crate::limits::TYRE_CURVATURE_DEFAULT`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lateral_curvature: Option<f64>,
    /// The shape of the lengthways force curve, the same way. Left out:
    /// [`crate::limits::TYRE_LONGITUDINAL_SHAPE_DEFAULT`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub longitudinal_shape: Option<f64>,
    /// The curvature of the lengthways force curve near its peak, the same way. Left out:
    /// [`crate::limits::TYRE_CURVATURE_DEFAULT`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub longitudinal_curvature: Option<f64>,
    /// How far behind the centre of its contact the tyre's sideways force acts while it hardly
    /// slides: its pneumatic trail, metres, [`TYRE_PNEUMATIC_TRAIL_MIN_M`] to
    /// [`TYRE_PNEUMATIC_TRAIL_MAX_M`], which gives a steering wheel its self-aligning moment
    /// (`docs/design/vehicle-dynamics.md`, *Step 8*). Left out:
    /// [`crate::limits::TYRE_PNEUMATIC_TRAIL_SHARE`] of the wheel's radius. Written only when
    /// given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pneumatic_trail_m: Option<f64>,
}

/// An anti-roll bar of a vehicle: a torsion spring between the two wheels of an axle. When
/// one wheel of the pair compresses more than the other the bar pushes the body down on the
/// other side: the body rolls less in a corner, and a wheel that lifts is held down by its
/// partner's load.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AntiRollBar {
    /// The two wheels it joins, by their place in the vehicle's `wheels`.
    pub wheels: [usize; 2],
    /// How hard it resists a difference in travel: the force it adds to each wheel, in
    /// newtons per metre by which their springs are compressed differently. 0 to
    /// [`ANTI_ROLL_MAX_N_PER_M`].
    pub n_per_m: f64,
}

impl Wheel {
    /// A wheel hanging at `position`, everything else as it comes.
    pub fn at(position: [f64; 3]) -> Wheel {
        Wheel {
            position,
            ..Wheel::default()
        }
    }

    /// Whether the wheel has a tyre: any of `tyre_pressure_kpa`, `tyre_width_m`,
    /// `tyre_sidewall_m`, `tyre_damping_n_s_per_m` or `wheel_mass_kg` is given. A wheel
    /// without one is a tyre-less wheel on a spring, as every wheel was before step 1 of
    /// `docs/design/vehicle-dynamics.md`.
    pub fn has_tyre(&self) -> bool {
        self.tyre_pressure_kpa.is_some()
            || self.tyre_width_m.is_some()
            || self.tyre_sidewall_m.is_some()
            || self.tyre_damping_n_s_per_m.is_some()
            || self.wheel_mass_kg.is_some()
    }

    /// The first of the fields that give the wheel a tyre, by name and value, as an error
    /// about a tyre names it; `None` for a tyre-less wheel.
    pub(crate) fn first_tyre_field(&self) -> Option<(&'static str, f64)> {
        self.wheel_mass_kg
            .map(|value| ("wheel_mass_kg", value))
            .or(self
                .tyre_pressure_kpa
                .map(|value| ("tyre_pressure_kpa", value)))
            .or(self.tyre_width_m.map(|value| ("tyre_width_m", value)))
            .or(self.tyre_sidewall_m.map(|value| ("tyre_sidewall_m", value)))
            .or(self
                .tyre_damping_n_s_per_m
                .map(|value| ("tyre_damping_n_s_per_m", value)))
    }

    /// Its spring's travel from rest to fully compressed, metres: `travel_m`, else the rest
    /// length.
    pub fn travel_m_or_rest(&self) -> f64 {
        self.travel_m.unwrap_or(self.suspension_m)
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
        // The suspension and the tyre of step 1 (docs/design/vehicle-dynamics.md).
        let at = |field: &str| format!("vehicle.wheels[{index}].{field}");
        if let Some(v) = self.spring_n_per_m {
            ctx.range(
                || at("spring_n_per_m"),
                v,
                0.0,
                WHEEL_SPRING_MAX_N_PER_M,
                " newtons per metre",
            )?;
            if v <= 0.0 {
                return Err(ctx.invalid(
                    at("spring_n_per_m"),
                    v,
                    "it must be above 0: a spring has a stiffness; give at least 1 newton per \
                     metre",
                ));
            }
        }
        if let Some(v) = self.bump_n_s_per_m {
            ctx.range(
                || at("bump_n_s_per_m"),
                v,
                0.0,
                WHEEL_DAMPER_MAX_N_S_PER_M,
                " newtons per metre per second",
            )?;
        }
        if let Some(v) = self.rebound_n_s_per_m {
            ctx.range(
                || at("rebound_n_s_per_m"),
                v,
                0.0,
                WHEEL_DAMPER_MAX_N_S_PER_M,
                " newtons per metre per second",
            )?;
        }
        if let Some(v) = self.travel_m {
            ctx.range(|| at("travel_m"), v, 0.0, WHEEL_SUSPENSION_MAX_M, " metres")?;
            if v <= 0.0 {
                return Err(ctx.invalid(
                    at("travel_m"),
                    v,
                    "it must be above 0: a spring needs travel to work in; give at least 0.01 \
                     metres",
                ));
            }
        }
        if let Some(v) = self.bump_stop_m {
            let travel = self.travel_m_or_rest();
            if !v.is_finite() || v <= 0.0 {
                return Err(ctx.invalid(
                    at("bump_stop_m"),
                    v,
                    "it must be above 0: the stop is the last part of the travel; give at least \
                     0.001 metres",
                ));
            }
            if v >= travel {
                return Err(ctx.invalid(
                    at("bump_stop_m"),
                    v,
                    format!(
                        "it must be within the wheel's travel_m ({travel} metres; the rest \
                         length when travel_m is left out): give less than {travel}"
                    ),
                ));
            }
        }
        if let Some(v) = self.wheel_mass_kg {
            ctx.range(
                || at("wheel_mass_kg"),
                v,
                WHEEL_MASS_MIN_KG,
                WHEEL_MASS_MAX_KG,
                " kilograms (at least 1: a lighter wheel rings on its springs)",
            )?;
        }
        if let Some(v) = self.tyre_pressure_kpa {
            ctx.range(
                || at("tyre_pressure_kpa"),
                v,
                0.0,
                TYRE_PRESSURE_MAX_KPA,
                " kilopascals",
            )?;
        }
        if let Some(v) = self.tyre_width_m {
            ctx.range(
                || at("tyre_width_m"),
                v,
                TYRE_WIDTH_MIN_M,
                TYRE_WIDTH_MAX_M,
                " metres",
            )?;
        }
        if let Some(v) = self.tyre_sidewall_m {
            ctx.range(
                || at("tyre_sidewall_m"),
                v,
                TYRE_SIDEWALL_MIN_M,
                TYRE_SIDEWALL_MAX_M,
                " metres",
            )?;
            if v.is_finite() && v >= self.radius_m {
                return Err(ctx.invalid(
                    at("tyre_sidewall_m"),
                    v,
                    format!(
                        "it must be below the wheel's radius_m ({} metres): the rim is the rest; \
                         give at most {}",
                        self.radius_m,
                        ((self.radius_m * 1000.0).floor() - 1.0) / 1000.0
                    ),
                ));
            }
        }
        if let Some(v) = self.tyre_damping_n_s_per_m {
            ctx.range(
                || at("tyre_damping_n_s_per_m"),
                v,
                0.0,
                TYRE_DAMPING_MAX_N_S_PER_M,
                " newtons per metre per second",
            )?;
        }
        // The grip of step 2 (docs/design/vehicle-dynamics.md): any wheel's, with a tyre or
        // without.
        if let Some(v) = self.peak_friction {
            ctx.range(
                || at("peak_friction"),
                v,
                TYRE_PEAK_FRICTION_MIN,
                TYRE_PEAK_FRICTION_MAX,
                " (a tyre with less grip slides over everything)",
            )?;
        }
        if let Some(v) = self.load_sensitivity {
            ctx.range(
                || at("load_sensitivity"),
                v,
                0.0,
                TYRE_LOAD_SENSITIVITY_MAX,
                " a share of the peak for each unit of relative load",
            )?;
        }
        if let Some(v) = self.reference_load_n {
            ctx.range(
                || at("reference_load_n"),
                v,
                TYRE_REFERENCE_LOAD_MIN_N,
                TYRE_REFERENCE_LOAD_MAX_N,
                " newtons",
            )?;
        }
        if let Some(v) = self.cornering_stiffness_n_per_rad {
            ctx.range(
                || at("cornering_stiffness_n_per_rad"),
                v,
                TYRE_CORNERING_STIFFNESS_MIN_N_PER_RAD,
                TYRE_CORNERING_STIFFNESS_MAX_N_PER_RAD,
                " newtons per radian",
            )?;
        }
        if let Some(v) = self.slip_stiffness {
            ctx.range(
                || at("slip_stiffness"),
                v,
                TYRE_SLIP_STIFFNESS_MIN,
                TYRE_SLIP_STIFFNESS_MAX,
                " for each unit of slip and each newton of load",
            )?;
        }
        if let Some(v) = self.relaxation_length_m {
            ctx.range(
                || at("relaxation_length_m"),
                v,
                TYRE_RELAXATION_LENGTH_MIN_M,
                TYRE_RELAXATION_LENGTH_MAX_M,
                " metres (a tyre answers over the distance it rolls)",
            )?;
        }
        for (field, given) in [
            ("lateral_shape", self.lateral_shape),
            ("longitudinal_shape", self.longitudinal_shape),
        ] {
            if let Some(v) = given {
                ctx.range(
                    || at(field),
                    v,
                    TYRE_SHAPE_MIN,
                    TYRE_SHAPE_MAX,
                    " (below 1 a force curve has no peak to pass)",
                )?;
            }
        }
        for (field, given) in [
            ("lateral_curvature", self.lateral_curvature),
            ("longitudinal_curvature", self.longitudinal_curvature),
        ] {
            if let Some(v) = given {
                ctx.range(
                    || at(field),
                    v,
                    TYRE_CURVATURE_MIN,
                    TYRE_CURVATURE_MAX,
                    " (above 1 the curve gets a second bend past its peak)",
                )?;
            }
        }
        if let Some(v) = self.pneumatic_trail_m {
            ctx.range(
                || at("pneumatic_trail_m"),
                v,
                TYRE_PNEUMATIC_TRAIL_MIN_M,
                TYRE_PNEUMATIC_TRAIL_MAX_M,
                " metres behind the centre of the contact",
            )?;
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

fn default_wheel_substeps() -> u32 {
    VEHICLE_WHEEL_SUBSTEPS_DEFAULT
}

fn is_default_wheel_substeps(n: &u32) -> bool {
    *n == VEHICLE_WHEEL_SUBSTEPS_DEFAULT
}

/// The roles of a seat the engine understands.
pub const SEAT_ROLES: [&str; 3] = ["driver", "gunner", "passenger"];

/// The box of a zone of a vehicle, in the entity's own frame (`docs/design/physics.md`,
/// *Vehicle damage*): `at` its centre and `size` its extent along the entity's own axes,
/// metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneBox {
    /// The centre of the box, metres from the entity's base along its own axes. Required.
    pub at: [f64; 3],
    /// Its extent along the entity's own x, y and z, metres, each above 0 and at most
    /// [`crate::limits::ZONE_BOX_MAX_M`]. Required.
    pub size: [f64; 3],
}

/// The armour of one face of a zone's box, in millimetres of rolled homogeneous armour
/// equivalent, where it differs from the zone's `armour_mm`. The faces are the box's, in the
/// entity's own frame (right-handed, Y up, facing -z): `front` is -z (the way the entity
/// faces), `back` +z, `right` +x, `left` -x, `top` +y and `bottom` -y. A face left out has the
/// zone's `armour_mm`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArmourFaces {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<f64>,
}

impl ArmourFaces {
    /// Whether every face is left out.
    pub fn is_empty(&self) -> bool {
        self.front.is_none()
            && self.back.is_none()
            && self.left.is_none()
            && self.right.is_none()
            && self.top.is_none()
            && self.bottom.is_none()
    }

    /// The armour of the face whose outward normal, in the entity's own frame, is `normal`
    /// (the one it is most along): the face's own, else [`None`] where the zone's `armour_mm`
    /// stands.
    pub fn of(&self, normal: [f64; 3]) -> Option<f64> {
        let [x, y, z] = normal;
        let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
        if ax >= ay && ax >= az {
            if x >= 0.0 { self.right } else { self.left }
        } else if ay >= az {
            if y >= 0.0 { self.top } else { self.bottom }
        } else if z >= 0.0 {
            self.back
        } else {
            self.front
        }
    }
}

/// How the torque of an engine falls with the health of the zone that is the engine
/// (`docs/design/physics.md`, *Vehicle damage*): points of `[health, torque]`, each a share
/// from 0 to 1, of the zone's whole health and of the torque the engine gives there. Between
/// two points the share is linear; below the first a zone gives what it gives, and a whole
/// zone gives the whole torque: the curve passes through `[1, 1]` whether or not a point says
/// so. A zone at no health is disabled, whatever the curve says just above it. The points are
/// read in any order and kept by rising health: so a document writes them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<[f64; 2]>", into = "Vec<[f64; 2]>")]
pub struct TorqueAtHealth(pub Vec<[f64; 2]>);

impl From<Vec<[f64; 2]>> for TorqueAtHealth {
    /// The points by rising health, as they came where their health is the same.
    fn from(mut points: Vec<[f64; 2]>) -> TorqueAtHealth {
        points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        TorqueAtHealth(points)
    }
}

impl From<TorqueAtHealth> for Vec<[f64; 2]> {
    fn from(curve: TorqueAtHealth) -> Vec<[f64; 2]> {
        curve.0
    }
}

impl TorqueAtHealth {
    /// The share of its torque an engine gives while its zone has `health` of its whole
    /// health: 0 at no health or where `health` is not a number, 1 at a whole zone, and between
    /// what the points say. A point that is not a number or not between 0 and 1 is passed over,
    /// so an unchecked curve gives a number that is finite.
    pub fn at(&self, health: f64) -> f64 {
        if !(health.is_finite() && health > 0.0) {
            return 0.0;
        }
        if health >= 1.0 {
            return 1.0;
        }
        // The point at or below `health` with the most health, and the one above it with the
        // least: the whole zone stands in for the last point.
        let mut below: Option<(f64, f64)> = None;
        let mut above = (1.0, 1.0);
        for point in self.0.iter() {
            let [at, torque] = *point;
            let valid = at.is_finite()
                && torque.is_finite()
                && (0.0..=1.0).contains(&at)
                && (0.0..=1.0).contains(&torque);
            if !valid {
                continue;
            }
            if at <= health {
                if below.is_none_or(|(lowest, _)| at >= lowest) {
                    below = Some((at, torque));
                }
            } else if at < above.0 {
                above = (at, torque);
            }
        }
        let Some((at, torque)) = below else {
            return above.1;
        };
        if above.0 > at {
            torque + (health - at) / (above.0 - at) * (above.1 - torque)
        } else {
            torque
        }
    }

    /// Its points, each within its range, no two at one health (they come in any order: a
    /// document is read by rising health), a point at the whole zone's giving the whole torque:
    /// a fault names `field`, and a point `field[j]`.
    pub(crate) fn validate(
        &self,
        ctx: Ctx,
        field: &str,
        at: impl Fn(usize) -> String,
    ) -> Result<(), WorldError> {
        let count = self.0.len();
        if count == 0 || count > ZONE_TORQUE_POINTS_MAX {
            return Err(ctx.invalid(
                field,
                format!("{count} points"),
                format!(
                    "it needs 1 to {ZONE_TORQUE_POINTS_MAX} points of [health, torque], shares \
                     from 0 to 1, such as [[0.5, 0.6], [0, 0]]: 60 % of the torque at half the \
                     health, none just above no health"
                ),
            ));
        }
        for (index, point) in self.0.iter().enumerate() {
            let [health, torque] = *point;
            ctx.range(
                || at(index),
                health,
                0.0,
                1.0,
                " as the first of [health, torque]: a share of the zone's whole health",
            )?;
            ctx.range(
                || at(index),
                torque,
                0.0,
                1.0,
                " as the second of [health, torque]: a share of the engine's torque",
            )?;
            // One torque at one health: the first point before it that has the same health.
            if let Some([same, _]) = self.0.iter().take(index).find(|[at, _]| *at == health) {
                return Err(ctx.invalid(
                    at(index),
                    format!("[{health}, {torque}]"),
                    format!(
                        "its health must be above the {same} of the point before: one torque at \
                         one health, and the curve rises with the health"
                    ),
                ));
            }
            if health == 1.0 && torque != 1.0 {
                return Err(ctx.invalid(
                    at(index),
                    format!("[1, {torque}]"),
                    "a whole zone gives the whole torque: give [1, 1], or leave the point out",
                ));
            }
        }
        Ok(())
    }
}

/// A hit zone of a vehicle (`docs/design/physics.md`, *Vehicle damage*): a part of it a
/// round can meet, with its armour and its health. It is either a wheel's tyre (`wheel`: the
/// wheel's place in the vehicle's `wheels`) or a box in the entity's own frame (`box`). What
/// it is for is its `part`: the `engine` gives no torque at no health, a `fuel` tank at no
/// health leaks, and a round that goes through `crew` goes on into the cabin; a zone that is a
/// wheel's tyre goes flat at no health whatever its `part`; any other text is a pack's own.
/// A round that meets the zone meets its armour first: `armour_mm` on every face, or what
/// `faces_mm` says of the face it meets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleZone {
    /// Its name, as the events and `vehicle.repair` name it: 1 to 64 characters, a lowercase
    /// letter, then lowercase letters, digits and `_` (the rule of an action's name). Unique in
    /// a vehicle. Required.
    pub name: String,
    /// The wheel's tyre it is: the wheel's place in the vehicle's `wheels`; the zone is that
    /// wheel, a cylinder of the wheel's radius about its axle, standing where the component
    /// hangs it at rest. Either this or `box`, not both. Left out: not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheel: Option<usize>,
    /// The box it is, in the entity's own frame. Either this or `wheel`, not both. Left out:
    /// not written.
    #[serde(default, rename = "box", skip_serializing_if = "Option::is_none")]
    pub boxed: Option<ZoneBox>,
    /// The named node of the entity's model it is: `engine`, or `engine_collider` where the
    /// model follows the convention of its collision nodes. The zone is the box around that
    /// node's triangles where the rest pose has them, as the host measured the asset
    /// ([`crate::NodePart`]), placed and scaled as the entity's model is; a node the asset
    /// does not have gives the zone no shape: a round passes it. One of `wheel`, `box` and
    /// this, not two. Left out: not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The node of the vehicle's model the zone hangs under, since 2026-12-26
    /// (`docs/design/physics.md`, *Vehicle damage*): the `ring` or the `cradle` of a seat's
    /// mount ([`RingMount`]). The zone's shape is as the model rests, and turns as that node
    /// does while the mount is served: with the ring's bearing (under either node) and with
    /// the cradle's elevation (under the cradle), then as the entity is. A shield on the
    /// ring's pintle hangs under `ring` and does not tip with the gun; the gun's own receiver
    /// hangs under `cradle`. One node of one mount of the vehicle; never with `wheel`. Left
    /// out: the zone is the hull's and does not turn. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// The zone whose wall this zone is an opening in, since 2026-12-27
    /// (`docs/design/physics.md`, *Vehicle damage*, *An opening in a wall*): the `name` of one
    /// other zone of the vehicle, a box or a node and never a tyre. A windscreen in a cab's
    /// wall, a port in a gun shield: where a round crosses a face of that zone at a point that
    /// lies in this one, the wall's armour is not paid and this one's own is, once, whichever
    /// way the round goes. A round that goes through this zone goes on into it, whatever its
    /// `part`. Never with `wheel`, never the zone itself, never a zone that is an opening
    /// itself (a pane in a pane), and never a name more than one zone has; a change that
    /// renames the wall or takes it away is refused. Left out: the zone is no opening.
    /// Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<String>,
    /// What it is for: `engine`, `fuel`, `crew` or a pack's own ([`crate::limits::ZONE_PARTS`]);
    /// a zone with a `wheel` is a wheel's tyre whatever this says. Left out: a part with
    /// health and armour only. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Its armour, millimetres of rolled homogeneous armour equivalent, 0 to
    /// [`crate::limits::ZONE_ARMOUR_MAX_MM`], on every face `faces_mm` does not name: a round
    /// goes through what its card at its speed lets it, and stops otherwise. Left out: 0 (no
    /// armour). Written only when not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub armour_mm: f64,
    /// The armour of the faces of its box that differ from `armour_mm`. Only for a box, and at
    /// least one face. Left out: every face as `armour_mm`. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces_mm: Option<ArmourFaces>,
    /// Below this angle between a round's path and the surface of its armour, degrees, 0 to
    /// 90, a round bounces off instead of going in (0: never). Left out:
    /// [`crate::limits::ZONE_RICOCHET_DEFAULT_DEG`]. Written only when not the default.
    #[serde(
        default = "default_zone_ricochet",
        skip_serializing_if = "is_default_zone_ricochet"
    )]
    pub ricochet_deg: f64,
    /// Its health: what it loses to the rounds that go in, above 0 and at most
    /// [`crate::limits::ZONE_HEALTH_MAX`]; at 0 it is disabled. Left out:
    /// [`crate::limits::ZONE_HEALTH_DEFAULT`]. Written only when not the default.
    #[serde(
        default = "default_zone_health",
        skip_serializing_if = "is_default_zone_health"
    )]
    pub health: f64,
    /// How much fuel the tank holds, litres, above 0 and at most
    /// [`crate::limits::FUEL_CAPACITY_MAX_L`]: it starts full, a tank at no health leaks it,
    /// and at 0 the engine gives no torque. Only for a `fuel` zone. Left out: the leak is said
    /// and counted, and nothing runs out. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity_l: Option<f64>,
    /// How fast the tank leaks at no health, litres per second, 0 to
    /// [`crate::limits::FUEL_LEAK_MAX_L_PER_S`]. Only for a `fuel` zone. Left out:
    /// [`crate::limits::FUEL_LEAK_DEFAULT_L_PER_S`]. Written only when not the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leak_l_per_s: Option<f64>,
    /// How the torque of an `engine` zone falls with its health, since 2026-12-20
    /// ([`TorqueAtHealth`]): the share of the engine's torque for a share of the zone's whole
    /// health, linear between the points. Only for a zone whose `part` is `engine` and that is
    /// no wheel. Left out: the engine gives its whole torque until the zone has no health, then
    /// none. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torque_at_health: Option<TorqueAtHealth>,
    /// Below this share of its whole health the tyre of the zone loses air, since 2026-12-20
    /// (`docs/design/physics.md`, *Vehicle damage*): 0 to 1. Only for a wheel's tyre that has
    /// a tyre and a `leak_kpa_per_s`. Left out: [`crate::limits::ZONE_PUNCTURE_DEFAULT_BELOW`],
    /// so any loss of health punctures it. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub puncture_below: Option<f64>,
    /// How fast the tyre loses air below `puncture_below`, kilopascals per second, above 0 and
    /// at most [`crate::limits::TYRE_LEAK_MAX_KPA_PER_S`]: its spring follows its pressure
    /// down to no air, where it is flat. Only for a wheel's tyre that has a tyre. Left out: it
    /// holds its air. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leak_kpa_per_s: Option<f64>,
    /// The health it has now, 0 to `health`: the running world writes it into the document
    /// when a session keeps the run (`sim.stop` with `keep`), and a world may start with it (a
    /// zone at 0 is disabled from the first tick). Left out: whole. Written only when hurt, as
    /// the number the simulation kept, so a kept world reads back as it was left, to the bit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_now: Option<f64>,
    /// Its litres left, 0 to `capacity_l`: as `health_now`, what a kept run leaves and a world may
    /// start with. Only for a `fuel` zone with a `capacity_l`. Left out: full. Written only
    /// when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuel_l: Option<f64>,
    /// The pressure of the tyre now, kilopascals, 0 to [`crate::limits::TYRE_PRESSURE_MAX_KPA`]:
    /// as `health_now`, what a kept run leaves of a puncture and a world may start with. Only for a
    /// zone with a `leak_kpa_per_s`. Left out: the wheel's own `tyre_pressure_kpa`. Written
    /// only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tyre_pressure_kpa: Option<f64>,
}

impl VehicleZone {
    /// A zone called `name` that is the box `at` of `size`, in the entity's own frame,
    /// everything else as it comes.
    pub fn boxed(name: &str, at: [f64; 3], size: [f64; 3]) -> VehicleZone {
        VehicleZone {
            name: name.to_owned(),
            wheel: None,
            boxed: Some(ZoneBox { at, size }),
            node: None,
            on: None,
            opens: None,
            part: None,
            armour_mm: 0.0,
            faces_mm: None,
            ricochet_deg: default_zone_ricochet(),
            health: default_zone_health(),
            capacity_l: None,
            leak_l_per_s: None,
            torque_at_health: None,
            puncture_below: None,
            leak_kpa_per_s: None,
            health_now: None,
            fuel_l: None,
            tyre_pressure_kpa: None,
        }
    }

    /// A zone called `name` that is the tyre of the wheel at `wheel` in the vehicle's
    /// `wheels`, everything else as it comes.
    pub fn of_wheel(name: &str, wheel: usize) -> VehicleZone {
        VehicleZone {
            wheel: Some(wheel),
            boxed: None,
            ..VehicleZone::boxed(name, [0.0; 3], [1.0; 3])
        }
    }

    /// A zone called `name` that is the named node `node` of the entity's model, everything
    /// else as it comes.
    pub fn of_node(name: &str, node: &str) -> VehicleZone {
        VehicleZone {
            wheel: None,
            boxed: None,
            node: Some(node.to_owned()),
            ..VehicleZone::boxed(name, [0.0; 3], [1.0; 3])
        }
    }

    /// The same zone with another part.
    pub fn with_part(mut self, part: &str) -> VehicleZone {
        self.part = Some(part.to_owned());
        self
    }

    /// What it is for: `wheel` when it is a wheel's tyre, else its `part`.
    pub fn is_part(&self, part: &str) -> bool {
        if self.wheel.is_some() {
            return part == ZONE_PART_WHEEL;
        }
        self.part.as_deref() == Some(part)
    }

    /// Whether a round that goes through it goes on into it: the cabin (`part: crew`), or an
    /// opening in the wall of another zone, whatever its `part` ([`Self::opens`]): a round
    /// goes through a windscreen into the cab behind it.
    pub fn is_hollow(&self) -> bool {
        self.is_part(ZONE_PART_CREW) || self.opens.is_some()
    }

    /// Its armour on the face whose outward normal, in the entity's own frame, is `normal`
    /// (the one it is most along): the face's own where `faces_mm` gives it, else `armour_mm`.
    pub fn armour_on(&self, normal: [f64; 3]) -> f64 {
        self.faces_mm
            .and_then(|faces| faces.of(normal))
            .unwrap_or(self.armour_mm)
    }

    /// How fast its tank leaks at no health, litres per second.
    pub fn leak_l_per_s_or_default(&self) -> f64 {
        self.leak_l_per_s.unwrap_or(FUEL_LEAK_DEFAULT_L_PER_S)
    }

    /// The health it has: `health_now` where the document gives it (never below 0), else
    /// whole.
    pub fn health_left(&self) -> f64 {
        match self.health_now {
            Some(now) if now.is_finite() => now.max(0.0),
            _ => self.health,
        }
    }

    /// The share of its whole health it has left, 0 to 1.
    pub fn health_share(&self) -> f64 {
        if self.health.is_finite() && self.health > 0.0 {
            (self.health_left() / self.health).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Whether the zone is a wheel's tyre that can puncture: it says how fast it loses air.
    pub fn punctures(&self) -> bool {
        self.wheel.is_some() && self.leak_kpa_per_s.is_some()
    }

    /// The share of its whole health below which its tyre loses air: its `puncture_below`, or
    /// any loss of health.
    pub fn puncture_below_or_default(&self) -> f64 {
        self.puncture_below.unwrap_or(ZONE_PUNCTURE_DEFAULT_BELOW)
    }

    /// The share of the engine's torque an `engine` zone leaves it as its health is now: what
    /// its curve says at the share of its whole health, or the whole torque without a curve.
    pub fn torque_share(&self) -> f64 {
        self.torque_at(self.health_share())
    }

    /// The share of the engine's torque the zone's curve leaves it at `health`, a share of its
    /// whole health: the whole torque without a curve.
    pub fn torque_at(&self, health: f64) -> f64 {
        self.torque_at_health
            .as_ref()
            .map_or(1.0, |curve| curve.at(health))
    }

    /// Its own fields, each within its range, named as the `index`th of the vehicle's zones.
    /// `wheels` are the vehicle's, for the wheel a zone is the tyre of.
    pub(crate) fn validate(
        &self,
        ctx: Ctx,
        index: usize,
        wheels: &[Wheel],
    ) -> Result<(), WorldError> {
        let count = wheels.len();
        let at = |field: &str| format!("vehicle.zones[{index}].{field}");
        if !crate::limits::is_action_name(&self.name) {
            return Err(ctx.invalid(
                at("name"),
                &self.name,
                "it must be 1 to 64 characters, a lowercase letter, then lowercase letters, \
                 digits and `_`, such as \"engine\"",
            ));
        }
        // The shape: one of a wheel's tyre, a box and a model's node.
        let shapes = usize::from(self.wheel.is_some())
            + usize::from(self.boxed.is_some())
            + usize::from(self.node.is_some());
        if shapes > 1 {
            return Err(ctx.invalid(
                at("box"),
                "set",
                "a zone is a wheel's tyre (`wheel`), a box (`box`) or a named node of the \
                 model (`node`): give one",
            ));
        }
        match (self.wheel, &self.boxed, &self.node) {
            (Some(wheel), None, None) => {
                if wheel >= count {
                    return Err(ctx.invalid(
                        at("wheel"),
                        wheel,
                        format!(
                            "it must be the place of a wheel, below the vehicle's {count} wheels: \
                             give 0 to {}",
                            count.saturating_sub(1)
                        ),
                    ));
                }
            }
            (None, Some(ZoneBox { at: centre, size }), None) => {
                for (axis, &v) in centre.iter().enumerate() {
                    ctx.range(
                        || at(&format!("box.at[{axis}]")),
                        v,
                        -MAX_COORDINATE_M,
                        MAX_COORDINATE_M,
                        " metres",
                    )?;
                }
                for (axis, &v) in size.iter().enumerate() {
                    ctx.range(
                        || at(&format!("box.size[{axis}]")),
                        v,
                        ZONE_BOX_MIN_M,
                        ZONE_BOX_MAX_M,
                        " metres",
                    )?;
                }
            }
            (None, None, Some(node)) => {
                ctx.text(at("node"), node, ZONE_NODE_MAX_CHARS)?;
                if node.trim() != node || node.is_empty() {
                    return Err(ctx.invalid(
                        at("node"),
                        node,
                        "it must be the name of a node of the entity's model, such as \"engine\" \
                         or \"engine_collider\"",
                    ));
                }
            }
            (None, None, None) => {
                return Err(ctx.invalid(
                    at("box"),
                    "absent",
                    "a zone needs a shape: give `box` ({at, size} in the entity's own frame), `wheel` \
                     (the place of a wheel in `wheels`) or `node` (a named node of the model)",
                ));
            }
            _ => {}
        }
        // A zone that hangs under a mount's node: not a tyre, and a node's name.
        if let Some(on) = &self.on {
            if self.wheel.is_some() {
                return Err(ctx.invalid(
                    at("on"),
                    format!("{on:?}"),
                    "a zone with `wheel` is a tyre, standing where the component hangs it; leave \
                     `on` out, or make the zone a `box` or a `node` under the mount",
                ));
            }
            ctx.text(at("on"), on, ZONE_NODE_MAX_CHARS)?;
            if on.trim() != on || on.chars().any(char::is_control) {
                return Err(ctx.invalid(
                    at("on"),
                    format!("{on:?}"),
                    "it must be the name of a node of a seat's mount as it is written there, such \
                     as \"ring\" or \"cradle\", without spaces round it",
                ));
            }
        }

        if let Some(part) = &self.part {
            if self.wheel.is_some() && part != ZONE_PART_WHEEL {
                return Err(ctx.invalid(
                    at("part"),
                    part,
                    "a zone with `wheel` is a wheel's tyre; leave `part` out or give \"wheel\"",
                ));
            }
            if part.trim().is_empty() {
                return Err(ctx.invalid(
                    at("part"),
                    "empty",
                    format!(
                        "it must hold at least one character other than a space: {} or a \
                         pack's own name for the part",
                        ZONE_PARTS.join(", ")
                    ),
                ));
            }
            ctx.text(at("part"), part, ZONE_PART_MAX_CHARS)?;
        }
        let fuel = self.wheel.is_none() && self.part.as_deref() == Some("fuel");
        ctx.range(
            at("armour_mm"),
            self.armour_mm,
            0.0,
            ZONE_ARMOUR_MAX_MM,
            " millimetres of rolled homogeneous armour equivalent",
        )?;
        if let Some(faces) = &self.faces_mm {
            if self.boxed.is_none() {
                return Err(ctx.invalid(
                    at("faces_mm"),
                    "set",
                    "only a zone that is a box has faces; give `box` or leave `faces_mm` out",
                ));
            }
            if faces.is_empty() {
                return Err(ctx.invalid(
                    at("faces_mm"),
                    "{}",
                    "it names the armour of at least one face: front, back, left, right, top or \
                     bottom; leave it out for none",
                ));
            }
            for (face, given) in [
                ("front", faces.front),
                ("back", faces.back),
                ("left", faces.left),
                ("right", faces.right),
                ("top", faces.top),
                ("bottom", faces.bottom),
            ] {
                if let Some(v) = given {
                    ctx.range(
                        || at(&format!("faces_mm.{face}")),
                        v,
                        0.0,
                        ZONE_ARMOUR_MAX_MM,
                        " millimetres of rolled homogeneous armour equivalent",
                    )?;
                }
            }
        }
        ctx.range(at("ricochet_deg"), self.ricochet_deg, 0.0, 90.0, " degrees")?;
        ctx.range(at("health"), self.health, 0.0, ZONE_HEALTH_MAX, "")?;
        if !(self.health.is_finite() && self.health > 0.0) {
            return Err(ctx.invalid(
                at("health"),
                self.health,
                "it must be above 0: a zone with no health is disabled before it is hit; give at \
                 least 1",
            ));
        }
        if let Some(capacity) = self.capacity_l {
            if !fuel {
                return Err(ctx.invalid(
                    at("capacity_l"),
                    capacity,
                    "only a fuel tank holds fuel: give \"fuel\" as its `part` or leave \
                     `capacity_l` out",
                ));
            }
            ctx.range(
                at("capacity_l"),
                capacity,
                0.0,
                FUEL_CAPACITY_MAX_L,
                " litres",
            )?;
            if !(capacity.is_finite() && capacity > 0.0) {
                return Err(ctx.invalid(
                    at("capacity_l"),
                    capacity,
                    "it must be above 0: a tank that holds nothing leaves the engine with nothing; \
                     give at least 1 litre, or leave `capacity_l` out for a tank that is not \
                     counted",
                ));
            }
        }
        if let Some(leak) = self.leak_l_per_s {
            if !fuel {
                return Err(ctx.invalid(
                    at("leak_l_per_s"),
                    leak,
                    "only a fuel tank leaks: give \"fuel\" as its `part` or leave \
                     `leak_l_per_s` out",
                ));
            }
            ctx.range(
                at("leak_l_per_s"),
                leak,
                0.0,
                FUEL_LEAK_MAX_L_PER_S,
                " litres per second",
            )?;
        }
        // How an engine's torque falls with its health, how a tyre loses air, and what a kept
        // run leaves of a zone.
        let engine = self.wheel.is_none() && self.part.as_deref() == Some(ZONE_PART_ENGINE);
        if let Some(curve) = &self.torque_at_health {
            if !engine {
                return Err(ctx.invalid(
                    at("torque_at_health"),
                    "set",
                    "only the torque of an engine falls with its health: give \"engine\" as its \
                     `part`, or leave `torque_at_health` out",
                ));
            }
            curve.validate(ctx, &at("torque_at_health"), |point| {
                at(&format!("torque_at_health[{point}]"))
            })?;
        }
        if let Some(below) = self.puncture_below {
            if self.leak_kpa_per_s.is_none() {
                return Err(ctx.invalid(
                    at("puncture_below"),
                    below,
                    "it says below what health the tyre loses the air that `leak_kpa_per_s` \
                     names: give that too, or leave `puncture_below` out",
                ));
            }
            ctx.range(
                at("puncture_below"),
                below,
                0.0,
                1.0,
                " as a share of the zone's whole health",
            )?;
        }
        if let Some(leak) = self.leak_kpa_per_s {
            let tyre = self
                .wheel
                .and_then(|wheel| wheels.get(wheel))
                .is_some_and(|wheel| wheel.has_tyre());
            if !tyre {
                let expected = if self.wheel.is_none() {
                    "only a wheel's tyre holds air: give `wheel`, or leave `leak_kpa_per_s` out"
                } else {
                    "that wheel has no tyre to lose air: give it one (`wheel_mass_kg` or a \
                     `tyre_...` field), or leave `leak_kpa_per_s` out"
                };
                return Err(ctx.invalid(at("leak_kpa_per_s"), leak, expected));
            }
            ctx.range(
                at("leak_kpa_per_s"),
                leak,
                0.0,
                TYRE_LEAK_MAX_KPA_PER_S,
                " kilopascals per second",
            )?;
            if leak == 0.0 {
                return Err(ctx.invalid(
                    at("leak_kpa_per_s"),
                    leak,
                    "it must be above 0: a tyre that loses no air does not puncture; leave \
                     `leak_kpa_per_s` out",
                ));
            }
        }
        if let Some(now) = self.health_now
            && !(now.is_finite() && now >= 0.0 && now <= self.health)
        {
            return Err(ctx.invalid(
                at("health_now"),
                now,
                format!(
                    "it must be a finite number from 0 to the zone's health of {}: the health \
                     it has now",
                    self.health
                ),
            ));
        }
        if let Some(fuel) = self.fuel_l {
            match self.capacity_l {
                Some(capacity) if fuel.is_finite() && (0.0..=capacity).contains(&fuel) => {}
                _ => {
                    return Err(ctx.invalid(
                        at("fuel_l"),
                        fuel,
                        format!(
                            "it must be a finite number from 0 to the tank's `capacity_l` of {} \
                             litres: only the tank of a fuel zone holds fuel",
                            self.capacity_l.unwrap_or(0.0)
                        ),
                    ));
                }
            }
        }
        if let Some(pressure) = self.tyre_pressure_kpa {
            if !self.punctures() {
                return Err(ctx.invalid(
                    at("tyre_pressure_kpa"),
                    pressure,
                    "only a tyre that can puncture has a pressure of its own: give \
                     `leak_kpa_per_s`, or leave `tyre_pressure_kpa` out",
                ));
            }
            ctx.range(
                at("tyre_pressure_kpa"),
                pressure,
                0.0,
                TYRE_PRESSURE_MAX_KPA,
                " kilopascals",
            )?;
        }
        Ok(())
    }
}

fn default_zone_ricochet() -> f64 {
    ZONE_RICOCHET_DEFAULT_DEG
}

fn is_default_zone_ricochet(v: &f64) -> bool {
    *v == ZONE_RICOCHET_DEFAULT_DEG
}

fn default_zone_health() -> f64 {
    ZONE_HEALTH_DEFAULT
}

fn is_default_zone_health(v: &f64) -> bool {
    *v == ZONE_HEALTH_DEFAULT
}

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
    /// Where the eyes of the player seated here are, in the entity's own frame: the model's
    /// camera socket (`socket_camera_<id>`, `docs/design/physics.md`, *The model of a
    /// vehicle*). The first-person camera of the seat stands there; left out, a standing eye
    /// over `position`, as before. Not simulation state: nothing of it is hashed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye: Option<[f64; 3]>,
    /// Whether the seat is entered from outside, through its door at `exit`: the nearest free
    /// seat with one is taken by `vehicle.enter` without a `seat`, and by a character's
    /// `interact` beside the vehicle. A seat without a door (a gunner's on the roof) is
    /// reached from inside, by `seat_next` and `seat_previous`. Left out: true. Written only
    /// when false.
    #[serde(default = "is_true")]
    #[serde(skip_serializing_if = "is_true")]
    pub door: bool,
    /// Whether the one seated here may use the weapon it carries of its own (since
    /// 2026-12-09; `docs/design/physics.md`, *Seats*): `false` keeps that weapon quiet while
    /// the character sits there, whatever its input's `fire`, `aiming` and `reload` say, and
    /// the picture draws nothing in its hands. It says nothing of a `mount`: a gunner serves it as ever.
    /// Left out: true, the weapon is used as it is on foot. Written only when false.
    #[serde(default = "is_true")]
    #[serde(skip_serializing_if = "is_true")]
    pub weapons: bool,
    /// How the one in the seat is posed (since 2026-12-09; `docs/design/physics.md`, *Seats*):
    /// `sit` or `stand`. A standing occupant (a gunner in a ring) stands with its feet on the
    /// floor at `position`, its eyes a standing body's over it, and the weapon it carries of
    /// its own (where `weapons` lets it) aims from there. Left out: `sit`. Written only when
    /// `stand`.
    #[serde(skip_serializing_if = "SeatPosture::is_sit")]
    pub posture: SeatPosture,
    /// Where the seated body's hips rest, in the entity's own frame (since 2026-12-09): the
    /// point between the joints of its hips, a hand over the cushion's top. With it the
    /// seated pose is solved from the seat: the hips go there and the legs fold to the feet
    /// (`feet`, else the floor at `position`'s height), knees up on a low seat; the eyes of
    /// the one seated are over it ([`seated_eye_rise`]), for its camera and for the shots of
    /// its own weapon. Over the floor by more than 0 and at most [`SEAT_CUSHION_MAX_M`], and
    /// at most [`SEAT_FIT_REACH_M`] from `position` along the floor. Only a seat that sits.
    /// Left out: today's seated pose, a fixed drop from the stance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cushion: Option<[f64; 3]>,
    /// Where the seated body's feet rest, in the entity's own frame (since 2026-12-09): the
    /// point on the floor between its soles, at most [`SEAT_FIT_REACH_M`] from the cushion.
    /// Only with a `cushion`. Left out: on the floor at `position`'s height, ahead of the hips
    /// as far as the legs fold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feet: Option<[f64; 3]>,
    /// The clip of the occupant's own model that poses it here (since 2026-12-23), by name, in
    /// place of the engine's sitting or standing pose: a loop with its base at `position`,
    /// its hips moved onto the `cushion` of a seat that has one. A model without the clip is
    /// posed by the engine, and the picture says so. For the picture alone: the simulation
    /// keeps the body the `posture`, the `cushion` and the `eye` say. Left out: the engine's
    /// pose. 1 to 200 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// Where the occupant's hands go (since 2026-12-23): points of the vehicle, each on a part
    /// that may turn ([`crate::HandPoint`]). It holds no weapon of its own then: that one is
    /// drawn where it is stowed. For the picture alone. Left out: the pose's own hands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hands: Option<crate::SeatHands>,
    /// The steering wheel before this seat (since 2026-12-23), turned with the vehicle's
    /// steering ([`crate::SteeringWheel`]). For the picture alone. Left out: none is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steering_wheel: Option<crate::SteeringWheel>,
    /// The ring mount a gunner seated here traverses and fires (`docs/design/physics.md`,
    /// *A ring mount*): the nodes of the model that turn, the launcher, the limits and the
    /// rates. Left out: nobody seated here serves a weapon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mount: Option<crate::RingMount>,
    /// The actuators the one seated here drives, and the action of its input that drives each
    /// (`docs/design/physics.md`, *Actuators*): a control's `axis` names an action the controls
    /// declare (`Input::actions`), and its value, -1 to 1, moves that actuator's target at its
    /// speed. At most [`SEAT_CONTROLS_MAX`], each actuator once. Left out: none. Not written
    /// when left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<SeatControl>,
}

/// A control of a seat: the `axis` of the occupant's input (an action a pack declares, its
/// value -1 to 1) drives the `actuator`, a joint entity's, toward its target at its speed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatControl {
    /// The entity whose `joint` has the actuator, by id. It must hang from the vehicle: the
    /// chain of the joints' `other`s from it ends at the vehicle's entity.
    pub actuator: crate::entity::EntityId,
    /// The name of the action whose value drives it: an action's name, as the controls declare
    /// it (1 to 64 characters, a lowercase letter, then lowercase letters, digits and `_`).
    pub axis: String,
}

/// How the one in a seat is posed ([`Seat::posture`]): sitting, unless the seat says it
/// stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SeatPosture {
    /// It sits: its hips on the cushion, its legs folded.
    #[default]
    Sit,
    /// It stands on the seat's floor: a gunner in a ring.
    Stand,
}

impl SeatPosture {
    /// Whether it sits: the default, which a seat does not write.
    pub fn is_sit(&self) -> bool {
        *self == SeatPosture::Sit
    }
}

/// Where a character sits as a kept world holds it (`docs/design/physics.md`, *Seats*, since
/// 2026-12-20): the vehicle and its seat, by id. A run kept with `sim.stop {keep: true}`
/// writes it into the `seated` of every character it left in a seat
/// ([`crate::Character::seated`]), and a start seats the character there again. While the
/// world plays who sits where is the run's state; the document has none of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatTaken {
    /// The vehicle.
    pub vehicle: EntityId,
    /// The id of the seat in the vehicle's `seats` ([`Seat::id`]): it stays the seat's while
    /// the list changes around it.
    pub seat: String,
}

/// The highest a seat's `cushion` stands over its floor, metres: a bar stool's.
pub const SEAT_CUSHION_MAX_M: f64 = 1.5;
/// The furthest a seat's `cushion` stands from its `position` along the floor, and its
/// `feet` from its `cushion`, metres: what a body's legs span and a little more.
pub const SEAT_FIT_REACH_M: f64 = 1.5;
/// Where the joints of a standing body's hips are, as a share of its height: half of it and
/// a little more, as people measure.
pub const SEAT_HIPS_SHARE: f64 = 0.52;

/// How far the eyes of a body sitting upright are over the joints of its hips, metres, for a
/// character `height_m` tall with its eyes `eye_height_m` over its feet: what the legs took
/// away from a standing body's eyes, `eye_height_m` less [`SEAT_HIPS_SHARE`] of its height.
/// 0 for measures that are not numbers or give less.
pub fn seated_eye_rise(height_m: f64, eye_height_m: f64) -> f64 {
    let rise = eye_height_m - SEAT_HIPS_SHARE * height_m;
    if rise.is_finite() { rise.max(0.0) } else { 0.0 }
}

/// A seat's `cushion` and `feet` in the frame of the one seated there, for a host that poses
/// it: metres from the seat's `position`, `x` to its right, `y` up, `-z` ahead (the model's
/// axes), turned by the seat's `yaw_deg` ([`Seat::fit`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeatFit {
    /// Where the hips' joints rest.
    pub hips: [f64; 3],
    /// Where the soles rest, between them; `None`: on the floor at the seat's `position`,
    /// ahead of the hips as far as the legs fold.
    pub feet: Option<[f64; 3]>,
}

/// Whether a flag is on: the default of a seat's `door`.
fn is_true(flag: &bool) -> bool {
    *flag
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
    eye: Option<[f64; 3]>,
    #[serde(default = "seat_door_default")]
    door: bool,
    #[serde(default = "seat_weapons_default", deserialize_with = "seat_weapons")]
    weapons: bool,
    #[serde(default, deserialize_with = "seat_posture")]
    posture: SeatPosture,
    cushion: Option<[f64; 3]>,
    feet: Option<[f64; 3]>,
    clip: Option<String>,
    hands: Option<crate::SeatHands>,
    steering_wheel: Option<crate::SteeringWheel>,
    #[serde(default)]
    mount: Option<crate::RingMount>,
    #[serde(default)]
    controls: Vec<SeatControl>,
}

/// A seat's `posture` as a file gives it: `"sit"` or `"stand"`. Anything else is refused
/// naming the field and the values it takes.
fn seat_posture<'de, D>(deserializer: D) -> Result<SeatPosture, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let text = String::deserialize(deserializer).map_err(|why| {
        serde::de::Error::custom(format!(
            "`posture` of a seat must be \"sit\" or \"stand\": {why}"
        ))
    })?;
    match text.as_str() {
        "sit" => Ok(SeatPosture::Sit),
        "stand" => Ok(SeatPosture::Stand),
        other => Err(serde::de::Error::custom(format!(
            "`posture` of a seat must be \"sit\" or \"stand\", not \"{}\"",
            other.chars().take(32).collect::<String>()
        ))),
    }
}

/// A seat's `door` when a file leaves it out.
fn seat_door_default() -> bool {
    true
}

/// A seat's `weapons` when a file leaves it out: the occupant may use its own weapon, as it
/// always could before the field existed.
fn seat_weapons_default() -> bool {
    true
}

/// A seat's `weapons` as a file gives it: true or false. Anything else is refused naming the
/// field, with the reason (a plain boolean's message names no field of the seat).
fn seat_weapons<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    bool::deserialize(deserializer).map_err(|why| {
        serde::de::Error::custom(format!("`weapons` of a seat must be true or false: {why}"))
    })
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
            eye: fields.eye,
            door: fields.door,
            weapons: fields.weapons,
            posture: fields.posture,
            cushion: fields.cushion,
            feet: fields.feet,
            clip: fields.clip,
            hands: fields.hands,
            steering_wheel: fields.steering_wheel,
            mount: fields.mount,
            controls: fields.controls,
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
            eye: None,
            door: true,
            weapons: true,
            posture: SeatPosture::Sit,
            cushion: None,
            feet: None,
            clip: None,
            hands: None,
            steering_wheel: None,
            mount: None,
            controls: Vec::new(),
        }
    }

    /// The same seat with another role.
    pub fn with_role(mut self, role: &str) -> Seat {
        self.role = role.to_owned();
        self
    }

    /// The same seat, saying whether the one in it may use the weapon it carries of its own
    /// ([`Seat::weapons`]).
    pub fn with_weapons(mut self, weapons: bool) -> Seat {
        self.weapons = weapons;
        self
    }

    /// The same seat, its occupant standing ([`Seat::posture`]).
    pub fn standing(mut self) -> Seat {
        self.posture = SeatPosture::Stand;
        self
    }

    /// The same seat, fitted: the hips on `cushion` and the feet on `feet` (or the floor),
    /// both in the entity's own frame ([`Seat::cushion`], [`Seat::feet`]).
    pub fn with_cushion(mut self, cushion: [f64; 3], feet: Option<[f64; 3]>) -> Seat {
        self.cushion = Some(cushion);
        self.feet = feet;
        self
    }

    /// Whether the one in the seat stands ([`Seat::posture`]).
    pub fn stands(&self) -> bool {
        self.posture == SeatPosture::Stand
    }

    /// The seat's cushion and feet in the frame of the one seated there ([`SeatFit`]): `None`
    /// for a seat without a cushion and a seat whose occupant stands, which are posed as they
    /// always were. Not simulation state: a host reads it to pose the body.
    pub fn fit(&self) -> Option<SeatFit> {
        if self.stands() {
            return None;
        }
        let cushion = self.cushion?;
        let (sin, cos) = gamecraft_math::deg_to_rad(self.yaw_deg).psin_cos();
        let local = |p: [f64; 3]| {
            let (dx, dy, dz) = (
                p[0] - self.position[0],
                p[1] - self.position[1],
                p[2] - self.position[2],
            );
            [dx * cos - dz * sin, dy, dx * sin + dz * cos]
        };
        Some(SeatFit {
            hips: local(cushion),
            feet: self.feet.map(local),
        })
    }

    /// Where the eyes of a character `height_m` tall, with its eyes `eye_height_m` over its
    /// feet, are when it sits in this seat, in the entity's own frame: its `eye` where it
    /// has one; else over the `cushion` by [`seated_eye_rise`] in a seat that has one; `None`
    /// otherwise (a standing body's eyes over `position`, as ever).
    pub fn seated_eye(&self, height_m: f64, eye_height_m: f64) -> Option<[f64; 3]> {
        if let Some(eye) = self.eye {
            return Some(eye);
        }
        if self.stands() {
            return None;
        }
        let [x, y, z] = self.cushion?;
        Some([x, y + seated_eye_rise(height_m, eye_height_m), z])
    }

    /// Whether the one seated here may use the weapon it carries of its own: the seat's
    /// `weapons`, true unless the document says else. Not simulation state: it is read where
    /// an input reaches that weapon.
    pub fn own_weapons(&self) -> bool {
        self.weapons
    }

    /// Whether the seat is entered from outside, through its door.
    pub fn has_door(&self) -> bool {
        self.door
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
        if let Some(eye) = &self.eye {
            for (axis, &v) in eye.iter().enumerate() {
                ctx.range(
                    || at(&format!("eye[{axis}]")),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        ctx.range(at("yaw_deg"), self.yaw_deg, -180.0, 180.0, " degrees")?;
        self.validate_fit(ctx, &at)?;
        if let Some(clip) = &self.clip {
            ctx.id(at("clip"), clip)?;
        }
        crate::seat_hands::validate(
            self.hands.as_ref(),
            self.steering_wheel.as_ref(),
            self.mount.as_ref(),
            self.position,
            ctx,
            &at,
        )?;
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
        if let Some(mount) = &self.mount {
            mount.validate(ctx, index)?;
        }
        if self.controls.len() > SEAT_CONTROLS_MAX {
            return Err(ctx.invalid(
                at("controls"),
                format!("{} controls", self.controls.len()),
                format!("it must hold at most {SEAT_CONTROLS_MAX} controls; give fewer"),
            ));
        }
        for (place, control) in self.controls.iter().enumerate() {
            let here = |field: &str| at(&format!("controls[{place}].{field}"));
            if !crate::limits::is_action_name(&control.axis) {
                return Err(ctx.invalid(
                    here("axis"),
                    &control.axis,
                    "it must be 1 to 64 characters, a lowercase letter, then lowercase letters, \
                     digits and `_`, the name of an action the controls declare",
                ));
            }
            if let Some(first) = self
                .controls
                .iter()
                .take(place)
                .position(|other| other.actuator == control.actuator)
            {
                return Err(ctx.invalid(
                    here("actuator"),
                    format!("entity {}", control.actuator),
                    format!(
                        "this seat already drives it (controls[{first}].actuator); name each \
                         actuator once"
                    ),
                ));
            }
        }
        Ok(())
    }
}

impl Seat {
    /// The fields that fit the seated pose to the seat: `cushion` and `feet` within the world
    /// and within reach of each other, the cushion over the floor, and none of them on a seat
    /// whose occupant stands. `at` names a field of this seat.
    fn validate_fit(&self, ctx: Ctx, at: &dyn Fn(&str) -> String) -> Result<(), WorldError> {
        for (field, point) in [("cushion", &self.cushion), ("feet", &self.feet)] {
            if let Some(point) = point {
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
        }
        if self.stands() {
            for (field, given) in [("cushion", self.cushion), ("feet", self.feet)] {
                if given.is_some() {
                    return Err(ctx.invalid(
                        at(field),
                        "given",
                        format!(
                            "a seat whose `posture` is \"stand\" has no `{field}`: its occupant \
                             stands on the floor at `position`; leave `{field}` out, or give \
                             `posture` \"sit\""
                        ),
                    ));
                }
            }
            return Ok(());
        }
        let Some(cushion) = self.cushion else {
            if self.feet.is_some() {
                return Err(ctx.invalid(
                    at("feet"),
                    "given without a cushion",
                    "the feet are fitted with the hips: give `cushion` too, or leave `feet` out",
                ));
            }
            return Ok(());
        };
        let (floor, of) = match self.feet {
            Some(feet) => (feet[1], "`feet`"),
            None => (self.position[1], "`position`"),
        };
        let over = cushion[1] - floor;
        if !(over > 0.0 && over <= SEAT_CUSHION_MAX_M) {
            return Err(ctx.invalid(
                at("cushion[1]"),
                cushion[1],
                format!(
                    "the cushion must stand over the floor ({of}'s height, {floor} m) by more \
                     than 0 and at most {SEAT_CUSHION_MAX_M} m: at most {}",
                    floor + SEAT_CUSHION_MAX_M
                ),
            ));
        }
        let along = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).phypot(a[2] - b[2]);
        let aside = along(cushion, self.position);
        if aside > SEAT_FIT_REACH_M {
            return Err(ctx.invalid(
                at("cushion"),
                format!("{aside:.3} m from `position` along the floor"),
                format!(
                    "the cushion must be at most {SEAT_FIT_REACH_M} m from the seat's \
                     `position` along the floor"
                ),
            ));
        }
        if let Some(feet) = self.feet {
            let apart = along(feet, cushion);
            if apart > SEAT_FIT_REACH_M {
                return Err(ctx.invalid(
                    at("feet"),
                    format!("{apart:.3} m from `cushion` along the floor"),
                    format!(
                        "the feet must be at most {SEAT_FIT_REACH_M} m from the cushion along \
                         the floor"
                    ),
                ));
            }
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
    /// How many steps of the wheels the vehicle's simulation runs in each tick, 1 to
    /// [`VEHICLE_WHEEL_SUBSTEPS_MAX`]: the springs, the dampers and the tyres are stepped
    /// this many times between two steps of the body (`docs/design/vehicle-dynamics.md`,
    /// *Principles*). Left out: [`VEHICLE_WHEEL_SUBSTEPS_DEFAULT`]. Written only when not
    /// the default.
    #[serde(
        default = "default_wheel_substeps",
        skip_serializing_if = "is_default_wheel_substeps"
    )]
    pub wheel_substeps: u32,
    /// Its anti-roll bars, in the order they are listed: a torsion spring between two wheels
    /// of an axle, each wheel on at most one bar. None by default. Written only when not
    /// empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anti_roll: Vec<AntiRollBar>,
    /// The engine, clutch, gearbox, axles and transfer case behind the wheels with `drive`
    /// (`docs/design/vehicle-dynamics.md`, *Step 3*). Left out: the engine is `engine_force_n`,
    /// a force at the driven wheels' contacts, as before. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drivetrain: Option<Drivetrain>,
    /// The brakes as a torque on each wheel, split front to rear, with a handbrake. Left
    /// out: `brake_force_n`, a force split evenly over the wheels, as before. Written only
    /// when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brakes: Option<Brakes>,
    /// The steering of the vehicle: how fast the steering wheels move towards the angle
    /// asked of them, falling with the speed, and how the tyres' self-aligning moment moves
    /// them back towards straight once the driver lets go ([`Steering`];
    /// `docs/design/physics.md`, *Vehicles*). Left out: the wheels take the asked angle at
    /// once and keep it, as before. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steering: Option<Steering>,
    /// Its tracks (`docs/design/vehicle-dynamics.md`, *Tracks*): two bands, each on the road
    /// wheels it names among `wheels`. A vehicle with the block stands on its bands: each
    /// band is one sprocket, its road wheels turn together, and the `steer` of the input
    /// brakes the band on the inside of the turn instead of turning wheels. Left out: every
    /// wheel is its own, as before. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracks: Option<crate::vehicle_tracks::Tracks>,
    /// Its hit zones, at most [`VEHICLE_ZONES_MAX`], in the order they are listed and
    /// inspected: the parts a round can meet, each with its armour and its health
    /// (`docs/design/physics.md`, *Vehicle damage*). A vehicle with zones is not a wall to a
    /// round: the round meets its zones. Left out or empty: the entity's shape or model is
    /// what a round meets, as before. Written only when not empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<VehicleZone>,
    /// How it sounds: its engine by its speed and load, the cabin from a seat inside it and
    /// its tyres by the ground and the speed (`docs/design/sound.md`, *Engines*). Left out:
    /// it does not sound. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<VehicleSound>,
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
            wheel_substeps: default_wheel_substeps(),
            anti_roll: Vec::new(),
            drivetrain: None,
            brakes: None,
            steering: None,
            tracks: None,
            zones: Vec::new(),
            sound: None,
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
        if self.wheel_substeps < 1 || self.wheel_substeps > VEHICLE_WHEEL_SUBSTEPS_MAX {
            return Err(ctx.invalid(
                "vehicle.wheel_substeps",
                self.wheel_substeps,
                format!(
                    "it must be a whole number from 1 to {VEHICLE_WHEEL_SUBSTEPS_MAX} (the \
                     steps of the wheels in each tick)"
                ),
            ));
        }
        // Each bar joins two different wheels, and a wheel is on at most one bar.
        let mut bar_of: Vec<Option<usize>> = vec![None; self.wheels.len()];
        for (index, bar) in self.anti_roll.iter().enumerate() {
            let at = |field: &str| format!("vehicle.anti_roll[{index}].{field}");
            ctx.range(
                || at("n_per_m"),
                bar.n_per_m,
                0.0,
                ANTI_ROLL_MAX_N_PER_M,
                " newtons per metre",
            )?;
            let [left, right] = bar.wheels;
            if left == right {
                return Err(ctx.invalid(
                    at("wheels"),
                    format!("[{left}, {right}]"),
                    "the two wheels must be different: a bar joins the left and the right wheel \
                     of an axle, such as [0, 1]",
                ));
            }
            for (side, &wheel) in bar.wheels.iter().enumerate() {
                let wheel_at = || format!("vehicle.anti_roll[{index}].wheels[{side}]");
                if wheel >= self.wheels.len() {
                    return Err(ctx.invalid(
                        wheel_at,
                        wheel,
                        format!(
                            "it must be the place of a wheel, below the vehicle's {} wheels: \
                             give 0 to {}",
                            self.wheels.len(),
                            self.wheels.len() - 1
                        ),
                    ));
                }
                if let Some(Some(other)) = bar_of.get(wheel) {
                    return Err(ctx.invalid(
                        wheel_at,
                        wheel,
                        format!(
                            "wheel {wheel} is already on anti_roll[{other}]: a wheel is on at \
                             most one bar"
                        ),
                    ));
                }
                if let Some(slot) = bar_of.get_mut(wheel) {
                    *slot = Some(index);
                }
            }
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
        if let Some(drivetrain) = &self.drivetrain {
            drivetrain.validate(ctx, &self.wheels)?;
        }
        if let Some(brakes) = &self.brakes {
            brakes.validate(ctx, &self.wheels)?;
        }
        if let Some(tracks) = &self.tracks {
            tracks.validate(ctx, &self.wheels)?;
        }
        if let Some(steering) = &self.steering {
            steering.validate(ctx)?;
            if !self.wheels.iter().any(|wheel| wheel.steer) {
                return Err(ctx.invalid(
                    "vehicle.steering",
                    "a steering block",
                    "a steering block turns the wheels that steer, and no wheel of this vehicle has \
                     steer true; give at least one wheel steer true, or leave the steering out",
                ));
            }
        }
        if self.zones.len() > VEHICLE_ZONES_MAX {
            return Err(ctx.invalid(
                "vehicle.zones",
                format!("{} zones", self.zones.len()),
                format!(
                    "it must hold at most {VEHICLE_ZONES_MAX} zones; give fewer or split the \
                     vehicle"
                ),
            ));
        }
        for (index, zone) in self.zones.iter().enumerate() {
            zone.validate(ctx, index, &self.wheels)?;
            // A zone under a mount's node: one mount of this vehicle names it.
            if let Some(on) = zone.on.as_deref() {
                let at = format!("vehicle.zones[{index}].on");
                match self.mount_of_node(on) {
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        let any = self.seats.iter().any(|seat| seat.mount.is_some());
                        return Err(ctx.invalid(
                            at,
                            format!("{on:?}"),
                            if any {
                                format!(
                                    "it must be the `ring` or the `cradle` of a seat's mount: the \
                                     nodes the mounts of this vehicle name are {}; give one of \
                                     them, or leave `on` out",
                                    self.mount_nodes().join(", ")
                                )
                            } else {
                                "it must be the `ring` or the `cradle` of a seat's mount, and this \
                                 vehicle has no seat with a mount; give a seat a `mount` \
                                 (vehicle.seats[i].mount), or leave `on` out"
                                    .to_owned()
                            },
                        ));
                    }
                    Err(seats) => {
                        return Err(ctx.invalid(
                            at,
                            format!("{on:?}"),
                            format!(
                                "two seats' mounts have a node named so (the seats {}): give each \
                                 mount its own node names, or hang the zone under a node only one \
                                 names",
                                seats.join(", ")
                            ),
                        ));
                    }
                }
            }
            // An opening in the wall of another zone: one other zone of this vehicle, a box
            // or a node and no opening itself.
            if let Some(opens) = zone.opens.as_deref() {
                let at = format!("vehicle.zones[{index}].opens");
                if zone.wheel.is_some() {
                    return Err(ctx.invalid(
                        at,
                        format!("{opens:?}"),
                        "a zone with `wheel` is a tyre, and no opening in anything: leave \
                         `opens` out, or make the zone a `box` or a `node` in the wall of \
                         another zone",
                    ));
                }
                if !crate::limits::is_action_name(opens) {
                    return Err(ctx.invalid(
                        at,
                        format!("{opens:?}"),
                        "it must be the name of another zone of this vehicle: 1 to 64 \
                         characters, a lowercase letter, then lowercase letters, digits and \
                         `_`, such as \"cab\"",
                    ));
                }
                if opens == zone.name {
                    return Err(ctx.invalid(
                        at,
                        format!("{opens:?}"),
                        "an opening is in the wall of another zone, not in its own; give the \
                         name of the zone whose wall it is in",
                    ));
                }
                let walls: Vec<usize> = self
                    .zones
                    .iter()
                    .enumerate()
                    .filter(|(_, other)| other.name == opens)
                    .map(|(place, _)| place)
                    .collect();
                let others: Vec<String> = self
                    .zones
                    .iter()
                    .filter(|other| other.name != zone.name)
                    .map(|other| format!("\"{}\"", other.name))
                    .collect();
                match walls.as_slice() {
                    [] => {
                        return Err(ctx.invalid(
                            at,
                            format!("{opens:?}"),
                            if others.is_empty() {
                                "it must be the name of another zone of this vehicle, and \
                                 this vehicle has no other zone: give the zone whose wall it \
                                 is in, or leave `opens` out"
                                    .to_owned()
                            } else {
                                format!(
                                    "it must be the name of another zone of this vehicle: the \
                                     zones are {}; give one of them, or leave `opens` out",
                                    others.join(", ")
                                )
                            },
                        ));
                    }
                    [wall] => {
                        let Some(wall) = self.zones.get(*wall) else {
                            continue;
                        };
                        if wall.wheel.is_some() {
                            return Err(ctx.invalid(
                                at,
                                format!("{opens:?}"),
                                "a tyre is no wall: give the name of a zone that is a `box` \
                                 or a `node`, or leave `opens` out",
                            ));
                        }
                        if let Some(further) = wall.opens.as_deref() {
                            return Err(ctx.invalid(
                                at,
                                format!("{opens:?}"),
                                format!(
                                    "that zone is itself an opening, in the wall of \
                                     \"{further}\": an opening is in a wall, not in another \
                                     opening; give the name of a zone that opens nothing"
                                ),
                            ));
                        }
                    }
                    _ => {
                        let places: Vec<String> = walls
                            .iter()
                            .map(|place| format!("zones[{place}]"))
                            .collect();
                        return Err(ctx.invalid(
                            at,
                            format!("{opens:?}"),
                            format!(
                                "more than one zone of this vehicle is named so ({}): give each \
                                 zone its own name, then say which one's wall this zone is in",
                                places.join(", ")
                            ),
                        ));
                    }
                }
            }
            // A name given twice: the first is kept, the second refused, naming the first.
            if let Some(first) = self
                .zones
                .get(..index)
                .and_then(|before| before.iter().position(|other| other.name == zone.name))
            {
                return Err(ctx.invalid(
                    format!("vehicle.zones[{index}].name"),
                    &zone.name,
                    format!(
                        "it is the name of zones[{first}] already; give each zone its own name"
                    ),
                ));
            }
        }
        if let Some(sound) = &self.sound {
            sound.validate(ctx)?;
        }
        Ok(())
    }

    /// The zone of `name`, when it has one.
    pub fn zone(&self, name: &str) -> Option<(usize, &VehicleZone)> {
        self.zones
            .iter()
            .enumerate()
            .find(|(_, zone)| zone.name == name)
    }

    /// The seat whose mount names the node `node` as its `ring` or its `cradle`: the seat's
    /// index and whether it is the cradle. `Ok(None)` when no seat with a mount names it;
    /// `Err` with the quoted ids of the seats whose mounts do when more than one does (the document
    /// refuses a zone that hangs under such a node, naming them).
    pub fn mount_of_node(&self, node: &str) -> Result<Option<(usize, bool)>, Vec<String>> {
        let found: Vec<(usize, bool)> = self
            .seats
            .iter()
            .enumerate()
            .filter_map(|(index, seat)| {
                let mount = seat.mount.as_ref()?;
                if mount.cradle == node {
                    Some((index, true))
                } else if mount.ring == node {
                    Some((index, false))
                } else {
                    None
                }
            })
            .collect();
        match found.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(*one)),
            _ => Err(found
                .iter()
                .filter_map(|(index, _)| {
                    self.seats
                        .get(*index)
                        .map(|seat| format!("\"{}\"", seat.id))
                })
                .collect()),
        }
    }

    /// The nodes the mounts of the seats name, as a sentence lists them: `"ring" (seat
    /// "gunner")`, the ring before the cradle of each seat with a mount.
    fn mount_nodes(&self) -> Vec<String> {
        self.seats
            .iter()
            .filter_map(|seat| seat.mount.as_ref().map(|mount| (seat, mount)))
            .flat_map(|(seat, mount)| {
                [
                    format!("\"{}\" (seat \"{}\")", mount.ring, seat.id),
                    format!("\"{}\" (seat \"{}\")", mount.cradle, seat.id),
                ]
            })
            .collect()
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

/// The steering of a vehicle (`docs/design/physics.md`, *Vehicles*): how fast its steering
/// wheels move towards the angle asked of them, and how the tyres' self-aligning moment
/// moves them once the driver lets go (`docs/design/vehicle-dynamics.md`, *Step 8*). While
/// the driver asks an angle the wheels turn towards it at a rate that falls with the speed,
/// so a driver cannot swing them from lock to lock at pace. Asked nothing (a `steer` of 0),
/// they are released: the angle and how fast it changes are the steering's own state, moved
/// by the moment of each tyre's pneumatic trail against the steering's inertia and damping,
/// so a steering that is let go of in a turn comes back towards straight as the car rolls
/// and stays where it is at a standstill.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Steering {
    /// How fast a steering wheel turns towards the angle asked of it at a standstill:
    /// degrees of road wheel per second, [`STEER_RATE_MIN_DPS`] to [`STEER_RATE_MAX_DPS`] (50
    /// takes a 25-degree lock from the centre to full lock in half a second). Required.
    pub rate_dps: f64,
    /// The speed at which the wheels turn half as fast as at a standstill, metres per second,
    /// [`STEER_HALF_RATE_MIN_MPS`] to [`STEER_HALF_RATE_MAX_MPS`]. Left out:
    /// [`STEER_HALF_RATE_DEFAULT_MPS`]. Written only when not the default.
    #[serde(
        default = "default_half_rate",
        skip_serializing_if = "is_default_half_rate"
    )]
    pub half_rate_mps: f64,
    /// The inertia of the steering about the steering wheels' axes, kilograms times metres
    /// squared, [`STEER_INERTIA_MIN_KG_M2`] to [`STEER_INERTIA_MAX_KG_M2`]: what the tyres'
    /// self-aligning moment has to turn. Left out: [`STEER_INERTIA_DEFAULT_KG_M2`]. Written
    /// only when not the default.
    #[serde(
        default = "default_steering_inertia",
        skip_serializing_if = "is_default_steering_inertia"
    )]
    pub inertia_kg_m2: f64,
    /// The damping of the steering, newton-metre-seconds: the moment that opposes how fast
    /// the steering wheels turn about their axes, [`STEER_DAMPING_MIN_NM_S`] to
    /// [`STEER_DAMPING_MAX_NM_S`]. Left out: [`STEER_DAMPING_DEFAULT_NM_S`]. Written only
    /// when not the default.
    #[serde(
        default = "default_steering_damping",
        skip_serializing_if = "is_default_steering_damping"
    )]
    pub damping_nm_s: f64,
}

impl Steering {
    /// How fast the steering wheels turn, degrees per second, at `speed_mps`: the rate at a
    /// standstill over `1 + (speed / half_rate_mps)^2`, so half of it at `half_rate_mps` and
    /// a fifth at twice it. A speed that is not finite counts as a standstill.
    pub fn rate_dps_at(&self, speed_mps: f64) -> f64 {
        let speed = if speed_mps.is_finite() {
            speed_mps.abs()
        } else {
            0.0
        };
        let over = speed / self.half_rate_mps;
        self.rate_dps / (1.0 + over * over)
    }

    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "vehicle.steering.rate_dps",
            self.rate_dps,
            STEER_RATE_MIN_DPS,
            STEER_RATE_MAX_DPS,
            " degrees per second",
        )?;
        ctx.range(
            "vehicle.steering.half_rate_mps",
            self.half_rate_mps,
            STEER_HALF_RATE_MIN_MPS,
            STEER_HALF_RATE_MAX_MPS,
            " metres per second",
        )?;
        ctx.range(
            "vehicle.steering.inertia_kg_m2",
            self.inertia_kg_m2,
            STEER_INERTIA_MIN_KG_M2,
            STEER_INERTIA_MAX_KG_M2,
            " kilograms times metres squared",
        )?;
        ctx.range(
            "vehicle.steering.damping_nm_s",
            self.damping_nm_s,
            STEER_DAMPING_MIN_NM_S,
            STEER_DAMPING_MAX_NM_S,
            " newton-metre-seconds",
        )
    }
}

fn default_half_rate() -> f64 {
    STEER_HALF_RATE_DEFAULT_MPS
}

fn is_default_half_rate(v: &f64) -> bool {
    *v == STEER_HALF_RATE_DEFAULT_MPS
}

fn default_steering_inertia() -> f64 {
    STEER_INERTIA_DEFAULT_KG_M2
}

fn is_default_steering_inertia(v: &f64) -> bool {
    *v == STEER_INERTIA_DEFAULT_KG_M2
}

fn default_steering_damping() -> f64 {
    STEER_DAMPING_DEFAULT_NM_S
}

fn is_default_steering_damping(v: &f64) -> bool {
    *v == STEER_DAMPING_DEFAULT_NM_S
}
