//! A queue of orders (`docs/guide/game-master.md`, *A queue of orders*): the orders that wait
//! behind the one a character follows are data of its behaviour (`Behaviour::queue`), added
//! by `gm.order {queue: true}`, and the engine takes the first when the order before it is
//! done ([`sync`], between the ticks, as it plans the ways over the mesh). `gm.waypoint` moves
//! or takes off one order of a character: the one it follows or one that waits.
//!
//! The simulation does not read the queue: the engine writes the next mode and route into the
//! running world at a tick that depends only on the world, so a journal replays to the same
//! hash.

use crate::error::{CommandError, bad, failed};
use crate::gm_cmds::{characters_of, order_targets, order_word, queue_json};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::limits::MAX_COORDINATE_M;
use gamecraft_world::{Behaviour, BehaviourMode, Component, Entity, EntityId, QueuedOrder};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: waypoint_spec,
    handler: Handler::World(waypoint),
}];

/// How close to the point of a move a character stands for the move to be done, metres:
/// wider than the simulation's own arrival, so two characters sent to one point both arrive.
pub(crate) const QUEUE_ARRIVE_M: f64 = 1.5;
/// Every how many ticks the queues are looked at: a tenth of a second.
pub(crate) const QUEUE_CHECK_TICKS: u64 = 6;

/// The order a behaviour follows now, as a queued one is written.
fn followed(b: &Behaviour) -> QueuedOrder {
    QueuedOrder {
        mode: b.mode,
        route: b.route.clone(),
    }
}

/// Whether the order `entity` follows is done: it has no end, or the character stands at the
/// point of its move.
fn done(entity: &Entity, b: &Behaviour) -> bool {
    let (BehaviourMode::Patrol, [[x, z]]) = (b.mode, b.route.as_slice()) else {
        return true;
    };
    let [px, _, pz] = entity.position;
    let (dx, dz) = (px - x, pz - z);
    (dx * dx + dz * dz).sqrt() <= QUEUE_ARRIVE_M
}

/// After the tick `tick` of the running world: every character whose order is done and that
/// has one waiting takes it (the lowest ids first, in one change of the world), and the ways
/// over the mesh are planned for the new routes. A character that is down keeps its queue.
pub(crate) fn sync(session: &mut Session, tick: u64) {
    if !tick.is_multiple_of(QUEUE_CHECK_TICKS) {
        return;
    }
    let due: Vec<EntityId> = characters_of(session)
        .filter(|e| !e.is_down())
        .filter(|e| {
            e.behaviour()
                .is_some_and(|b| !b.queue.is_empty() && done(e, b))
        })
        .map(|e| e.id)
        .collect();
    if due.is_empty() {
        return;
    }
    let Some(sim) = session.live_mut() else {
        return;
    };
    let mut world = sim.world().clone();
    for id in due {
        let Some(entity) = world.entity_mut(id) else {
            continue;
        };
        let Some(mut b) = entity.behaviour().cloned() else {
            continue;
        };
        if b.queue.is_empty() {
            continue;
        }
        let next = b.queue.remove(0);
        b.mode = next.mode;
        b.route = next.route;
        entity.set_component(Component::Behaviour(b));
    }
    // The orders were checked when they were queued; a world the simulation refuses all the
    // same stays as it was, with its queues.
    if sim.replace_world(world).is_ok() {
        crate::walk::sync_walks(session);
    }
}

