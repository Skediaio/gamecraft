//! The separable parts of a launcher while playing (`docs/design/clips.md`): `launcher.part`
//! sets the state of a held part (the cover, the bolt, the selector) and `launcher.charge`
//! sends the bolt home, and the JSON of the states and of the loose parts that `sim.state`,
//! `entity.get` and `sim.fire` show.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::Sim;
use gamecraft_world::{Component, EntityId, PartRole};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: part_spec,
        handler: Handler::Play(part),
    },
    Registration {
        spec: charge_spec,
        handler: Handler::Play(charge),
    },
];

/// A held part of a launcher's model as a picture draws it (`docs/design/clips.md`, *Held
/// parts*): the node, by base name (`_LOD<n>` alike), and the clip whose last pose the part
/// holds; `None` for a state that is data only, which draws the node as it rests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartState {
    /// The node, by base name.
    pub node: String,
    /// The clip whose last pose the part holds, by name; `None` for a state without one.
    pub clip: Option<String>,
}

/// A loose part as a picture draws it (`docs/design/clips.md`, *Loose parts*): the node's mesh
/// of a launcher's model, where the part's body lies, and where it came out of at the shot
/// (for the first person's handover from the drawn weapon).
#[derive(Clone, Debug, PartialEq)]
pub struct LooseState {
    /// The model the node is of, by its asset path (a pack's `assets/` folder).
    pub asset: String,
    /// The node, by base name.
    pub node: String,
    /// Where the node's frame is in the world, metres.
    pub position: [f64; 3],
    /// How the node's frame is turned: a unit quaternion, `(x, y, z, w)`.
    pub rotation: [f64; 4],
    /// The simulation's number of the part, from 1.
    pub id: u64,
    /// The entity whose launcher threw it.
    pub entity: EntityId,
    /// How long the part has flown, the simulation's seconds: how long ago the shot was; a
    /// tick when the simulation's step that threw it is over (it flies one tick in the step
    /// it is thrown in).
    pub age_s: f64,
    /// The socket it came out of, by name, and that socket's frame in the world at the shot:
    /// where the simulation had it on the weapon the body carries.
    pub socket: String,
    pub outlet: [f64; 3],
    pub outlet_rotation: [f64; 4],
}

/// What a running simulation has of the launchers' separable parts, for whoever draws a
/// picture or a frame ([`parts_state`]): held by state, loose in the world, and the nodes of
/// a weapon's model that are out while their parts are. Plain data: nothing of it is kept in
/// a document or hashed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartsState {
    /// The held parts of each launcher's model ([`PartState`]), by entity, in id order.
    pub held: Vec<(EntityId, Vec<PartState>)>,
    /// The loose parts in the world, in the simulation's order.
    pub loose: Vec<LooseState>,
    /// The nodes of each launcher's model that are out in the world, by base name
    /// ([`Sim::out_nodes`]), by entity; a launcher with none is left out.
    pub out: Vec<(EntityId, Vec<String>)>,
}

/// How long a part thrown in the step that ended at tick `born` has flown when the simulation
/// stands at `tick`: the steps since, as seconds. `born` is the first tick the part was seen
/// in, and it flew one tick in the step it was thrown in.
pub(crate) fn flight_s(tick: u64, born: u64) -> f64 {
    tick.saturating_add(1).saturating_sub(born) as f64 * gamecraft_sim::DT
}

/// The separable parts of the running simulation `sim`, for a picture ([`PartsState`]).
pub fn parts_state(sim: &Sim) -> PartsState {
    PartsState {
        held: sim
            .picture_part_clips()
            .into_iter()
            .map(|(id, parts)| {
                (
                    id,
                    parts
                        .into_iter()
                        .map(|part| PartState {
                            node: part.node,
                            clip: part.clip,
                        })
                        .collect(),
                )
            })
            .collect(),
        loose: sim
            .loose_parts()
            .iter()
            .map(|part| LooseState {
                asset: part.asset.clone(),
                node: part.node.clone(),
                position: part.pose.position,
                rotation: part.pose.rotation,
                id: part.id,
                entity: part.entity,
                age_s: flight_s(sim.tick(), part.born_tick),
                socket: part.outlet.socket.clone(),
                outlet: part.outlet.pose.position,
                outlet_rotation: part.outlet.pose.rotation,
            })
            .collect(),
        out: sim
            .picture_out_nodes()
            .into_iter()
            .filter(|(_, nodes)| !nodes.is_empty())
            .collect(),
    }
}

