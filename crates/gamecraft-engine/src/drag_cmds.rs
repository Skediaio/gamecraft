//! Taking hold of a body that is down and dragging it, as commands
//! (`docs/design/physics.md`, *Dragging a body*): `body.take` and `body.release`, which act
//! between two ticks (recorded in the journal), and what a character drags as `sim.state` and
//! `entity.get` show it. The same as a press of `grab` in the input record does
//! (`gamecraft_sim::drag`), with a named body and a sentence for every refusal.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::{Sim, SimError};
use gamecraft_world::EntityId;
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: take_spec,
        handler: Handler::Play(take),
    },
    Registration {
        spec: release_spec,
        handler: Handler::Play(release),
    },
];

/// What the character `who` drags, as the answers and `sim.state` show it; `None` while it
/// drags nothing. `shoulders` are the body's two shoulders in the character's own frame
/// (`gamecraft_sim::Dragging`): where the hands go.
pub(crate) fn dragging_value(sim: &Sim, who: EntityId) -> Option<Value> {
    let dragging = sim.drag(who)?;
    Some(json!({
        "body": dragging.body.0,
        "shoulders": dragging.shoulders,
        "point": dragging.point,
    }))
}

/// The notation of what a character drags, for the specs.
pub(crate) const DRAGGING_DOC: &str = "{body, shoulders: [[x, y, z], [x, y, z]], point: [x, y, \
    z]} (the body's two shoulders and the middle between them, metres in the character's own \
    frame: x right, y up, z back; where the hands go)";

/// Puts what the character `id` drags in `fields` (`dragging`), and on the body the one that
/// drags it (`dragged_by`), only while there is a hold: every other report reads as it did
/// before the mechanism existed.
pub(crate) fn put_dragging(fields: &mut Map<String, Value>, sim: &Sim, id: EntityId) {
    if let Some(dragging) = dragging_value(sim, id) {
        fields.insert("dragging".to_owned(), dragging);
    }
    if let Some(holder) = sim.dragging_of(id) {
        fields.insert("dragged_by".to_owned(), json!(holder.0));
    }
}

fn running(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))
}

/// A command's error from the simulation's refusal: a sentence either way.
fn refused(error: SimError) -> CommandError {
    match error {
        SimError::Drag(why) => failed(why),
        other => failed(other.to_string()),
    }
}

fn take_spec() -> CommandSpec {
    spec(
        "body.take",
        "Take Hold Of Body",
        "The character `by` takes hold of the character `entity`, which is down (dead, or down \
         and alive), to drag it by its shoulders: from now on it follows `by` over the ground \
         as `by` walks backwards facing it, at the share of its walk its `drag` block says, \
         until it lets go (`body.release`, or a press of `grab`) or the hold ends by itself. \
         `by` needs a `drag` block and empty hands (no rigid body in its hands, no body \
         dragged); the body must be down, dragged by nobody, not floating in deep water, \
         within `by`'s reach (`character.reach_m`) and in front of it. A body in a seat of a \
         vehicle leaves it at once, onto the ground `vehicle.exit` would put it on; a vehicle \
         faster than `by` walks, or no free ground by the seat's exit, and it is refused and \
         stays. Left out, `entity` is the nearest body `by` reaches and faces; `taken` is \
         false when there is none. The `body_taken` event says so.",
        vec![
            param(
                "by",
                T::Entity,
                "The character that takes hold: its id or name.",
            )
            .required(),
            param(
                "entity",
                T::Entity,
                "The body that is down: its id or name. Left out: the nearest one in reach.",
            ),
        ],
        &format!("{{by, body, taken, dragging: {DRAGGING_DOC}}}"),
        json!({"entity": "Casualty", "by": "Medic"}),
    )
    .play()
}

fn take(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let world = sim.world();
    let body = p.entity_named("entity", world)?;
    let by = p
        .entity_named("by", world)?
        .ok_or_else(|| bad("missing `by` (id or name)"))?;
    let taken = sim.take_body(by, body).map_err(refused)?;
    session.bump_view();
    let sim = running(session)?;
    let body = body.or_else(|| sim.drag(by).map(|d| d.body));
    Ok(json!({
        "by": by.0,
        "body": body.map(|b| b.0),
        "taken": taken,
        "dragging": dragging_value(sim, by),
    }))
}

fn release_spec() -> CommandSpec {
    spec(
        "body.release",
        "Let Go Of Body",
        "The character that drags `entity` lets go of it, where it is: the body lies where it \
         was left and settles. The `body_released` event says so. A sentence for a body in \
         nobody's hold.",
        vec![
            param(
                "entity",
                T::Entity,
                "The body that is dragged: its id or name.",
            )
            .required(),
        ],
        "{who, body}",
        json!({"entity": "Casualty"}),
    )
    .play()
}

fn release(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let body = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let who = sim.release_body(body).map_err(refused)?;
    session.bump_view();
    Ok(json!({"who": who.0, "body": body.0}))
}
