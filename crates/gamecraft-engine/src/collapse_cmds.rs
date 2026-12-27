//! `collapse.inspect`: how the fall of a character is chosen (`docs/design/death.md`), and what
//! the answers list of one that has fallen.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::Sim;
use gamecraft_sim::collapse::{Fallen, Plan};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: inspect_spec,
    handler: Handler::Query(inspect),
}];

fn inspect_spec() -> CommandSpec {
    spec(
        "collapse.inspect",
        "Inspect a Fall",
        "Why a character falls the way it does (design/death.md). Of one on its feet whose \
         `character` has a `collapse` block: the fall it would take if it went down in this \
         tick, hit by something that comes from `from_deg`: the falls of its model (its clips \
         `fall_back`, `fall_front`, `fall_left`, `fall_right` and those with \
         `extras.gamecraft.fall`), else the engine's own four, in the order they are looked at, \
         with whether each fits its stance, the side of the hit and whether it moves, and for \
         every heading tried what was in the way of its body. The first with room is the one it \
         takes; without any it slumps where it stands (`slump`). Of one that is down: the fall \
         it took and where that is now, while the world plays. While it only edits, the plan is \
         the document's, as the simulation sees it. Changes nothing.",
        vec![
            param("entity", T::Entity, "The character: its id or name.").required(),
            param(
                "from_deg",
                T::Number,
                "Where the hit comes from, seen from the character: degrees counter-clockwise \
                 from north (-z), as a rotation_y_deg. Left out: a death without a direction, \
                 of its wounds or by a command. Of no use for one that is down.",
            )
            .unit("deg"),
        ],
        "{entity, down, fallen?: {since_tick, fall, own, stage, lies, to_deg, at, rotation, size, \
         velocity_mps, rests_on}, plan?: {fall, own, to_deg, from, moving, stance, probes, \
         falls: [{fall, own, fits: {stance, side, moving}, tried: [{to_deg, room, by?, \
         at_deg?}]}]}}: `fallen` as entity.get lists it (its `stage`: falling, settling, \
         resting or floating); in `plan` `from` is the side of the body the hit comes from, \
         `to_deg` the way the head goes, `room` whether the body had room that way, else `by` \
         the entity in its way (null: the ground) when the body was `at_deg` from upright; \
         `probes` how many boxes were tested",
        json!({"entity": "Scout", "from_deg": 90}),
    )
    .query()
}

fn inspect(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    // While the world plays its simulation; while it only edits, the document as the
    // simulation sees it, so a fall can be looked at before anybody dies.
    let kept;
    let sim: &Sim = match session.live() {
        Some(sim) => sim,
        None => {
            kept = session.perception_world()?;
            kept.as_ref()
        }
    };
    let id = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("`entity` is missing: give the id or the name of a character"))?;
    let from_deg = p.f64("from_deg")?;
    if from_deg.is_some_and(|deg| !deg.is_finite()) {
        return Err(bad("`from_deg` must be a number of degrees, or left out"));
    }
    let entity = sim.world().entity(id);
    let Some(character) = entity.and_then(|e| e.character()) else {
        return Err(bad(format!(
            "`entity` names entity {id}, which is no character: only a character falls"
        )));
    };
    if character.collapse.is_none() {
        return Err(bad(format!(
            "`entity` names character {id}, whose `character` has no `collapse` block: it lies on \
             its left side at once when it goes down; give it {{\"collapse\": {{}}}} with \
             component.set"
        )));
    }
    let down = entity.is_some_and(gamecraft_world::Entity::is_down);
    let mut out = json!({"entity": id.0, "down": down});
    if let Some(map) = out.as_object_mut() {
        if let Some(fallen) = sim.fallen(id) {
            map.insert("fallen".into(), fallen_json(fallen));
        }
        // The other way than the hit goes: it comes from there.
        if let Some(plan) = sim.inspect_collapse(id, from_deg) {
            map.insert("plan".into(), plan_json(&plan));
        }
    }
    Ok(out)
}

/// What `sim.state`, `sim.step`, `gm.overview` and `entity.get` list as `fallen` of a character
/// whose body fell; `None` for any other.
pub(crate) fn fallen_of(sim: &Sim, id: EntityId) -> Option<Value> {
    sim.fallen(id).map(fallen_json)
}

fn fallen_json(f: &Fallen) -> Value {
    json!({
        "since_tick": f.since_tick,
        "fall": f.fall,
        "own": f.own,
        "stage": f.stage.name(),
        "lies": f.lies.name(),
        "to_deg": f.to_deg,
        "at": f.pose.position,
        "rotation": f.pose.rotation,
        "size": f.size,
        "velocity_mps": f.velocity.linear,
        "rests_on": f.rests_on().map(|id| id.0).collect::<Vec<u64>>(),
    })
}

fn plan_json(plan: &Plan) -> Value {
    let falls: Vec<Value> = plan
        .falls
        .iter()
        .map(|looked| {
            let [stance, side, moving] = looked.fits;
            let tried: Vec<Value> = looked
                .tried
                .iter()
                .map(|t| match t.met {
                    None => json!({"to_deg": t.to_deg, "room": true}),
                    Some(met) => json!({
                        "to_deg": t.to_deg,
                        "room": false,
                        "by": met.by.map(|id| id.0),
                        "at_deg": met.at_deg,
                    }),
                })
                .collect();
            json!({
                "fall": looked.fall,
                "own": looked.own,
                "fits": {"stance": stance, "side": side, "moving": moving},
                "tried": tried,
            })
        })
        .collect();
    json!({
        "fall": plan.fall,
        "own": plan.own,
        "to_deg": plan.to_deg,
        "from": plan.from.map(gamecraft_world::BodySide::name),
        "moving": plan.moving,
        "stance": plan.stance,
        "probes": plan.probes,
        "falls": falls,
    })
}
