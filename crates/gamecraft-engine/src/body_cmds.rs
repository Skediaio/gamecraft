//! Rigid bodies while playing (`docs/design/physics.md`): `body.add` and `body.remove`, which
//! put the `body` component on an entity or take it off (World commands: the component is
//! document data, and from the next tick the physics moves the entity), and `body.set_velocity`,
//! `body.impulse` and `body.teleport`, which act on a body between two ticks (recorded in the
//! journal); and the JSON of a body that `sim.start`, `sim.step` and `sim.state` show.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_math::MAX_TILT_DEG;
use gamecraft_math::Orientation;
use gamecraft_sim::Sim;
use gamecraft_world::{Body, CarryStyle, Component, Entity, ModelCollider, World};
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: set_velocity_spec,
        handler: Handler::Play(set_velocity),
    },
    Registration {
        spec: impulse_spec,
        handler: Handler::Play(impulse),
    },
    Registration {
        spec: teleport_spec,
        handler: Handler::Play(teleport),
    },
];

/// The notation of a rigid body in the answers.
pub(crate) const BODY_DOC: &str = "{id, name, position, rotation_y_deg, pitch_deg, roll_deg, \
    velocity_mps, angular_velocity_dps, sleeping, mass_kg, centre_of_mass, parts}";

/// How many convex parts the collider of `entity`'s model is made of while its model takes
/// the `decomposed` collider and the simulation made its parts
/// ([`World::model_decomposition`]): `None` for any other model, and for one whose parts
/// are not made (it collides as its box; `sim.state`'s `problems` say why).
pub(crate) fn collider_parts(world: &World, entity: &Entity) -> Option<usize> {
    let model = entity.model()?;
    let ModelCollider::Decomposed(settings) = world.model_collider(entity)? else {
        return None;
    };
    world
        .model_decomposition(&model.asset, *settings)
        .map(|made| made.parts.hulls.len())
}

/// A body's component as `body.add` hands it back: what is set, and `null` for a default.
fn component_json(body: &Body) -> Value {
    json!({
        "mass_kg": body.mass_kg,
        "friction": body.friction,
        "restitution": body.restitution,
        "events": body.events,
        "events_above_impulse_ns": body.events_above_impulse_ns,
        "centre_of_mass_offset_m": body.centre_of_mass_offset_m,
        "carry": body.carry,
    })
}

/// One rigid body of the running world as the answers show it.
fn rigid_json(sim: &Sim, rigid: gamecraft_sim::Rigid) -> Value {
    let entity = sim.world().entity(rigid.id);
    let name = entity.map_or("", |e| e.name.as_str());
    // How many convex parts the body's own collider is made of: one for a box, a ball, a
    // cylinder or the hull of a `convex` model, one per part of a `decomposed` model.
    let parts = entity
        .and_then(|e| collider_parts(sim.world(), e))
        .unwrap_or(1);
    json!({
        "id": rigid.id.0,
        "name": name,
        "position": rigid.position,
        "rotation_y_deg": rigid.orientation.yaw_deg,
        "pitch_deg": rigid.orientation.pitch_deg,
        "roll_deg": rigid.orientation.roll_deg,
        "velocity_mps": rigid.velocity_mps,
        "angular_velocity_dps": rigid.angular_velocity_dps,
        "sleeping": rigid.sleeping,
        // What it weighs with everything mounted on its model, and where that weighs: the
        // body's own mass and the attachments' that declare one (attachment.add, mass_kg).
        "mass_kg": rigid.mass_kg,
        "centre_of_mass": rigid.centre_of_mass,
        "parts": parts,
    })
}

/// Every rigid body of the running world, in id order.
pub(crate) fn bodies_json(sim: &Sim) -> Vec<Value> {
    sim.rigid_bodies()
        .map(|rigid| rigid_json(sim, rigid))
        .collect()
}

/// Puts the problem sentences of the running simulation in `result` (`problems`, at most
/// [`gamecraft_sim::MAX_PROBLEMS`]), and how many more came when any did
/// (`problems_omitted`).
pub(crate) fn put_problems(result: &mut Map<String, Value>, sim: &Sim) {
    result.insert("problems".into(), json!(sim.problems()));
    let dropped = sim.problems_dropped();
    if dropped > 0 {
        result.insert("problems_omitted".into(), json!(dropped));
    }
}

fn running(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))
}

/// The entity `p` names, in the world of `world`.
fn entity_of(
    p: &Params<'_>,
    world: &gamecraft_world::World,
) -> Result<gamecraft_world::EntityId, CommandError> {
    p.entity_named("entity", world)?
        .ok_or_else(|| bad("missing `entity` (id or name)"))
}

