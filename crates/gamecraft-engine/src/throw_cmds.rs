//! Taking a rigid body in the hands and throwing it, as commands
//! (`docs/design/physics.md`, *Pick up and throw*): `body.pick_up`, `body.put_down` and
//! `body.throw`, which act between two ticks (recorded in the journal), and what a character
//! holds as `sim.state` shows it. The same as a press of `interact` and the primary action do
//! (`gamecraft_sim::throw`), with a named body and a sentence for every refusal.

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
        spec: pick_up_spec,
        handler: Handler::Play(pick_up),
    },
    Registration {
        spec: put_down_spec,
        handler: Handler::Play(put_down),
    },
    Registration {
        spec: throw_spec,
        handler: Handler::Play(throw),
    },
];

/// What the character `who` holds, as the answers and `sim.state` show it; `None` for empty
/// hands. `carry` says how it carries the body and where the simulation puts it, in the
/// character's own frame (`gamecraft_sim::Carry`; `design/characters.md`, *Carrying a body*).
pub(crate) fn held_value(sim: &Sim, who: EntityId) -> Option<Value> {
    let held = sim.holding(who)?;
    let mut value = json!({
        "body": held.body.0,
        "ticks": held.ticks,
        "charge": held.charge,
        "speed_mps": held.speed_mps,
        "direction": held.direction,
    });
    if let Some(carry) = sim.carry(who)
        && let Value::Object(fields) = &mut value
    {
        fields.insert("carry".to_owned(), json!(carry));
    }
    Some(value)
}

/// The notation of what a character holds and how it carries it, for the specs.
pub(crate) const HELD_DOC: &str = "{body, ticks, charge, speed_mps, direction, carry: {body, \
    style: \"one_hand\" | \"two_hands\", point: [x, y, z], half: [x, y, z]}} (the body's \
    centre in the character's own frame, x right, y up, z back, and how far it reaches along \
    those axes, metres)";

/// Puts what the character `id` holds in `fields` (`held`), only while it holds a body: every
/// other report reads as it did before the mechanism existed.
pub(crate) fn put_held(fields: &mut Map<String, Value>, sim: &Sim, id: EntityId) {
    if let Some(held) = held_value(sim, id) {
        fields.insert("held".to_owned(), held);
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
        SimError::Throw(why) => failed(why),
        other => failed(other.to_string()),
    }
}

fn pick_up_spec() -> CommandSpec {
    spec(
        "body.pick_up",
        "Pick Up Body",
        "Takes the rigid body of `entity` in the hands of the character `by`: from now on it \
         meets nothing, is put in front of the character every tick and stays there until it \
         is thrown (`body.throw`, or the primary action held and let go) or put down \
         (`body.put_down`, or a press of `interact`). The character needs a `throw` block and \
         empty hands; the body must be a dynamic body that is light enough for the block \
         (its mass limit by default 20 kg), within the character's reach and in front of it, \
         and not in another's hands, not held by a joint and not a vehicle. Every refusal \
         says why, naming the mass and the limit or the distance and the reach.",
        vec![
            param("entity", T::Entity, "The body: its id or name.").required(),
            param(
                "by",
                T::Entity,
                "The character that takes it: its id or name.",
            )
            .required(),
        ],
        &format!("{{by, body, held: {HELD_DOC}}}"),
        json!({"entity": "Crate", "by": "Scout"}),
    )
    .play()
}

fn pick_up(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let world = sim.world();
    let body = p
        .entity_named("entity", world)?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let by = p
        .entity_named("by", world)?
        .ok_or_else(|| bad("missing `by` (id or name)"))?;
    sim.pick_up(by, Some(body)).map_err(refused)?;
    session.bump_view();
    let sim = running(session)?;
    let held = held_value(sim, by);
    Ok(json!({"by": by.0, "body": body.0, "held": held}))
}

fn put_down_spec() -> CommandSpec {
    spec(
        "body.put_down",
        "Put Down Body",
        "The rigid body of `entity` leaves the hands it is in, where it is, at rest: it meets \
         the world again from the next tick and falls if nothing is under it. A sentence for a \
         body in nobody's hands.",
        vec![param("entity", T::Entity, "The body: its id or name.").required()],
        "{by, body}",
        json!({"entity": "Crate"}),
    )
    .play()
}

fn put_down(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let body = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let by = sim.put_down(body).map_err(refused)?;
    session.bump_view();
    Ok(json!({"by": by.0, "body": body.0}))
}

fn throw_spec() -> CommandSpec {
    spec(
        "body.throw",
        "Throw Body",
        "Throws the rigid body of `entity` out of the hands it is in, along its holder's look \
         raised by the `throw` block's `up_bias_deg`: at the block's speed for `charge` (0 to \
         1; left out: a full throw), with the thrower's own motion added. It leaves where it \
         is drawn and meets the world again from the next tick. A sentence for a body in \
         nobody's hands.",
        vec![
            param("entity", T::Entity, "The body: its id or name.").required(),
            param(
                "charge",
                T::Number,
                "How far the throw is charged, 0 (a tap: the block's `min_speed_mps`) to 1 \
                 (its `max_speed_mps`). Left out: 1.",
            ),
        ],
        "{who, body, from, velocity_mps, speed_mps}",
        json!({"entity": "Crate", "charge": 0.6}),
    )
    .play()
}

fn throw(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let body = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let charge = p.f64("charge")?;
    if let Some(charge) = charge
        && !(0.0..=1.0).contains(&charge)
    {
        return Err(bad(format!(
            "`charge` is {charge}; it must be from 0 (a tap) to 1 (a full throw)"
        )));
    }
    let thrown = sim.throw_body(body, charge).map_err(refused)?;
    session.bump_view();
    Ok(json!({
        "who": thrown.who.0,
        "body": thrown.body.0,
        "from": thrown.from,
        "velocity_mps": thrown.velocity,
        "speed_mps": thrown.speed_mps,
    }))
}
