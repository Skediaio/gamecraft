//! Joints (`docs/design/physics.md`, *Joints*): `joint.add`, `joint.set` and `joint.remove`,
//! which put the `joint` component on an entity with a body, change what it lets the two
//! bodies do, or take it off (World commands: the component is document data, and the running
//! world's physics takes the change over from the next tick), and `joint.inspect`, a play
//! command that reads what a joint measures and what it carries while playing (it needs the
//! running world, as `ai.inspect` does; it is not recorded in the journal).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, nearest, param, spec};
use gamecraft_world::joint::{Distance, Fixed, JointMotor, Prismatic, Revolute, Spherical};
use gamecraft_world::{Component, EntityId, Joint, JointKind, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: inspect_spec,
        handler: Handler::Play(inspect),
    },
];

/// The kinds of joint, as the parameters name them.
const KINDS: &str = "fixed, revolute, prismatic, spherical or distance";

/// What the parameters say of a joint's kind, in the order of [`KINDS`].
const KIND_DOC: &str = "What the joint lets the two bodies do: `fixed` (nothing: they keep the \\
     pose they have), `revolute` (a hinge: they turn about `axis`), `prismatic` (a slider: \\
     one moves along `axis`), `spherical` (a ball: they turn every way about the anchors, \\
     within `cone_deg` of `axis` when a cone is given) or `distance` (the anchors stay \\
     `min_m` to `max_m` apart: a rope has no `min_m`).";

/// The notation of a joint in the answers: the component as it is now.
const JOINT_DOC: &str = "{kind, other: id | null, anchor: [x, y, z], other_anchor: [x, y, z] | \
     null, axis: [x, y, z] | null, limits_deg: [min, max] | null, limits_m: [min, max] | null, \
     motor: {target_dps, max_torque_nm} | null, cone_deg: number | null, min_m: number | null, \
     max_m: number | null}";

/// A joint's component as the answers show it: every field, `null` for what it does not have.
fn joint_json(joint: &Joint) -> Value {
    let (mut axis, mut limits_deg, mut limits_m, mut motor, mut cone_deg, mut min_m, mut max_m) = (
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
    );
    match &joint.kind {
        JointKind::Fixed(_) => {}
        JointKind::Revolute(Revolute {
            axis: a,
            limits_deg: l,
            motor: m,
        }) => {
            axis = json!(a);
            limits_deg = l.map_or(Value::Null, |l| json!(l));
            motor = m.as_ref().map_or(Value::Null, motor_json);
        }
        JointKind::Prismatic(Prismatic {
            axis: a,
            limits_m: l,
        }) => {
            axis = json!(a);
            limits_m = l.map_or(Value::Null, |l| json!(l));
        }
        JointKind::Spherical(Spherical {
            cone_deg: c,
            axis: a,
        }) => {
            axis = a.map_or(Value::Null, |a| json!(a));
            cone_deg = c.map_or(Value::Null, |c| json!(c));
        }
        JointKind::Distance(Distance {
            min_m: lo,
            max_m: hi,
        }) => {
            min_m = lo.map_or(Value::Null, |v| json!(v));
            max_m = json!(hi);
        }
    }
    json!({
        "kind": joint.kind.name(),
        "other": joint.other.map(|o| o.0),
        "anchor": joint.anchor,
        "other_anchor": joint.other_anchor,
        "axis": axis,
        "limits_deg": limits_deg,
        "limits_m": limits_m,
        "motor": motor,
        "cone_deg": cone_deg,
        "min_m": min_m,
        "max_m": max_m,
    })
}

fn motor_json(motor: &JointMotor) -> Value {
    json!({"target_dps": motor.target_dps, "max_torque_nm": motor.max_torque_nm})
}

/// The entity `p` names, in the world of `world`.
fn entity_of(p: &Params<'_>, world: &World) -> Result<EntityId, CommandError> {
    p.entity_named("entity", world)?
        .ok_or_else(|| bad("missing `entity` (id or name)"))
}