/// The answer of the play commands: the entity and its body as it is now.
fn body_of(sim: &Sim, id: gamecraft_world::EntityId) -> Value {
    let body = sim.rigid_body(id).map(|rigid| rigid_json(sim, rigid));
    json!({"entity": id.0, "body": body})
}

fn add_spec() -> CommandSpec {
    spec(
        "body.add",
        "Add Body",
        &format!(
            "Makes the entity a rigid body: it gets a `body` component, so from the next tick \
         the physics moves its `shape` (a box, a cylinder, a sphere, or a prism with a convex \
         outline and no holes: the hull of its extrusion) or, without one, its `model`'s \
         bounding box. It falls, tumbles, lands and sleeps, and every tick its \
         position and three angles are written back into the entity. A field left out keeps \
         what the component had, else its default: the mass of the shape's volume at 500 \
         kg/m3 (a box of 1 m is 500 kg), friction 0.5, no bounce. While editing, the body \
         starts moving when a simulation starts, and its children ride with it (none of them \
         may hold a collider or be a character: entity.attach). Refused for a character (one \
         stands upright and moves by its input), for a child (its parent moves it), for an \
         entity with a child that holds a collider or is a character, and for an entity with \
         neither a `shape` nor a `model`. A world holds at most {} rigid bodies: one more is \
         refused, naming the entity and the limit. While a simulation runs the command acts \
         on the running world, as every world command does: the body is made again with what \
         the component says now, at rest where it is.",
            gamecraft_world::limits::MAX_RIGID_BODIES
        ),
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param(
                "mass_kg",
                T::Number,
                "The body's mass, 0.001 to 1e9 kilograms; left out, the mass of its shape's \
                 volume at 500 kg/m3.",
            )
            .unit("kg"),
            param(
                "friction",
                T::Number,
                "Coulomb friction, 0 (no grip) to 2 (rubber on concrete is about 1.2); left \
                 out, 0.5. The grip between two surfaces is the mean of their frictions.",
            ),
            param(
                "restitution",
                T::Number,
                "Restitution, 0 (no bounce) to 1 (bounces back to where it fell from); left \
                 out, 0.",
            ),
            param(
                "events",
                T::Boolean,
                "Whether its contacts raise `hit` events (a body's, with `impulse_ns` and no \
                 projectile) on the tick a contact begins; left out, false.",
            ),
            param(
                "events_above_impulse_ns",
                T::Number,
                "The normal impulse, newton-seconds, a contact must carry in its first tick \
                 for that event: 0 to 1e9; left out, 50 (a body put down gently is silent).",
            )
            .unit("N·s"),
            param(
                "centre_of_mass_offset_m",
                T::Point3,
                "How far the centre of mass lies from where the body's shape and what is \
                 mounted on it put it: an offset `[x, y, z]` along the body's own axes (x \
                 right, y up, z back), each -100 to 100; left out, what the component had, \
                 else `[0, 0, 0]`, which is also how to take an offset off. The mass and the \
                 inertia about the centre stay the same. `[0, -0.3, 0]` lowers the centre of a \
                 vehicle's body by 0.3 m, so it pitches less under braking; the body's \
                 `centre_of_mass` in `sim.state` shows where it is. The simulation leaves out \
                 a body whose centre would lie more than 1 m outside the box around its \
                 colliders, and says so in `problems`, naming this field.",
            )
            .unit("m"),
            param(
                "carry",
                T::String,
                "How a character carries this body in its hands (body.pick_up): `one_hand`, in \
                 its left so its right keeps its weapon (a lantern, a canister), or `two_hands` \
                 before the chest (a crate). Left out, what the component had, else one hand \
                 for a light, small body (at most 5 kg, reaching at most 0.2 m from its \
                 centre) and both hands for anything else. `sim.state` shows it in the \
                 character's `held.carry`.",
            ),
        ],
        "{entity, body: {mass_kg: number | null, friction: number | null, restitution: number | \
         null, events: boolean, events_above_impulse_ns: number | null, \
         centre_of_mass_offset_m: [x, y, z], carry: \"one_hand\" | \"two_hands\" | null}}: the \
         component as it is now (null: the default)",
        json!({"entity": "Crate", "mass_kg": 20}),
    )
}

