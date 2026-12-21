//! A joint of a rigid body: the `joint` component, which holds the entity's body to another
//! entity's body, or to the world (`docs/design/physics.md`, *Joints*).
//!
//! The component is `{"type": "joint", "kind": ..., "other"?, "anchor"?, "other_anchor"??}`:
//! the `kind` says what the joint lets the two do (`fixed`, `revolute`, `prismatic`,
//! `spherical`, `distance`), each kind with the numbers of its own; `other` names the entity
//! whose body is the other side, by id, and is left out for the world; `anchor` is the joint's
//! point in this entity's own frame (its base is the origin) and `other_anchor` the same point
//! in the other entity's frame, or in the world when there is no other entity. `other_anchor`
//! left out is the point that meets `anchor` where the two bodies stand when the simulation
//! makes the joint, so nothing jumps: a joint is made satisfied. The angles and offsets of a
//! hinge, a slider and a cone are counted from that pose.

use crate::WorldError;
use crate::entity::EntityId;
use crate::error::Ctx;
use crate::limits::{
    JOINT_ACTUATOR_ACCEL_MAX_DPS2, JOINT_ACTUATOR_ACCEL_MAX_MPS2, JOINT_ACTUATOR_FORCE_MAX_N,
    JOINT_ACTUATOR_SPEED_MAX_MPS, JOINT_AXIS_UNIT_ERROR, JOINT_CONE_MAX_DEG, JOINT_LIMIT_MAX_DEG,
    JOINT_MOTOR_SPEED_MAX_DPS, JOINT_MOTOR_TORQUE_MAX_NM, MAX_COORDINATE_M,
};
use serde::{Deserialize, Serialize};
use std::fmt;

/// A vector of three numbers as an error shows it: `[x, y, z]`.
fn vec3(v: [f64; 3]) -> String {
    format!("[{}, {}, {}]", v[0], v[1], v[2])
}

/// A pair of numbers as an error shows it: `[a, b]`.
fn vec2(v: [f64; 2]) -> String {
    format!("[{}, {}]", v[0], v[1])
}

/// The motor of a hinge: it turns the joint toward a speed, with at most a torque.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointMotor {
    /// The speed it turns at, degrees per second about the hinge's axis, right-handed: from
    /// -[`JOINT_MOTOR_SPEED_MAX_DPS`] to [`JOINT_MOTOR_SPEED_MAX_DPS`] (a quarter turn in a
    /// tick). The joint reaches it while what it drives takes less than its torque.
    pub target_dps: f64,
    /// The most torque it applies, newton-metres: above 0 and at most
    /// [`JOINT_MOTOR_TORQUE_MAX_NM`]. The motor pulls with this much at a speed error of a
    /// degree per second or more, and proportionally less near the target.
    pub max_torque_nm: f64,
}

/// A joint that lets the two bodies do nothing relative to each other: they keep the pose
/// they had when it was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixed {}

/// The actuator of a hinge, as a slewing ring or a hydraulic cylinder turning one is: driven
/// toward a target angle by input, at a speed and with at most a torque
/// (`docs/design/physics.md`, *Actuators*).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RotaryActuator {
    /// How fast it turns toward its target, degrees per second about the hinge's axis: above
    /// 0 and at most [`JOINT_MOTOR_SPEED_MAX_DPS`]. It reaches it while what it drives takes
    /// less than its torque.
    pub speed_dps: f64,
    /// The most torque it applies, newton-metres: above 0 and at most
    /// [`JOINT_MOTOR_TORQUE_MAX_NM`]. It holds its target under less, and yields under more
    /// (it is then stalled).
    pub max_torque_nm: f64,
    /// How fast its speed may change, degrees per second squared: above 0 and at most
    /// [`JOINT_ACTUATOR_ACCEL_MAX_DPS2`]. The speed asked of it ramps at this, up and down
    /// alike. Left out: it comes up to its speed in [`crate::limits::ACTUATOR_RAMP_S`]
    /// ([`RotaryActuator::accel`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accel_dps2: Option<f64>,
}

impl RotaryActuator {
    /// The acceleration it ramps at: its own, or twice its speed when it was given none.
    pub fn accel(&self) -> f64 {
        self.accel_dps2
            .unwrap_or_else(|| self.speed_dps / crate::limits::ACTUATOR_RAMP_S)
    }
}

