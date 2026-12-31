//! Felling and breaking (`docs/design/physics.md`, *Felling and breaking*): `plant.fell` and
//! `entity.break`, World commands. Each is the document edit the simulation's own felling and
//! breaking make: a felled plant records its felling and gets its stump, and its trunk is a new
//! entity with a body; a broken entity goes and its pieces stand in its place, each with a
//! body. While playing, the running world takes the change over at once: the trunk falls
//! hinged to its stump from the next tick, and the pieces fly. Each says its event once, from
//! the `after` of its take-over, between the ticks: `plant_felled` and `entity_broken`, with
//! the character `who` names as the one that did, when one is named.

use crate::error::{CommandError, bad, failed};
use crate::mount_cmds::why;
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::breaking::break_entity;
use gamecraft_sim::felling::{fell, felled_event, trunk_of};
use gamecraft_world::{Entity, EntityId};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: fell_spec,
        handler: Handler::World(fell_a_plant),
    },
    Registration {
        spec: break_spec,
        handler: Handler::World(break_an_entity),
    },
];

/// How far from `at` a plant may be to be the one `plant.fell` fells, metres, when `reach_m`
/// is left out.
pub(crate) const FELL_REACH_M: f64 = 5.0;

fn fell_spec() -> CommandSpec {
    spec(
        "plant.fell",
        "Fell Plant",
        "Cuts a standing plant down: the plant keeps its recipe and records the felling in its \
         `plant` component (`felled`: the way it fell, its trunk, that it hangs on the stump), \
         its shape becomes a stump (a solid cylinder as wide as the trunk, 0.3 m high or its \
         radius and 0.1 m when that is more), \
         and its trunk is a new entity, a cylinder as long and as wide as the trunk was, with a \
         `body` of its volume at the world's wood density (physics.felling.wood_density_kg_m3), \
         standing on the stump leaning the way it falls. While playing, the simulation hinges \
         the trunk to the stump's edge from the next tick: it falls the way `direction_deg` \
         says (design/physics.md, *Felling and breaking*), in the time its own equation of \
         motion gives, and lies; from then on it is a body a machine or a character may push \
         (sim.state's `fellings` says how far each leans). While playing, `plant_felled` is \
         raised on the tick of the cut, with `who` when one is named; a trigger on it counts \
         what is cut, and one on `trunk_landed` knows when the trunk lies still. A plant of a \
         species without a trunk \
         (a shrub, grass, a hedge) cannot be felled. Refused, naming the parameter and the \
         nearest valid value, for an entity that is no plant or is felled already, a point with \
         no plant to fell near it, a direction that is not a number, and a `who` that is no \
         character.",
        vec![
            param(
                "plant",
                T::Entity,
                "The plant: its id or name. Give it, or `at` instead.",
            ),
            param(
                "at",
                T::Point3,
                "A point [x, y, z] in metres, in place of `plant`: the standing plant with a \
                 trunk whose base is nearest, within `reach_m` of it.",
            )
            .unit("m"),
            param(
                "reach_m",
                T::Number,
                "How far from `at` that plant may stand, metres. Left out: 5.",
            )
            .unit("m")
            .default(json!(5.0)),
            param(
                "direction_deg",
                T::Number,
                "The way the trunk falls, degrees as an entity's yaw: 0 towards -z, 90 towards \
                 -x. Left out: the way the plant faces.",
            )
            .unit("deg"),
            param(
                "who",
                T::Entity,
                "The character that cuts it: its id or name, the `who` of the `plant_felled` \
                 event. Left out, the game master does, and nobody needs to be near.",
            ),
        ],
        "{plant: id, trunk: id, direction_deg, trunk_length_m, trunk_radius_m, trunk_mass_kg, \
         stump_height_m}",
        json!({"plant": "Oak", "direction_deg": 90}),
    )
}

fn break_spec() -> CommandSpec {
    spec(
        "entity.break",
        "Break Entity",
        "Breaks an entity that has a `breakable` component: it goes, and its pieces stand in \
         its place, each a cube with a `body`, as many as the component's `count` says, their \
         volumes added up the volume of what broke, laid out as its seed says (the same seed \
         the same pieces; design/physics.md, *Felling and breaking*). While playing, the \
         pieces fly from the next tick, thrown as the breaking throws them, and land. While \
         playing, `entity_broken` is raised on the tick of the breaking, with `who` when one is \
         named: a trigger on it counts what broke. A \
         breakable with a `health` component at 0 breaks by itself when a hit brings it there. \
         Refused, naming the entity, for one without a `breakable` component (entity.set_component \
         gives one), without a shape of a positive size to share out, for an unknown entity, and \
         for a `who` that is no character.",
        vec![
            param("entity", T::Entity, "The entity to break: its id or name.").required(),
            param(
                "who",
                T::Entity,
                "The character that breaks it: its id or name, the `who` of the \
                 `entity_broken` event. Left out, the game master does.",
            ),
        ],
        "{entity: id, name, volume_m3, pieces: [{entity, side_m, volume_m3, velocity_mps, \
         angular_velocity_dps}]}",
        json!({"entity": "Crate"}),
    )
}

/// The standing plant `p` names: by `plant`, or by `at` the one with a trunk whose base is
/// nearest within `reach_m`.
fn plant_to_fell(p: &Params<'_>, edit: &Edit<'_>) -> Result<EntityId, CommandError> {
    let named = p.entity_named("plant", &edit.world)?;
    let at = p.point3("at")?;
    let reach_m = p.f64("reach_m")?.unwrap_or(FELL_REACH_M);
    match (named, at) {
        (Some(plant), None) => Ok(plant),
        (None, Some(at)) => nearest_plant(edit, at, reach_m),
        (None, None) => Err(bad(
            "give `plant` (the plant's id or name), or `at` (a point [x, y, z] in metres near \
             its base)",
        )),
        (Some(_), Some(_)) => Err(bad(
            "give `plant` (the plant's id or name) or `at` (a point [x, y, z] in metres), not \
             both",
        )),
    }
}