/// The motor an object gives: `{target_dps, max_torque_nm}`.
fn motor_of(value: &Value) -> Result<JointMotor, CommandError> {
    let Some(object) = value.as_object() else {
        return Err(bad(format!(
            "`motor` must be an object {{target_dps, max_torque_nm}}, got {}",
            kind(value)
        )));
    };
    let number = |field: &str| -> Result<f64, CommandError> {
        object
            .get(field)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .ok_or_else(|| {
                bad(format!(
                    "`motor.{field}` must be a finite number, got {}",
                    kind(object.get(field).unwrap_or(&Value::Null))
                ))
            })
    };
    Ok(JointMotor {
        target_dps: number("target_dps")?,
        max_torque_nm: number("max_torque_nm")?,
    })
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// What a parameter gives an optional field: `None` when it is left out, `Some(None)` when it
/// is `null` (the field comes off), and what its value gives.
fn optional<T>(
    p: &Params<'_>,
    name: &str,
    of: impl Fn(&Value) -> Result<T, CommandError>,
) -> Result<Option<Option<T>>, CommandError> {
    if p.is_null(name) {
        return Ok(Some(None));
    }
    match p.value(name) {
        None => Ok(None),
        Some(value) => of(value).map(|given| Some(Some(given))),
    }
}

/// What the entity's joint had in a field of its kind, when the kind stays the same.
fn kept_of<T>(was: Option<&Joint>, name: &str, of: impl Fn(&JointKind) -> Option<T>) -> Option<T> {
    was.filter(|joint| joint.kind.name() == name)
        .map(|joint| of(&joint.kind))
        .unwrap_or_default()
}

/// The kind of joint the parameters say, `was` being the entity's joint: a field left out
/// keeps what it had, `null` takes an optional one off. A kind's own fields are refused for
/// another kind.
fn kind_of(p: &Params<'_>, was: Option<&Joint>) -> Result<JointKind, CommandError> {
    let name = match p.str("kind")? {
        Some(name) if JointKind::NAMES.contains(&name) => name,
        Some(name) => {
            return Err(bad(format!(
                "`kind` must be {KINDS}, got \"{name}\"; the nearest is \"{}\"",
                nearest(name, JointKind::NAMES.iter().copied()).unwrap_or("fixed")
            )));
        }
        None => match was {
            Some(joint) => joint.kind.name(),
            None => return Err(bad(format!("missing `kind`: {KINDS}"))),
        },
    };
    let revolute = |k: &JointKind| match k {
        JointKind::Revolute(revolute) => Some(*revolute),
        _ => None,
    };
    let prismatic = |k: &JointKind| match k {
        JointKind::Prismatic(prismatic) => Some(*prismatic),
        _ => None,
    };
    let spherical = |k: &JointKind| match k {
        JointKind::Spherical(spherical) => Some(*spherical),
        _ => None,
    };
    let distance = |k: &JointKind| match k {
        JointKind::Distance(distance) => Some(*distance),
        _ => None,
    };
    // A field of another kind, given with a value: refused, naming what this kind takes.
    let not_for = |field: &str, takes: &str| -> CommandError {
        bad(format!(
            "`{field}` is not for a {name} joint; it takes {takes}"
        ))
    };
    let refused = |field: &str, takes: &str| -> Result<(), CommandError> {
        if p.has(field) && !p.is_null(field) {
            return Err(not_for(field, takes));
        }
        Ok(())
    };
    // A joint's axis when given, else the one it had.
    let axis = |p: &Params<'_>| -> Result<Option<[f64; 3]>, CommandError> {
        if let Some(axis) = p.point3("axis")? {
            return Ok(Some(axis));
        }
        Ok(kept_of(was, name, |k| match k {
            JointKind::Revolute(Revolute { axis, .. })
            | JointKind::Prismatic(Prismatic { axis, .. }) => Some(*axis),
            _ => None,
        }))
    };
    const NO_AXIS: &str = "missing `axis`: [x, y, z] of length 1, the hinge's or slider's axis in the entity's own frame, such as [0, 1, 0] for upright";
    match name {
        "fixed" => {
            for field in [
                "axis",
                "limits_deg",
                "motor",
                "limits_m",
                "cone_deg",
                "min_m",
                "max_m",
            ] {
                refused(field, "no numbers of its own")?;
            }
            Ok(JointKind::Fixed(Fixed {}))
        }
        "revolute" => {
            for field in ["limits_m", "cone_deg", "min_m", "max_m"] {
                refused(field, "`axis`, `limits_deg` and `motor`")?;
            }
            let Some(axis) = axis(p)? else {
                return Err(bad(NO_AXIS));
            };
            let limits_deg = match p.pair("limits_deg")? {
                Some(limits) => Some(limits),
                None if p.is_null("limits_deg") => None,
                None => kept_of(was, name, |k| revolute(k).and_then(|r| r.limits_deg)),
            };
            let motor = match optional(p, "motor", motor_of)? {
                Some(Some(motor)) => Some(motor),
                Some(None) => None,
                None => kept_of(was, name, |k| revolute(k).and_then(|r| r.motor)),
            };
            Ok(JointKind::Revolute(Revolute {
                axis,
                limits_deg,
                motor,
            }))
        }
        "prismatic" => {
            for field in ["limits_deg", "motor", "cone_deg", "min_m", "max_m"] {
                refused(field, "`axis` and `limits_m`")?;
            }
            let Some(axis) = axis(p)? else {
                return Err(bad(NO_AXIS));
            };
            let limits_m = match p.pair("limits_m")? {
                Some(limits) => Some(limits),
                None if p.is_null("limits_m") => None,
                None => kept_of(was, name, |k| prismatic(k).and_then(|s| s.limits_m)),
            };
            Ok(JointKind::Prismatic(Prismatic { axis, limits_m }))
        }
        "spherical" => {
            for field in ["limits_deg", "motor", "limits_m", "min_m", "max_m"] {
                refused(field, "`axis` and `cone_deg`")?;
            }
            let cone_deg = match p.f64("cone_deg")? {
                Some(cone) => Some(cone),
                None if p.is_null("cone_deg") => None,
                None => kept_of(was, name, |k| spherical(k).and_then(|s| s.cone_deg)),
            };
            let axis = match p.point3("axis")? {
                Some(axis) => Some(axis),
                None if p.is_null("axis") => None,
                None => kept_of(was, name, |k| spherical(k).and_then(|s| s.axis)),
            };
            Ok(JointKind::Spherical(Spherical { cone_deg, axis }))
        }
        _ => {
            for field in ["axis", "limits_deg", "motor", "limits_m", "cone_deg"] {
                refused(field, "`min_m` and `max_m`")?;
            }
            let min_m = match p.f64("min_m")? {
                Some(min) => Some(min),
                None if p.is_null("min_m") => None,
                None => kept_of(was, name, |k| distance(k).and_then(|d| d.min_m)),
            };
            let max_m = match p.f64("max_m")? {
                Some(max) => max,
                None => kept_of(was, name, |k| distance(k).map(|d| d.max_m)).ok_or_else(
                    || bad("missing `max_m`: the most the anchors are apart, in metres (a rope's length)"),
                )?,
            };
            Ok(JointKind::Distance(Distance { min_m, max_m }))
        }
    }
}