/// The way to carry a command names with `carry`: a sentence naming the field and its values
/// for any other word.
fn carry_of(word: &str) -> Result<CarryStyle, CommandError> {
    CarryStyle::of_name(word).ok_or_else(|| {
        bad(format!(
            "`carry` must be \"one_hand\" or \"two_hands\", not `{word}`"
        ))
    })
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let mut body = edit
        .world
        .entity(id)
        .and_then(|e| e.body().cloned())
        .unwrap_or_default();
    if let Some(v) = p.f64("mass_kg")? {
        body.mass_kg = Some(v);
    }
    if let Some(v) = p.f64("friction")? {
        body.friction = Some(v);
    }
    if let Some(v) = p.f64("restitution")? {
        body.restitution = Some(v);
    }
    if let Some(v) = p.bool("events")? {
        body.events = v;
    }
    if let Some(v) = p.f64("events_above_impulse_ns")? {
        body.events_above_impulse_ns = Some(v);
    }
    if let Some(v) = p.point3("centre_of_mass_offset_m")? {
        body.centre_of_mass_offset_m = v;
    }
    if let Some(word) = p.str("carry")? {
        body.carry = Some(carry_of(word)?);
    }
    match edit.world.entity_mut(id) {
        Some(entity) => entity.set_component(Component::Body(body.clone())),
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    Ok(json!({
        "entity": id.0,
        "body": component_json(&body),
    }))
}

fn remove_spec() -> CommandSpec {
    spec(
        "body.remove",
        "Remove Body",
        "Takes the `body` component off the entity: the physics no longer moves it, and it \
         keeps the pose it has. Taking it off an entity that is not a body changes nothing.",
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
        .remove_component("body")
        .is_some();
    Ok(json!({"entity": id.0, "removed": removed}))
}

fn set_velocity_spec() -> CommandSpec {
    spec(
        "body.set_velocity",
        "Set Body Velocity",
        "Gives the rigid body of the entity another velocity between two ticks; it moves with \
         it from the next tick and it wakes. A field left out keeps its value. Refused beyond \
         400 m/s, or a quarter turn in one tick (2700 deg/s); nothing changes then.",
        vec![
            param("entity", T::Entity, "The body: its id or name.").required(),
            param(
                "velocity_mps",
                T::Point3,
                "Metres per second on the world axes (Y up).",
            )
            .unit("m/s"),
            param(
                "angular_velocity_dps",
                T::Point3,
                "Degrees per second about the world axes x, y and z, right-handed.",
            )
            .unit("deg/s"),
        ],
        &format!("{{entity, body: {BODY_DOC}}}"),
        json!({"entity": "Crate", "velocity_mps": [2, 0, 0]}),
    )
    .play()
}

fn set_velocity(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let id = entity_of(&p, sim.world())?;
    let velocity = p.point3("velocity_mps")?;
    let angular = p.point3("angular_velocity_dps")?;
    if velocity.is_none() && angular.is_none() {
        return Err(bad(
            "give `velocity_mps` or `angular_velocity_dps`; a field left out keeps its value, \
             and both left out change nothing",
        ));
    }
    // What is left out keeps its value.
    let now = sim
        .rigid_body(id)
        .map(|r| (r.velocity_mps, r.angular_velocity_dps));
    let (velocity, angular) = match now {
        Some((v, w)) => (velocity.unwrap_or(v), angular.unwrap_or(w)),
        None => ([0.0; 3], [0.0; 3]),
    };
    sim.set_body_velocity(id, velocity, angular)
        .map_err(failed)?;
    session.bump_view();
    let sim = running(session)?;
    Ok(body_of(sim, id))
}

fn impulse_spec() -> CommandSpec {
    spec(
        "body.impulse",
        "Impulse Body",
        "Gives the rigid body of the entity an impulse between two ticks: its velocity \
         changes at once and the body moves with it from the next tick. `impulse_ns` pushes \
         it, `torque_nms` spins it, and `at`, a world point, makes a push off the centre of \
         mass turn it as well. Give at least one of the two. Refused when it would make the \
         body faster than 400 m/s or turn it quicker than 2700 deg/s, and beyond 1e9 on an \
         axis; nothing changes then.",
        vec![
            param("entity", T::Entity, "The body: its id or name.").required(),
            param(
                "impulse_ns",
                T::Point3,
                "The impulse in newton-seconds on the world axes: the velocity changes by \
                 impulse divided by the mass.",
            )
            .unit("N·s"),
            param(
                "torque_nms",
                T::Point3,
                "A torque impulse in newton-metres-seconds about the world axes.",
            )
            .unit("N·m·s"),
            param(
                "at",
                T::Point3,
                "A world point the push is given at, metres (a corner of the box); left out, \
                 the centre of mass.",
            )
            .unit("m"),
        ],
        &format!("{{entity, body: {BODY_DOC}}}"),
        json!({"entity": "Crate", "impulse_ns": [40, 0, 0]}),
    )
    .play()
}

fn impulse(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let id = entity_of(&p, sim.world())?;
    let impulse = p.point3("impulse_ns")?;
    let torque = p.point3("torque_nms")?;
    let at = p.point3("at")?;
    if impulse.is_none() && torque.is_none() {
        return Err(bad(
            "give `impulse_ns` or `torque_nms`; an impulse of 0 on every axis does nothing",
        ));
    }
    sim.impulse_body(
        id,
        impulse.unwrap_or([0.0; 3]),
        torque.unwrap_or([0.0; 3]),
        at,
    )
    .map_err(failed)?;
    session.bump_view();
    let sim = running(session)?;
    Ok(body_of(sim, id))
}

fn teleport_spec() -> CommandSpec {
    spec(
        "body.teleport",
        "Teleport Body",
        "Puts the rigid body of the entity somewhere else at once, between two ticks: at \
         `position`, its base in metres, turned by `yaw_deg`, `pitch_deg` and `roll_deg` (the \
         entity's angles: yaw about +Y, then pitch about its own +X, then roll about its own \
         +Z); each left out stays as it is. Its velocity stays and it wakes, unless `still` is \
         true: then it arrives at rest (its velocity and turn nought; a vehicle's wheels stop \
         spinning and forget the slip they stored and the ground they sank in: the reset of a \
         rolled car). The entity's pose is written now. Give at least one of the five.",
        vec![
            param("entity", T::Entity, "The body: its id or name.").required(),
            param(
                "position",
                T::Point3,
                "Where its base goes, metres on the world axes; within 1e6 m of the origin.",
            )
            .unit("m"),
            param(
                "yaw_deg",
                T::Number,
                "The turn about +Y, counter-clockwise from above.",
            )
            .unit("deg"),
            param(
                "pitch_deg",
                T::Number,
                "The pitch about its own +X after the yaw, -180 to 180: positive raises its \
                 front.",
            )
            .unit("deg"),
            param(
                "roll_deg",
                T::Number,
                "The roll about its own +Z after the pitch, -180 to 180: positive tips its top \
                 towards its left.",
            )
            .unit("deg"),
            param(
                "still",
                T::Boolean,
                "true: the body arrives at rest, whatever it did: a reset (2026-12-07). false \
                 (default): its velocity stays.",
            )
            .default(json!(false)),
        ],
        &format!("{{entity, body: {BODY_DOC}}}"),
        json!({"entity": "Crate", "position": [-6, 3, 4]}),
    )
    .play()
}

fn teleport(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let id = entity_of(&p, sim.world())?;
    let position = p.point3("position")?;
    let still = p.bool("still")?.unwrap_or(false);
    let (yaw, pitch, roll) = (p.f64("yaw_deg")?, p.f64("pitch_deg")?, p.f64("roll_deg")?);
    for (name, value) in [("pitch_deg", pitch), ("roll_deg", roll)] {
        if let Some(value) = value
            && !(-MAX_TILT_DEG..=MAX_TILT_DEG).contains(&value)
        {
            return Err(bad(format!(
                "`{name}` is {value}; it must be from -{MAX_TILT_DEG} to {MAX_TILT_DEG} degrees"
            )));
        }
    }
    if position.is_none() && yaw.is_none() && pitch.is_none() && roll.is_none() && !still {
        return Err(bad(
            "give `position`, `yaw_deg`, `pitch_deg`, `roll_deg` or `still: true`; all left out \
             change nothing",
        ));
    }
    // What is left out stays: the entity's pose as it is.
    let now = sim
        .world()
        .entity(id)
        .map(|e| (e.position, e.orientation()))
        .ok_or_else(|| failed(format!("no entity {id} in the running world")))?;
    let orientation = match (yaw, pitch, roll) {
        (None, None, None) => None,
        (yaw, pitch, roll) => Some(Orientation {
            yaw_deg: yaw.unwrap_or(now.1.yaw_deg),
            pitch_deg: pitch.unwrap_or(now.1.pitch_deg),
            roll_deg: roll.unwrap_or(now.1.roll_deg),
        }),
    };
    sim.teleport_body_still(id, position, orientation, still)
        .map_err(failed)?;
    session.bump_view();
    let sim = running(session)?;
    Ok(body_of(sim, id))
}