/// The actuator of a slider, as a hydraulic cylinder is: driven toward a target offset by
/// input, at a speed and with at most a force (`docs/design/physics.md`, *Actuators*).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinearActuator {
    /// How fast it moves toward its target, metres per second along the slider's axis: above
    /// 0 and at most [`JOINT_ACTUATOR_SPEED_MAX_MPS`].
    pub speed_mps: f64,
    /// The most force it applies, newtons: above 0 and at most
    /// [`JOINT_ACTUATOR_FORCE_MAX_N`]. It holds its target under less, and yields under more.
    pub max_force_n: f64,
    /// How fast its speed may change, metres per second squared: above 0 and at most
    /// [`JOINT_ACTUATOR_ACCEL_MAX_MPS2`]. The speed asked of it ramps at this, up and down
    /// alike. Left out: it comes up to its speed in [`crate::limits::ACTUATOR_RAMP_S`]
    /// ([`LinearActuator::accel`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accel_mps2: Option<f64>,
}

impl LinearActuator {
    /// The acceleration it ramps at: its own, or twice its speed when it was given none.
    pub fn accel(&self) -> f64 {
        self.accel_mps2
            .unwrap_or_else(|| self.speed_mps / crate::limits::ACTUATOR_RAMP_S)
    }
}

/// An actuator of either kind, as [`Joint::actuator`] gives a joint's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Actuator {
    /// A hinge's: its speed in degrees per second, its limit in newton-metres.
    Rotary(RotaryActuator),
    /// A slider's: its speed in metres per second, its limit in newtons.
    Linear(LinearActuator),
}

impl Actuator {
    /// How fast it moves toward its target: degrees per second of a hinge, metres per second
    /// of a slider.
    pub fn speed(&self) -> f64 {
        match self {
            Actuator::Rotary(actuator) => actuator.speed_dps,
            Actuator::Linear(actuator) => actuator.speed_mps,
        }
    }

    /// The most it pushes with: newton-metres of a hinge, newtons of a slider.
    pub fn limit(&self) -> f64 {
        match self {
            Actuator::Rotary(actuator) => actuator.max_torque_nm,
            Actuator::Linear(actuator) => actuator.max_force_n,
        }
    }

    /// How fast its speed may change: degrees per second squared of a hinge, metres per
    /// second squared of a slider.
    pub fn accel(&self) -> f64 {
        match self {
            Actuator::Rotary(actuator) => actuator.accel(),
            Actuator::Linear(actuator) => actuator.accel(),
        }
    }

    /// Whether it is a hinge's.
    pub fn is_rotary(&self) -> bool {
        matches!(self, Actuator::Rotary(_))
    }
}

/// A hinge: the two bodies turn about one axis through the anchors, and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revolute {
    /// What it turns about: a unit vector in this entity's own frame, such as `[0, 1, 0]` for
    /// an upright door.
    pub axis: [f64; 3],
    /// How far it turns each way, degrees from the pose it was made at: `[min, max]`, each
    /// within -360 to 360, the second above the first, the range no wider than a turn. Left
    /// out: it turns freely. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits_deg: Option<[f64; 2]>,
    /// Its motor. Left out: nothing turns it but what pushes it. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motor: Option<JointMotor>,
    /// Its actuator, driven toward a target by input ([`RotaryActuator`]). Left out: none. It
    /// cannot be given with `motor`: a hinge has one drive. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actuator: Option<RotaryActuator>,
}

/// A slider: the two bodies move along one axis through the anchors, and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prismatic {
    /// What it slides along: a unit vector in this entity's own frame, such as `[0, 0, -1]`
    /// for a drawer that opens towards its front.
    pub axis: [f64; 3],
    /// How far it slides each way, metres from the pose it was made at: `[min, max]`, the
    /// second above the first. Left out: it slides freely. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits_m: Option<[f64; 2]>,
    /// Its actuator, driven toward a target by input ([`LinearActuator`]). Left out: none.
    /// Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actuator: Option<LinearActuator>,
}

/// A ball joint: the anchors stay together and the two bodies turn freely about them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spherical {
    /// How far this entity may swing away from the pose it was made at, degrees: 0 (it may
    /// not swing) to [`JOINT_CONE_MAX_DEG`] (a half turn, which is no limit). Left out: it
    /// turns freely. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cone_deg: Option<f64>,
    /// The middle of the cone: a unit vector in this entity's own frame. Left out (or with
    /// no `cone_deg`): the entity's own y axis, up. It means nothing without `cone_deg`, so
    /// the two are refused together. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<[f64; 3]>,
}

/// A rope, or a strut: how far the anchors may be apart.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Distance {
    /// The least distance of the anchors, metres, 0 to `max_m`: a rope hangs, so it is 0; a
    /// strut keeps them apart. Left out: 0. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_m: Option<f64>,
    /// The most distance of the anchors, metres, above 0.
    pub max_m: f64,
}