/// The joint the parameters say, on top of `was` (the entity's joint, when it has one): the
/// kind ([`kind_of`]), `other` (left out keeps it, `null` makes it a joint to the world),
/// `anchor` and `other_anchor` (left out keeps it, `null` meets the anchor where the bodies
/// stand).
fn joint_of(p: &Params<'_>, world: &World, was: Option<&Joint>) -> Result<Joint, CommandError> {
    let kind = kind_of(p, was)?;
    let other = if p.is_null("other") {
        None
    } else {
        p.entity_named("other", world)?
            .or_else(|| was.and_then(|joint| joint.other))
    };
    let anchor = p
        .point3("anchor")?
        .or_else(|| was.map(|joint| joint.anchor))
        .unwrap_or([0.0; 3]);
    let other_anchor = if p.is_null("other_anchor") {
        None
    } else {
        p.point3("other_anchor")?
            .or_else(|| was.and_then(|joint| joint.other_anchor))
    };
    Ok(Joint {
        kind,
        other,
        anchor,
        other_anchor,
    })
}

fn add_spec() -> CommandSpec {
    spec(
        "joint.add",
        "Add Joint",
        &format!(
            "Gives the entity a `joint` component: from the next tick, or from the start of the \
             simulation, the physics holds its `body` to the `body` of `other`, or to the world \
             when `other` is left out. The joint is made satisfied where the two bodies stand \
             then: a hinge's angle, a slider's offset and a cone's swing are counted from that \
             pose, and `other_anchor` left out is the point that meets `anchor`. The entity \
             needs a `body` (body.add), and so does `other`. A world holds at most {} joints: one \
             more is refused, naming the entity and the limit. To swing a hinged body, push it \
             with body.impulse at a point off the hinge; a body set spinning about its own \
             centre loses most of its spin to the pin in the first step, as a real pin takes \
             it. The two bodies collide as their layers say. Every number is checked and \
             refused by name with the nearest valid value.",
            gamecraft_world::limits::MAX_PHYSICS_JOINTS
        ),
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param("kind", T::String, KIND_DOC)
                .required()
                .allowed(&JointKind::NAMES),
            param(
                "other",
                T::Entity,
                "The entity whose body is the other side: its id or name. Left out: the world.",
            ),
            param(
                "anchor",
                T::Point3,
                "The joint's point in the entity's own frame, metres from its base along its \
                 own axes (a door's hinge: the middle of its bottom edge, on the hinge side). \
                 Left out, [0, 0, 0].",
            )
            .unit("m"),
            param(
                "other_anchor",
                T::Point3,
                "The same point in the other entity's own frame, or in the world; left out, \
                 the point that meets `anchor` where the two stand when the joint is made.",
            )
            .unit("m"),
            param(
                "axis",
                T::Point3,
                "The hinge's or the slider's axis: a unit vector in the entity's own frame, \
                 turned with it. For `revolute` and `prismatic`, and the middle of a \
                 `spherical` joint's cone.",
            ),
            param(
                "limits_deg",
                T::Array,
                "A hinge's limits: `[min, max]` in degrees from the pose it was made at, each \
                 -360 to 360 and min below max; left out, it turns freely.",
            )
            .unit("deg"),
            param(
                "motor",
                T::Object,
                "A hinge's motor: `{target_dps, max_torque_nm}`, a target speed in degrees per \
                 second (-2700 to 2700) and the torque it pulls with at most, in newton-metres \
                 (up to 1e9); left out, none.",
            ),
            param(
                "limits_m",
                T::Array,
                "A slider's limits: `[min, max]` in metres along its axis; left out, it slides \
                 freely.",
            )
            .unit("m"),
            param(
                "cone_deg",
                T::Number,
                "A ball joint's cone: its half-angle in degrees, 0 to 180, about `axis` (left \
                 out, the entity's own y); without it the joint turns freely.",
            )
            .unit("deg"),
            param(
                "min_m",
                T::Number,
                "A `distance` joint's least distance between the anchors, 0 or more; left out, \
                 0 (a rope).",
            )
            .unit("m"),
            param(
                "max_m",
                T::Number,
                "A `distance` joint's most distance between the anchors, above `min_m`: a \
                 rope's length.",
            )
            .unit("m"),
        ],
        &format!("{{entity, joint: {JOINT_DOC}}}"),
        json!({"entity": "Crate", "kind": "revolute", "axis": [0, 1, 0], "limits_deg": [0, 90]}),
    )
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let joint = joint_of(&p, &edit.world, None)?;
    match edit.world.entity_mut(id) {
        Some(entity) => entity.set_component(Component::Joint(joint)),
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    Ok(json!({"entity": id.0, "joint": joint_json(&joint)}))
}