/// The notation of the states of a launcher's held parts.
pub(crate) const PARTS_DOC: &str = "{cover: \"closed\" | \"open\", bolt: \"home\" | \"back\", \
    selector: <a fire mode>}";
/// The notation of a loose part.
pub(crate) const LOOSE_DOC: &str = "{id, entity, asset, node, born_tick, until_tick, position, \
    rotation, velocity: {linear, angular}, sleeping}";

fn running(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))
}

/// `{cover, bolt, selector}`: the state of each held part of a launcher while playing, null
/// without a running launcher that declares any.
pub(crate) fn parts_json(sim: &Sim, id: EntityId) -> Value {
    match sim.part_states(id) {
        Some(states) => Value::Object(
            states
                .iter()
                .map(|(role, state)| (role.name().to_string(), json!(state)))
                .collect(),
        ),
        None => Value::Null,
    }
}

/// The loose parts of the running world, in id order; `[]` when none is loose.
pub(crate) fn loose_json(sim: &Sim) -> Vec<Value> {
    sim.loose_parts()
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "entity": p.entity.0,
                "asset": p.asset,
                "node": p.node,
                "born_tick": p.born_tick,
                "until_tick": p.until_tick,
                "position": p.pose.position,
                "rotation": p.pose.rotation,
                "velocity": {
                    "linear": p.velocity.linear,
                    "angular": p.velocity.angular,
                },
                "sleeping": p.sleeping,
            })
        })
        .collect()
}

/// Puts `parts` of the entity in `fields` when its launcher declares held parts (a launcher
/// without them lists none, as it always did).
pub(crate) fn put_parts(fields: &mut serde_json::Map<String, Value>, sim: &Sim, id: EntityId) {
    if let Some(states) = sim.part_states(id) {
        let parts: serde_json::Map<String, Value> = states
            .iter()
            .map(|(role, state)| (role.name().to_string(), json!(state)))
            .collect();
        fields.insert("parts".into(), Value::Object(parts));
    }
}

fn part_spec() -> CommandSpec {
    spec(
        "launcher.part",
        "Set Launcher Part",
        "Sets the state of a held part of a launcher: the cover (`closed` or `open`), the bolt \
         (`home` or `back`) or the selector (one of the fire modes it declares). While the \
         world plays it sets the state of the running launcher, and a picture poses the part \
         by the last pose of the state's clip from then on; the shot that empties the magazine \
         holds the bolt back again, whatever this set, and keeps it back through the reload. \
         Without a running simulation it sets where the selector starts in the document (its \
         `at_start`, one undo step); the cover and the bolt follow the shots, so without a \
         simulation there is nothing to set. Fire modes are not on this base: the selector is \
         data a pack declares and a clip shows.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity with the `launcher` component, or with `weapons`: then the slot \
                 in its hands. Its id or name.",
            )
            .required(),
            param(
                "part",
                T::String,
                "Which held part: `cover`, `bolt` or `selector`, as declared in \
                 `launcher.parts`.",
            )
            .allowed(&["cover", "bolt", "selector"])
            .required(),
            param(
                "state",
                T::String,
                "The state: one the part declares in its `states` (`open` for the cover, \
                 `back` for the bolt, a fire mode for the selector), or the rest pose's own \
                 (`closed`, `home`).",
            )
            .required(),
        ],
        &format!("{{entity, parts: {PARTS_DOC}}}"),
        json!({"entity": "Scout", "part": "selector", "state": "auto"}),
    )
    .play()
}

fn part(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("entity", session.current_world())?;
    let part = p.str("part")?.ok_or_else(|| bad("`part` is missing"))?;
    let state = p.str("state")?.ok_or_else(|| bad("`state` is missing"))?;
    let Some(role) = PartRole::parse(part) else {
        return Err(bad(format!(
            "`part` is {part:?}; it must be `cover`, `bolt` or `selector`"
        )));
    };
    if session.live().is_none() {
        return set_start(session, id, role, state);
    }
    running(session)?
        .set_part(id, role, state)
        .map_err(failed)?;
    session.bump_view();
    let sim = running(session)?;
    Ok(json!({
        "entity": id.0,
        "parts": parts_json(sim, id),
    }))
}