fn waypoint_spec() -> CommandSpec {
    spec(
        "gm.waypoint",
        "Game Master Waypoint",
        "Moves or takes off one order of characters without sending the others again: \
         `index` 0 is the order a character follows, 1 the first that waits behind it \
         (gm.order with `queue`), and so on. `by` shifts every point of that order's route by \
         [dx, dz] metres, so a squad in a formation keeps its shape; `remove` takes the order \
         off: the ones behind it move up, and when the order followed is taken off the first \
         that waits starts at once, or the character holds when none waits. Exactly one of \
         `by` and `remove`. A character without a behaviour gets one with the defaults, which \
         holds. Works on the running world as on the document.",
        vec![
            param(
                "entity",
                T::Any,
                "Who: a character's id or name, `tag:<tag>` for every character with that tag, \
                 or a list of these (at most 256).",
            )
            .required(),
            param(
                "index",
                T::Integer,
                "Which order: 0 the one followed, 1 to 32 the ones that wait, first to come \
                 first.",
            )
            .required(),
            param(
                "by",
                T::Point2,
                "Shift the order's points by [dx, dz]; an order without a point (hold, guard) \
                 is refused.",
            )
            .unit("m"),
            param("remove", T::Boolean, "true: take the order off."),
        ],
        "{changed: [{id, name, mode, route, queue}]}",
        json!({"entity": "Scout", "index": 0, "remove": true}),
    )
}

fn waypoint(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let index = p
        .u64("index")?
        .ok_or_else(|| bad("missing `index`: 0 for the order followed, 1 for the first waiting"))?;
    let by = p.point2("by")?;
    let remove = p.bool("remove")?.unwrap_or(false);
    if by.is_some() == remove {
        return Err(bad(
            "give exactly one of `by` ([dx, dz] to shift the order's points) and `remove: true`",
        ));
    }
    let targets = order_targets(&edit.world, &p)?;
    let mut changed = Vec::new();
    for id in targets {
        let entity = edit
            .world
            .entity_mut(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        // A character without a behaviour gets one with the defaults, as gm.order gives it:
        // it holds, and has no order waiting.
        let mut b: Behaviour = entity.behaviour().cloned().unwrap_or_default();
        let waiting = b.queue.len();
        let at = usize::try_from(index).unwrap_or(usize::MAX);
        if at > waiting {
            return Err(bad(format!(
                "`index` is {index}; entity {id} (\"{}\") follows one order (0) and has \
                 {waiting} waiting (1 to {waiting})",
                entity.name
            )));
        }
        if let Some([dx, dz]) = by {
            let mut order = match at.checked_sub(1) {
                None => followed(&b),
                Some(n) => b.queue.get(n).cloned().unwrap_or_default(),
            };
            if order.route.is_empty() {
                return Err(bad(format!(
                    "`by`: order {index} of entity {id} (\"{}\") is a {} and has no point to \
                     shift",
                    entity.name,
                    order_word(&order)
                )));
            }
            for (i, [x, z]) in order.route.iter_mut().enumerate() {
                *x += dx;
                *z += dz;
                if !(x.abs() <= MAX_COORDINATE_M && z.abs() <= MAX_COORDINATE_M) {
                    return Err(bad(format!(
                        "`by` [{dx}, {dz}] puts point {} of the order outside the world \
                         (within {MAX_COORDINATE_M} m of its middle)",
                        i + 1
                    )));
                }
            }
            match at.checked_sub(1) {
                None => b.route = order.route,
                Some(n) => {
                    if let Some(slot) = b.queue.get_mut(n) {
                        *slot = order;
                    }
                }
            }
        } else {
            match at.checked_sub(1) {
                None if b.queue.is_empty() => {
                    b.mode = BehaviourMode::Idle;
                    b.route.clear();
                }
                None => {
                    let next = b.queue.remove(0);
                    b.mode = next.mode;
                    b.route = next.route;
                }
                Some(n) => {
                    b.queue.remove(n);
                }
            }
        }
        changed.push(json!({
            "id": id.0,
            "name": entity.name,
            "mode": b.mode.name(),
            "route": b.route,
            "queue": queue_json(&b.queue),
        }));
        entity.set_component(Component::Behaviour(b));
        entity
            .validate()
            .map_err(|e| bad(format!("entity {id} (\"{}\"): {e}", entity.name)))?;
    }
    Ok(json!({"changed": changed}))
}