/// What a joint lets its two bodies do.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JointKind {
    /// They keep their relative pose ([`Fixed`]).
    Fixed(Fixed),
    /// They turn about one axis ([`Revolute`]).
    Revolute(Revolute),
    /// They slide along one axis ([`Prismatic`]).
    Prismatic(Prismatic),
    /// They turn freely about one point, within a cone when given ([`Spherical`]).
    Spherical(Spherical),
    /// Their anchors stay within a distance of each other ([`Distance`]).
    Distance(Distance),
}

impl JointKind {
    /// The names of the kinds, as JSON shows them, in the order the engine lists them.
    pub const NAMES: [&'static str; 5] =
        ["fixed", "revolute", "prismatic", "spherical", "distance"];

    /// The name as in JSON.
    pub fn name(&self) -> &'static str {
        match self {
            JointKind::Fixed(_) => "fixed",
            JointKind::Revolute(_) => "revolute",
            JointKind::Prismatic(_) => "prismatic",
            JointKind::Spherical(_) => "spherical",
            JointKind::Distance(_) => "distance",
        }
    }
}

impl fmt::Display for JointKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The `joint` component: while a simulation runs, it holds the entity's rigid body to the
/// body of another entity, or to the world. The entity must have a `body` component, and so
/// must the other entity ([`crate::World::validate`] refuses one without). The joint is made
/// where the two bodies stand when the simulation starts or the component arrives, satisfied:
/// a hinge's angle, a slider's offset and a cone's swing are 0 there.
///
/// In JSON the kind's own fields lie beside `kind` (`{"type": "joint", "kind": "revolute",
/// "axis": [0, 1, 0], ...}`): the kind is flattened into the component, so an unknown field
/// is refused by the kind, which names it, not by the component.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    /// What it lets the two bodies do, with the numbers of its own.
    #[serde(flatten)]
    pub kind: JointKind,
    /// The entity whose body is the other side, by id. Left out (written `null`): the world,
    /// and `other_anchor` is a point of the world.
    #[serde(default)]
    pub other: Option<EntityId>,
    /// The joint's point in this entity's own frame, metres (its base is the origin): the
    /// hinge's axis, the anchor of a rope. Default `[0, 0, 0]`; written only when not 0.
    #[serde(default, skip_serializing_if = "is_zero_vec")]
    pub anchor: [f64; 3],
    /// The joint's point in the other entity's own frame, metres, or in the world when there
    /// is no other entity. Left out (written `null`): the point that meets `anchor` where the
    /// two stand when the joint is made, so nothing jumps.
    #[serde(default)]
    pub other_anchor: Option<[f64; 3]>,
}

fn is_zero_vec(v: &[f64; 3]) -> bool {
    v.iter().all(|v| *v == 0.0)
}

impl Joint {
    /// A joint of `kind` to the world, at the entity's base.
    pub fn to_world(kind: JointKind) -> Joint {
        Joint {
            kind,
            other: None,
            anchor: [0.0; 3],
            other_anchor: None,
        }
    }

    /// A joint of `kind` to the body of `other`, at the entity's base.
    pub fn to_entity(kind: JointKind, other: EntityId) -> Joint {
        Joint {
            other: Some(other),
            ..Joint::to_world(kind)
        }
    }

    /// Its actuator, of either kind; `None` for a joint without one and for every other kind.
    pub fn actuator(&self) -> Option<Actuator> {
        match &self.kind {
            JointKind::Revolute(Revolute {
                actuator: Some(actuator),
                ..
            }) => Some(Actuator::Rotary(*actuator)),
            JointKind::Prismatic(Prismatic {
                actuator: Some(actuator),
                ..
            }) => Some(Actuator::Linear(*actuator)),
            _ => None,
        }
    }

    /// How far a hinge or a slider moves each way from the pose it was made at: degrees of a
    /// hinge, metres of a slider, `[min, max]`; `None` when it moves freely and for every
    /// other kind.
    pub fn limits(&self) -> Option<[f64; 2]> {
        match &self.kind {
            JointKind::Revolute(Revolute { limits_deg, .. }) => *limits_deg,
            JointKind::Prismatic(Prismatic { limits_m, .. }) => *limits_m,
            _ => None,
        }
    }