/// The standing plant with a trunk whose base is nearest to `at`, within `reach_m`; refused
/// with the nearest one and its distance when there is none that near.
fn nearest_plant(edit: &Edit<'_>, at: [f64; 3], reach_m: f64) -> Result<EntityId, CommandError> {
    if !(reach_m.is_finite() && reach_m > 0.0) {
        return Err(bad(format!(
            "`reach_m` must be a number above 0, got {reach_m}; give the distance in metres \
             within which the plant stands"
        )));
    }
    let mut nearest: Option<(f64, &Entity)> = None;
    for entity in edit.world.entities() {
        if entity.plant().is_some_and(|plant| plant.felled.is_none())
            && trunk_of(entity, &edit.plant_species()).is_ok()
        {
            let [dx, dy, dz] = [
                entity.position[0] - at[0],
                entity.position[1] - at[1],
                entity.position[2] - at[2],
            ];
            let distance = (dx * dx + dy * dy + dz * dz).sqrt();
            if distance.is_finite() && nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, entity));
            }
        }
    }
    match nearest {
        Some((distance, entity)) if distance <= reach_m => Ok(entity.id),
        Some((distance, entity)) => Err(bad(format!(
            "`at`: no standing plant with a trunk within {reach_m} m of [{}, {}, {}]; the \
             nearest is {} (\"{}\"), {:.1} m away: give `reach_m` of at least that, or `plant`",
            at[0], at[1], at[2], entity.id, entity.name, distance
        ))),
        None => Err(bad(format!(
            "`at`: the world has no standing plant with a trunk to fell, so none is near [{}, \
             {}, {}]",
            at[0], at[1], at[2]
        ))),
    }
}

/// The character `who` names, for the event of what the command does; `None` when left out
/// (the game master does it). Refused, naming `who`, for an entity that is no character.
pub(crate) fn cutter(p: &Params<'_>, edit: &Edit<'_>) -> Result<Option<EntityId>, CommandError> {
    let Some(who) = p.entity_named("who", &edit.world)? else {
        return Ok(None);
    };
    match edit.world.entity(who) {
        Some(entity) if entity.character().is_some() => Ok(Some(who)),
        Some(entity) => Err(bad(format!(
            "`who`: entity {} ({}) is no character, so it cannot be the one that did it; name a \
             character, or leave `who` out for the game master",
            who.0,
            crate::spec::excerpt(&entity.name)
        ))),
        None => Err(bad(format!(
            "`who`: no entity {} in the world; name the character that does it, or leave `who` \
             out for the game master",
            who.0
        ))),
    }
}

fn fell_a_plant(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let plant = plant_to_fell(&p, edit)?;
    let who = cutter(&p, edit)?;
    let direction_deg = match p.f64("direction_deg")? {
        Some(direction_deg) => direction_deg,
        None => {
            edit.world
                .entity(plant)
                .ok_or_else(|| failed(format!("no entity {plant} in the world")))?
                .rotation_y_deg
        }
    };
    let species = edit.plant_species();
    let trunk = fell(&mut edit.world, plant, direction_deg, &species).map_err(why)?;
    let entity = edit
        .world
        .entity(trunk)
        .ok_or_else(|| failed(format!("the felling made no trunk for the plant {plant}")))?;
    let shape = entity.shape().ok_or_else(|| {
        failed(format!(
            "the trunk {trunk} of the plant {plant} has no shape"
        ))
    })?;
    let result = json!({
        "plant": plant.0,
        "trunk": trunk.0,
        "direction_deg": direction_deg,
        "trunk_length_m": shape.size[1],
        "trunk_radius_m": shape.size[0] / 2.0,
        "trunk_mass_kg": entity.body().map(|body| body.mass_kg),
        "stump_height_m": edit
            .world
            .entity(plant)
            .and_then(Entity::shape)
            .map_or(Value::Null, |stump| json!(stump.size[1])),
    });
    // While playing, the cut is said once the running world took it over: with the next
    // events, on this tick.
    edit.after(move |_, session| {
        if let Some(sim) = session.live_mut()
            && let Some(kind) = felled_event(sim.world(), plant, who)
        {
            sim.raise(kind);
        }
    });
    Ok(result)
}

fn break_an_entity(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p
        .entity_named("entity", &edit.world)?
        .ok_or_else(|| bad("missing `entity` (the id or name of the entity to break)"))?;
    let who = cutter(&p, edit)?;
    let broken = break_entity(&mut edit.world, id).map_err(why)?;
    // While playing, the pieces fly once the running world took them over, and the breaking
    // is said once: with the next events, on this tick.
    let thrown = broken.clone();
    edit.after(move |_, session| {
        if let Some(sim) = session.live_mut() {
            sim.throw_pieces(&thrown);
            sim.raise(thrown.event(who));
        }
    });
    Ok(json!({
        "entity": broken.entity.0,
        "name": broken.name,
        "volume_m3": broken.volume_m3,
        "pieces": broken
            .pieces
            .iter()
            .map(|piece| json!({
                "entity": piece.entity.0,
                "side_m": piece.side_m,
                "volume_m3": piece.volume_m3,
                "velocity_mps": piece.velocity_mps,
                "angular_velocity_dps": piece.angular_velocity_dps,
            }))
            .collect::<Vec<Value>>(),
    }))
}