fn set_spec() -> CommandSpec {
    spec(
        "joint.set",
        "Set Joint",
        "Changes the joint of the entity: a field left out keeps its value, and `null` takes \
         an optional one off (`limits_deg`, `motor`, `cone_deg`, `min_m`, `other` or \
         `other_anchor`). The `kind` may change. While the anchors, the axis and `other` stay \
         the same, the joint goes on counting from the pose it was made at, so a limit \
         given to a swinging door counts from where it was hinged; with another anchor, axis \
         or kind, it is made again satisfied where the bodies stand. Refused for an entity \
         without a joint (joint.add gives one).",
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param("kind", T::String, KIND_DOC).allowed(&JointKind::NAMES),
            param(
                "other",
                T::Entity,
                "The entity whose body is the other side; `null` makes it a joint to the world.",
            ),
            param(
                "anchor",
                T::Point3,
                "The joint's point in the entity's own frame, metres from its base.",
            )
            .unit("m"),
            param(
                "other_anchor",
                T::Point3,
                "The same point in the other entity's own frame, or in the world; `null` is the \
                 point that meets `anchor` where the two stand.",
            )
            .unit("m"),
            param(
                "axis",
                T::Point3,
                "The hinge's or the slider's axis, a unit vector in the entity's own frame; \
                 the middle of a ball joint's cone.",
            ),
            param(
                "limits_deg",
                T::Array,
                "A hinge's limits, `[min, max]` in degrees; `null`: none.",
            )
            .unit("deg"),
            param(
                "motor",
                T::Object,
                "A hinge's motor, `{target_dps, max_torque_nm}`; `null`: none.",
            ),
            param(
                "limits_m",
                T::Array,
                "A slider's limits, `[min, max]` in metres; `null`: none.",
            )
            .unit("m"),
            param(
                "cone_deg",
                T::Number,
                "A ball joint's cone, its half-angle in degrees about `axis`; `null`: it turns \
                 freely.",
            )
            .unit("deg"),
            param(
                "min_m",
                T::Number,
                "A `distance` joint's least distance; `null`: 0.",
            )
            .unit("m"),
            param(
                "max_m",
                T::Number,
                "A `distance` joint's most distance between the anchors, in metres.",
            )
            .unit("m"),
        ],
        &format!("{{entity, joint: {JOINT_DOC}}}"),
        json!({"entity": "Crate", "kind": "revolute", "axis": [0, 1, 0], "limits_deg": [0, 120], "motor": {"target_dps": 30, "max_torque_nm": 40}}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let was = edit.world.entity(id).and_then(|e| e.joint().cloned());
    let Some(was) = was else {
        return Err(failed(format!(
            "entity {id} has no joint to set; give it one with joint.add"
        )));
    };
    let joint = joint_of(&p, &edit.world, Some(&was))?;
    match edit.world.entity_mut(id) {
        Some(entity) => entity.set_component(Component::Joint(joint)),
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    Ok(json!({"entity": id.0, "joint": joint_json(&joint)}))
}

fn remove_spec() -> CommandSpec {
    spec(
        "joint.remove",
        "Remove Joint",
        "Takes the `joint` component off the entity: the physics no longer holds its body to \
         anything, and it falls or flies on its own from the next tick. Taking it off an \
         entity that has no joint changes nothing. The joints of other entities that held on \
         to this one stay: they are theirs to remove.",
        vec![param("entity", T::Entity, "The entity: its id or name.").required()],
        "{entity, removed}",
        json!({"entity": "Crate"}),
    )
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let removed = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id} in the world")))?
        .remove_component("joint")
        .is_some();
    Ok(json!({"entity": id.0, "removed": removed}))
}

fn inspect_spec() -> CommandSpec {
    spec(
        "joint.inspect",
        "Inspect Joint",
        "Reads the joint of the entity as the last step left it, while a simulation runs: \
         what it measures (a hinge's `angle_deg`, -180 to 180, a slider's `offset_m`, a ball \
         joint's `swing_deg`, and how far the anchors are apart) and what it carried in the \
         last step: the force in newtons and the torque in newton-metres. A body hanging at \
         rest from a joint to the world carries its weight. Before the first step it carried \
         nothing.",
        vec![param("entity", T::Entity, "The jointed entity: its id or name.").required()],
        "{entity, kind, other, angle_deg, offset_m, swing_deg, length_m, force_n, torque_nm}",
        json!({"entity": "Crate"}),
    )
    .play()
}

fn inspect(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id = entity_of(&p, sim.world())?;
    let state = sim.joint(id).map_err(failed)?;
    let joint = sim.world().entity(id).and_then(|e| e.joint());
    Ok(json!({
        "entity": id.0,
        "kind": joint.map(|joint| joint.kind.name()),
        "other": joint.and_then(|joint| joint.other).map(|other| other.0),
        "angle_deg": state.angle_deg,
        "offset_m": state.offset_m,
        "swing_deg": state.swing_deg,
        "length_m": state.length_m,
        "force_n": state.force_n,
        "torque_nm": state.torque_nm,
    }))
}