    /// Its own fields and those of its kind: each within its range.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (axis, &v) in self.anchor.iter().enumerate() {
            ctx.range(
                || format!("joint.anchor[{axis}]"),
                v,
                -MAX_COORDINATE_M,
                MAX_COORDINATE_M,
                " metres",
            )?;
        }
        if let Some(at) = self.other_anchor {
            for (axis, &v) in at.iter().enumerate() {
                ctx.range(
                    || format!("joint.other_anchor[{axis}]"),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        match &self.kind {
            JointKind::Fixed(_) => Ok(()),
            JointKind::Revolute(Revolute {
                axis,
                limits_deg,
                motor,
                actuator,
            }) => {
                check_axis(ctx, "joint.axis", *axis)?;
                if let Some(limits) = limits_deg {
                    check_pair(
                        ctx,
                        "joint.limits_deg",
                        *limits,
                        -JOINT_LIMIT_MAX_DEG,
                        JOINT_LIMIT_MAX_DEG,
                        " degrees",
                    )?;
                    if limits[1] - limits[0] > JOINT_LIMIT_MAX_DEG {
                        return Err(ctx.invalid(
                            "joint.limits_deg",
                            vec2(*limits),
                            format!("the range is {} degrees wide, and a hinge's range is at most {JOINT_LIMIT_MAX_DEG} degrees (its angle is counted from the pose it was made at, without counting turns)", limits[1] - limits[0]),
                        ));
                    }
                }
                if let Some(motor) = motor {
                    ctx.range(
                        "joint.motor.target_dps",
                        motor.target_dps,
                        -JOINT_MOTOR_SPEED_MAX_DPS,
                        JOINT_MOTOR_SPEED_MAX_DPS,
                        " degrees per second",
                    )?;
                    ctx.positive(
                        "joint.motor.max_torque_nm",
                        motor.max_torque_nm,
                        " newton-metres",
                    )?;
                    if motor.max_torque_nm > JOINT_MOTOR_TORQUE_MAX_NM {
                        return Err(ctx.invalid(
                            "joint.motor.max_torque_nm",
                            motor.max_torque_nm,
                            format!("it must be at most {JOINT_MOTOR_TORQUE_MAX_NM} newton-metres"),
                        ));
                    }
                }
                if let (Some(motor), Some(actuator)) = (motor, actuator) {
                    return Err(ctx.invalid(
                        "joint.actuator",
                        match actuator.accel_dps2 {
                            Some(accel) => format!(
                                "{{\"speed_dps\": {}, \"max_torque_nm\": {}, \"accel_dps2\": {}}}",
                                actuator.speed_dps, actuator.max_torque_nm, accel
                            ),
                            None => format!(
                                "{{\"speed_dps\": {}, \"max_torque_nm\": {}}}",
                                actuator.speed_dps, actuator.max_torque_nm
                            ),
                        },
                        format!(
                            "this hinge has a `motor` ({} degrees per second, at most {} \
                             newton-metres), and a hinge has one drive: leave `actuator` out, or \
                             set `motor` to null",
                            motor.target_dps, motor.max_torque_nm
                        ),
                    ));
                }
                if let Some(actuator) = actuator {
                    ctx.positive(
                        "joint.actuator.speed_dps",
                        actuator.speed_dps,
                        " degrees per second",
                    )?;
                    if actuator.speed_dps > JOINT_MOTOR_SPEED_MAX_DPS {
                        return Err(ctx.invalid(
                            "joint.actuator.speed_dps",
                            actuator.speed_dps,
                            format!(
                                "it must be at most {JOINT_MOTOR_SPEED_MAX_DPS} degrees per second"
                            ),
                        ));
                    }
                    ctx.positive(
                        "joint.actuator.max_torque_nm",
                        actuator.max_torque_nm,
                        " newton-metres",
                    )?;
                    if actuator.max_torque_nm > JOINT_MOTOR_TORQUE_MAX_NM {
                        return Err(ctx.invalid(
                            "joint.actuator.max_torque_nm",
                            actuator.max_torque_nm,
                            format!("it must be at most {JOINT_MOTOR_TORQUE_MAX_NM} newton-metres"),
                        ));
                    }
                    if let Some(accel) = actuator.accel_dps2 {
                        ctx.positive(
                            "joint.actuator.accel_dps2",
                            accel,
                            " degrees per second squared",
                        )?;
                        if accel > JOINT_ACTUATOR_ACCEL_MAX_DPS2 {
                            return Err(ctx.invalid(
                                "joint.actuator.accel_dps2",
                                accel,
                                format!(
                                    "it must be at most {JOINT_ACTUATOR_ACCEL_MAX_DPS2} degrees per \
                                     second squared"
                                ),
                            ));
                        }
                    }
                }
                Ok(())
            }
            JointKind::Prismatic(Prismatic {
                axis,
                limits_m,
                actuator,
            }) => {
                check_axis(ctx, "joint.axis", *axis)?;
                if let Some(limits) = limits_m {
                    check_pair(
                        ctx,
                        "joint.limits_m",
                        *limits,
                        -MAX_COORDINATE_M,
                        MAX_COORDINATE_M,
                        " metres",
                    )?;
                }
                if let Some(actuator) = actuator {
                    ctx.range(
                        "joint.actuator.speed_mps",
                        actuator.speed_mps,
                        f64::NEG_INFINITY,
                        JOINT_ACTUATOR_SPEED_MAX_MPS,
                        " metres per second",
                    )?;
                    ctx.positive(
                        "joint.actuator.max_force_n",
                        actuator.max_force_n,
                        " newtons",
                    )?;
                    if actuator.max_force_n > JOINT_ACTUATOR_FORCE_MAX_N {
                        return Err(ctx.invalid(
                            "joint.actuator.max_force_n",
                            actuator.max_force_n,
                            format!("it must be at most {JOINT_ACTUATOR_FORCE_MAX_N} newtons"),
                        ));
                    }
                    if let Some(accel) = actuator.accel_mps2 {
                        ctx.positive(
                            "joint.actuator.accel_mps2",
                            accel,
                            " metres per second squared",
                        )?;
                        if accel > JOINT_ACTUATOR_ACCEL_MAX_MPS2 {
                            return Err(ctx.invalid(
                                "joint.actuator.accel_mps2",
                                accel,
                                format!(
                                    "it must be at most {JOINT_ACTUATOR_ACCEL_MAX_MPS2} metres per \
                                     second squared"
                                ),
                            ));
                        }
                    }
                }
                Ok(())
            }
            JointKind::Spherical(Spherical { cone_deg, axis }) => {
                if let Some(cone) = cone_deg {
                    ctx.range("joint.cone_deg", *cone, 0.0, JOINT_CONE_MAX_DEG, " degrees")?;
                }
                if let Some(axis) = axis {
                    check_axis(ctx, "joint.axis", *axis)?;
                    if cone_deg.is_none() {
                        return Err(ctx.invalid(
                            "joint.axis",
                            vec3(*axis),
                            "it says where the cone of `joint.cone_deg` points, and this joint has \
                             no cone; give `cone_deg` too, or leave `axis` out (the cone is then \
                             about the entity's own y axis)",
                        ));
                    }
                }
                Ok(())
            }
            JointKind::Distance(Distance { min_m, max_m }) => {
                ctx.positive("joint.max_m", *max_m, " metres")?;
                if *max_m > MAX_COORDINATE_M {
                    return Err(ctx.invalid(
                        "joint.max_m",
                        *max_m,
                        format!("nothing in a world is farther than {MAX_COORDINATE_M} metres; give a smaller distance"),
                    ));
                }
                if let Some(min) = min_m {
                    ctx.range("joint.min_m", *min, 0.0, *max_m, " metres")?;
                }
                Ok(())
            }
        }
    }
}

/// A joint's axis: three finite numbers whose length is 1, to within
/// [`JOINT_AXIS_UNIT_ERROR`]. The error names the axis as it was given and the unit vector
/// nearest to it.
fn check_axis(ctx: Ctx, field: &str, axis: [f64; 3]) -> Result<(), WorldError> {
    for (i, &v) in axis.iter().enumerate() {
        ctx.finite(|| format!("{field}[{i}]"), v)?;
    }
    let length = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if (length - 1.0).abs() > JOINT_AXIS_UNIT_ERROR {
        let nearest = if length > 0.0 {
            vec3([axis[0] / length, axis[1] / length, axis[2] / length])
        } else {
            "[0, 1, 0]".to_owned()
        };
        return Err(ctx.invalid(
            field,
            vec3(axis),
            format!(
                "it must be a unit vector (of length 1; this one is {length} long); give {nearest}"
            ),
        ));
    }
    Ok(())
}

/// A joint's `[min, max]`: each finite and within `low..=high`, the second above the first.
fn check_pair(
    ctx: Ctx,
    field: &str,
    pair: [f64; 2],
    low: f64,
    high: f64,
    unit: &str,
) -> Result<(), WorldError> {
    ctx.range(|| format!("{field}[0]"), pair[0], low, high, unit)?;
    ctx.range(|| format!("{field}[1]"), pair[1], low, high, unit)?;
    if pair[0] >= pair[1] {
        return Err(ctx.invalid(
            format!("{field}[1]"),
            pair[1],
            format!(
                "it must be above `{field}[0]` {}{unit}: the range is [min, max]",
                pair[0]
            ),
        ));
    }
    Ok(())
}