/// Without a simulation: where the selector starts in the document, as one undo step. The
/// launcher is the one the entity draws: its own, else the slot in its hands (the `active`
/// slot of the `weapons` it carries).
fn set_start(
    session: &mut Session,
    id: EntityId,
    role: PartRole,
    state: &str,
) -> Result<Value, CommandError> {
    let (launcher, slot) = {
        let entity = session
            .current_world()
            .entity(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        match entity.weapons() {
            Some(weapons) => (
                weapons.slots.get(weapons.active).map(|slot| &slot.launcher),
                Some(weapons.active),
            ),
            None => (entity.launcher(), None),
        }
    };
    let launcher = launcher
        .ok_or_else(|| {
            failed(format!(
                "entity {id} has no launcher component; add one with component.add"
            ))
        })?
        .clone();
    if role != PartRole::Selector {
        return Err(failed(format!(
            "no simulation is running, and the {} follows the shots: start one with sim.start \
             to set it; only the selector's start is declared in the document \
             (launcher.parts.selector.at_start)",
            role.name()
        )));
    }
    let Some(parts) = launcher.parts.as_ref().filter(|p| p.selector.is_some()) else {
        return Err(failed(format!(
            "launcher {id} has no selector part; declare launcher.parts.selector first"
        )));
    };
    if !parts
        .selector
        .as_ref()
        .is_some_and(|s| s.states.contains_key(state))
    {
        let known: Vec<&str> = parts
            .selector
            .iter()
            .flat_map(|s| s.states.keys())
            .map(String::as_str)
            .collect();
        return Err(bad(format!(
            "`state` is `{state}` for the selector; it must be one of its fire modes ({}), \
             declared in launcher.parts.selector.states",
            known.join(", ")
        )));
    }
    session
        .change_document(|world| {
            let entity = world
                .entity_mut(id)
                .ok_or_else(|| failed(format!("entity {id} is no longer in the world")))?;
            // Where the selector starts, in the launcher the entity draws: that of the
            // slot the document puts in its hands, or its own.
            match slot {
                Some(slot) => {
                    let mut weapons = entity
                        .weapons()
                        .ok_or_else(|| failed(format!("entity {id} no longer carries weapons")))?
                        .clone();
                    let Some(carried) = weapons.slots.get_mut(slot) else {
                        return Err(failed(format!("entity {id} has no weapons slot {slot}")));
                    };
                    let Some(selector) = carried
                        .launcher
                        .parts
                        .as_mut()
                        .and_then(|p| p.selector.as_mut())
                    else {
                        return Ok(());
                    };
                    selector.at_start = state.to_string();
                    entity.set_component(Component::Weapons(weapons));
                }
                None => {
                    let mut launcher = entity
                        .launcher()
                        .ok_or_else(|| failed(format!("entity {id} has no launcher component")))?
                        .clone();
                    if let Some(selector) =
                        launcher.parts.as_mut().and_then(|p| p.selector.as_mut())
                    {
                        selector.at_start = state.to_string();
                    }
                    entity.set_component(Component::Launcher(launcher));
                }
            }
            Ok(())
        })
        .map_err(failed)?;
    Ok(json!({
        "entity": id.0,
        "at_start": state,
    }))
}

fn charge_spec() -> CommandSpec {
    spec(
        "launcher.charge",
        "Charge Launcher",
        "Sends the bolt of a launcher home (`home`): out of the `back` it holds on an empty \
         magazine, during the reload and after it, as a hand does that racks the charging \
         handle. A \
         picture poses the bolt by the last pose of the clip of `home` from then on, and the \
         next shot that empties the magazine holds it back again. The launcher is the one in \
         the entity's hands: its own, or for a character with `weapons` the slot it has \
         drawn.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity with the `launcher` component, or with `weapons`: then the slot \
                 in its hands. Its id or name.",
            )
            .required(),
        ],
        &format!("{{entity, parts: {PARTS_DOC}}}"),
        json!({"entity": "Scout"}),
    )
    .play()
}

fn charge(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let id = p.required_entity("entity", sim.world())?;
    sim.charge(id).map_err(failed)?;
    session.bump_view();
    let sim = running(session)?;
    Ok(json!({
        "entity": id.0,
        "parts": parts_json(sim, id),
    }))
}
