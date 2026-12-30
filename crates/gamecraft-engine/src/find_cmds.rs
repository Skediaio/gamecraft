//! Looking up entities: `entity.get` and `entity.find`.

use crate::attachment_cmds::FACTORS_FIELD_DOC;
use crate::combat_cmds::{BEHAVIOUR_DOC, behaviour_json, health_json, magazine_json};
use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::parts_cmds::{LOOSE_DOC, PARTS_DOC};
use crate::play_cmds::{DIVING_DOC, grace_ticks};
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::gear::{self, Item, Resolved};
use gamecraft_world::{Component, Entity};
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: get_spec,
        handler: Handler::Query(get),
    },
    Registration {
        spec: find_spec,
        handler: Handler::Query(find),
    },
];

/// Most entities one `entity.find` lists.
const MAX_FIND_LIMIT: u64 = 1000;
/// Entities `entity.find` lists when `limit` is left out.
const DEFAULT_FIND_LIMIT: u64 = 50;

fn get_spec() -> CommandSpec {
    spec(
        "entity.get",
        "Get Entity",
        "Everything about one entity of the current world (the running world while playing): \
         its placement, its layer, its prefab and overrides, its parent and children, its effective \
         components, the ground beneath it, its health, what the mounts of a weapon leave of it \
         when one declares a factor, and while playing a \
         character's body and stored input, the seat it sits in (with whether it lets the one in \
         it use its own weapon, and since 2026-12-09 where the one in it has its eyes), its behaviour's state, its launcher's magazine, held parts and the loose parts in the world, the wear of the plates it wears that took something, the treatment applied to it and the one it applies itself, each with its phase and the time left, and while something the navigation mesh does not know holds a character back, since when and by what. A model that wears gear says how its worn list comes out: per item its layer and the regions it hides, and what a layer over it hides of it.",
        vec![
            param(
                "id",
                T::Entity,
                "The entity: its id as a number, or its name as a string (any case).",
            )
            .required(),
        ],
        &format!(
            "{{id, name, position, rotation_y_deg, pitch_deg, roll_deg, scale, prefab: id | null, \
             overrides: [...] \
             (its components that differ from its prefab's), removed_components?: [type, ...] \
             (since 2026-12-26: the component types entity.remove_component took off an \
             instance, kept in the file so that a later change of the prefab does not bring \
             them back; only where there is one), parent: id | null, prefab_child: \
             index | null (which child of its parent's prefab it is; such a child is derived \
             data, the file keeps only its changes), children: [ids], layer: name | null (null: the world's default layer), components: [...] (the effective ones), ground_height_m: \
             number | null (null without ground beneath), height_above_ground_m: number | null, \
             body: null | {{velocity, grounded, off_ground_ticks?: number, {DIVING_DOC}}} (a \
             character while playing; `off_ground_ticks` only while its jump has a grace after \
             an edge), input: null | \
             {{forward, right, yaw_deg, pitch_deg, run, jump, interact, fire}} (the input \
             stored for a character while playing), seated?: {{vehicle, seat, role, weapons, eye_m}} \
             (a character seated in a vehicle while playing: the seat, whether it lets the \
             one in it use its own weapon, false since 2026-12-09 only where a pack says so, \
             and `eye_m` [x, y, z], where the one in it has its eyes as the simulation has \
             them (`Sim::eye`: over a `cushion`, at a seat's `eye`, else a standing body's over \
             the seat; since 2026-12-09); design/physics.md, *Seats*), health: null | {{max, current, armor, \
             down}}, behaviour: null | {BEHAVIOUR_DOC} (while playing), magazine: null | \
             {{left, shots, ready_in_s, reloading}} (a launcher while playing), parts: null | \
             {{{PARTS_DOC}}} (a launcher's held parts while it declares them), loose: \
             [{LOOSE_DOC}] (the spent cases and magazines in the world, while playing), \
             plates?: [{}] (the plates it wears whose material wears and that took something: \
             design/ballistics.md, *Plates wear*), \"nav.held\"?: {{since_s, by, at, tries, \
             blocker_on_its_way}} (a character that walks the navigation mesh while something \
             it does not know holds it back: `by` is {{id, name}} or \"unknown\"; \
             design/navigation.md, *Held back by what the mesh does not know*), \
             treating?: {{treater, zone, kind, started_tick, out_at_tick, done_at_tick, progress, \
             left_s, phase, remove?}}, applying?: {{target, zone, kind, started_tick, out_at_tick, \
             done_at_tick, progress, left_s, phase, remove?}} (a character while playing: the \
             treatment applied to it and the one it applies itself, only while there is one, as \
             `sim.state` lists them; `phase` is \"access\" while the treater gets the item out of \
             its slot, until the tick `out_at_tick`, and \"application\" from that tick; `left_s` the \
             seconds until it is done; design/ballistics.md, *Treatment and healing*), \
             collider_parts: number | null (a model with the `decomposed` collider while the \
             simulation made its parts: how many convex parts its collider is made of; null \
             for any other model, and for one whose parts are not made: it collides as its \
             box, and `sim.state`'s `problems` say why), \
             {FACTORS_FIELD_DOC} (a weapon's own: what the mounts on its model declare, \
             combined, whichever hands hold it; of a character, only while playing: those of the \
             weapon it acts with), inside: null | {{container, slot, index}} \
             (where it is when it sits in a slot of a container: derived from the container, \
             and then it has no place in the world), inventory?: {{...}} (an entity with a \
             `container`: what `inventory.get` answers with `depth` 1), gear?: {{...}} (a \
             model with `wears`: how its worn list comes out, as {GEAR_DOC} says)}}",
            crate::plate_cmds::PLATE_DOC
        ),
        json!({"id": "Scout"}),
    )
    .query()
}

/// What `entity.get` says of a model's worn list (`design/characters.md`, *Gear on the
/// wearer* and *Layers hide what they cover*): nothing hidden of what the picture leaves out.
const GEAR_DOC: &str = "{items: [{id, mesh, slot, layer, mount, worn: true, hides: [region], \
 hidden: [region], hidden_by: [id]}], hides: [region], problems: [sentence]}; the items worn \
 after the rules, the lowest layer first (a layer the item does not set is its slot's usual \
 one); `mesh` is what is drawn (a variant a higher layer asked for); `hides` the body regions \
 it covers, of the body and of every lower layer; `hidden` the regions of it that items of a \
 higher layer cover, whose triangles are not drawn, and `hidden_by` those items; `hides` at \
 the top the union, what the body is not drawn in; `problems` why an item of the list is not \
 worn (a slot that holds another, a variant that is not there)";

/// Puts `gear` in the answer for an entity whose model wears something: the worn list after
/// the rules ([`gear::resolve`]), each item with its layer, the regions it hides and the
/// regions of it a higher layer hides, with by which items.
pub(crate) fn put_gear(fields: &mut Map<String, Value>, entity: &Entity) {
    let Some(model) = entity.model().filter(|m| !m.wears.is_empty()) else {
        return;
    };
    let resolved: Resolved<'_> = gear::resolve(&model.wears);
    let items: Vec<Value> = resolved
        .items
        .iter()
        .map(|item| {
            let by: Vec<&str> = resolved
                .items
                .iter()
                .filter(|above| hides_of(above, item))
                .map(|above| above.worn.name())
                .collect();
            json!({
                "id": item.worn.name(),
                "mesh": item.mesh,
                "slot": item.worn.slot,
                "layer": item.layer,
                "mount": item.worn.mount,
                "worn": true,
                "hides": item.worn.hides,
                "hidden": item.hidden.names().collect::<Vec<_>>(),
                "hidden_by": by,
            })
        })
        .collect();
    fields.insert(
        "gear".into(),
        json!({
            "items": items,
            "hides": resolved.regions.names().collect::<Vec<_>>(),
            "problems": resolved.problems,
        }),
    );
}

/// Whether the item `above`, worn over `item`, covers a region of it: it is at a higher
/// layer and one of the regions it hides is one `item` leaves out.
fn hides_of(above: &Item<'_>, item: &Item<'_>) -> bool {
    above.layer > item.layer && above.regions.intersects(item.hidden)
}

/// The `seated` block of `entity.get` with where the eyes of the one seated are, `eye_m`:
/// as the simulation has them ([`gamecraft_sim::Sim::eye`]: over a `cushion`, at a seat's
/// `eye`, else a standing body's over the seat; since 2026-12-09).
fn with_eye(mut seated: Value, eye: Option<[f64; 3]>) -> Value {
    if let (Some(eye), Some(object)) = (eye, seated.as_object_mut()) {
        object.insert("eye_m".to_owned(), json!(eye));
    }
    seated
}

fn get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let id = p.required_entity("id", world)?;
    let entity = world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    let [x, y, z] = entity.position;
    let ground = session.current_heights().and_then(|f| f.height_at(x, z));
    let mut body = session.live().and_then(|sim| sim.body(id)).map(|b| {
        let mut body = json!({"velocity": b.velocity, "grounded": b.grounded});
        // Only a character whose jump has a grace after an edge lists how long its feet
        // have been off it: every other report reads as it did before the grace existed.
        if let (Some(ticks), Value::Object(fields)) =
            (grace_ticks(entity, b.off_ground_ticks), &mut body)
        {
            fields.insert("off_ground_ticks".to_owned(), json!(ticks));
        }
        body
    });
    // What a diver keeps, only while it keeps a breath (`design/water.md`, *Diving and breath*).
    if let (Some(sim), Some(Value::Object(fields))) = (session.live(), body.as_mut()) {
        crate::play_cmds::put_diving(fields, sim, id);
    }
    let input = match session.live().and_then(|sim| sim.input(id)) {
        Some(i) => serde_json::to_value(i).map_err(failed)?,
        None => Value::Null,
    };
    let mut answer = json!({
        "id": id.0,
        "name": entity.name,
        "position": entity.position,
        "rotation_y_deg": entity.rotation_y_deg,
        "pitch_deg": entity.pitch_deg,
        "roll_deg": entity.roll_deg,
        "scale": entity.scale,
        "prefab": entity.prefab,
        "overrides": serde_json::to_value(world.overrides_of(id)).map_err(failed)?,
        "parent": entity.parent.map(|p| p.0),
        "prefab_child": entity.prefab_child,
        "layer": entity.layer,
        "children": world.children(id).iter().map(|c| c.0).collect::<Vec<_>>(),
        "components": serde_json::to_value(&entity.components).map_err(failed)?,
        "ground_height_m": ground,
        "height_above_ground_m": ground.map(|g| y - g),
        "body": body,
        "input": input,
        "health": health_json(entity),
        "behaviour": session.live().map_or(Value::Null, |sim| behaviour_json(sim, id)),
        "magazine": session.live().map_or(Value::Null, |sim| magazine_json(sim, id)),
        "inside": world
            .inside(id)
            .map_or(Value::Null, |inside| crate::inventory_cmds::inside_json(world, inside)),
        "moving": world.is_moving(id),
        // How many convex parts the model's `decomposed` collider is made of, while playing.
        "collider_parts": session
            .live()
            .and_then(|sim| crate::body_cmds::collider_parts(sim.world(), entity))
            .map_or(Value::Null, |parts| json!(parts)),
    });
    // What an instance lacks of its prefab (since 2026-12-26): shown where there is some, so
    // that an entity without reads as it did.
    let removed = world.removed_components_of(id);
    if !removed.is_empty()
        && let Some(object) = answer.as_object_mut()
    {
        object.insert("removed_components".to_owned(), json!(removed));
    }
    // Every character reports what it carries and what that does to it.
    if let Some(load) = world.load_report(id)
        && let Value::Object(fields) = &mut answer
    {
        fields.insert("load".into(), serde_json::to_value(load).map_err(failed)?);
    }
    // Only a weapon whose mounts declare a factor says what they leave of it.
    if let Some(factors) = crate::attachment_cmds::factors_of(session, id, entity)
        && let Value::Object(fields) = &mut answer
    {
        fields.insert("attachment_factors".into(), factors);
    }
    // Only a launcher with held parts lists their state.
    // Where a kept world has the character sit (`character.seated`, which sim.stop with
    // `keep` writes; since 2026-12-20), while nothing plays: while the world plays the
    // simulation's `seated` below says where it sits, and the running document has none of it.
    if session.live().is_none()
        && let Some(seated) = entity.character().and_then(|c| c.seated.as_ref())
        && let Value::Object(fields) = &mut answer
    {
        fields.insert(
            "seated".to_owned(),
            json!({"vehicle": seated.vehicle.0, "seat": seated.seat}),
        );
    }
    if let Some(sim) = session.live()
        && let Value::Object(fields) = &mut answer
    {
        crate::parts_cmds::put_parts(fields, sim, id);
        // Only while a plate that wears took something: a fresh one lists none.
        crate::plate_cmds::put_plates(fields, sim, id);
        // Only while it holds a body in its hands: which, and how it carries it
        // (`design/characters.md`, *Carrying a body*).
        crate::throw_cmds::put_held(fields, sim, id);
        // Only while it drags a body that is down, or is dragged: which and by whom
        // (`design/physics.md`, *Dragging a body*).
        crate::drag_cmds::put_dragging(fields, sim, id);
        // Only while it sits in a seat: which, whether the seat lets it use its own weapon,
        // and where its eyes are (`design/physics.md`, *Seats*).
        if let Some(seated) = crate::seat_cmds::seated_json(sim, id) {
            fields.insert("seated".to_owned(), with_eye(seated, sim.eye(id)));
        }
        // Only while its body fell (`design/death.md`): the fall, where it is and how it lies.
        if let Some(fallen) = crate::collapse_cmds::fallen_of(sim, id) {
            fields.insert("fallen".to_owned(), fallen);
        }
        // Only while something the navigation mesh does not know holds the character back:
        // since when, by what and where (`design/navigation.md`, *Held back by what the mesh
        // does not know*).
        for (key, value) in crate::held::held_fields(sim, id).into_iter().flatten() {
            fields.insert(key.to_owned(), value);
        }
        // Only while it treats or is treated: the application, which part is on and the time
        // left (`design/ballistics.md`, *Treatment and healing*).
        if let Some(treating) = sim.treating(id) {
            fields.insert(
                "treating".to_owned(),
                crate::play_cmds::treating_json(&treating, sim.tick(), false),
            );
        }
        if let Some(applying) = sim.applying(id) {
            fields.insert(
                "applying".to_owned(),
                crate::play_cmds::treating_json(&applying, sim.tick(), true),
            );
        }
    }
    if entity.container().is_some()
        && let Value::Object(fields) = &mut answer
    {
        fields.insert(
            "inventory".into(),
            crate::inventory_cmds::inventory_json(world, id, 1)?,
        );
    }
    // A model that wears gear says how the list comes out: the layers and the regions.
    if let Value::Object(fields) = &mut answer {
        put_gear(fields, entity);
    }
    Ok(answer)
}

fn find_spec() -> CommandSpec {
    spec(
        "entity.find",
        "Find Entities",
        "Lists the entities of the current world that match every filter given: part of the \
         name, a component type, a tag, and nearness to a point on the ground plane. Sorted by \
         distance then id with `near`, by id otherwise; `total` counts all matches, also those \
         beyond `limit`.",
        vec![
            param(
                "name",
                T::String,
                "Part of the name, in any case (`oak` finds `Old Oak 3`).",
            ),
            param(
                "component",
                T::String,
                "Only entities with a component of this type.",
            )
            .allowed(&Component::KINDS),
            param(
                "tag",
                T::String,
                "Only entities whose `tags` component holds this tag, matched exactly.",
            ),
            param(
                "in",
                T::Entity,
                "Only the items in a slot of this container (its id or name), any slot. Not \
                 with `near`: an item in a slot has no place.",
            ),
            param(
                "near",
                T::Point2,
                "Measure the horizontal distance from this point [x, z] and sort by it. An \
                 item in a slot of a container has no place and is not found.",
            )
            .unit("m"),
            param(
                "radius_m",
                T::Number,
                "Only entities at most this far from `near` (needs `near`), 0 or more.",
            )
            .unit("m"),
            param("limit", T::Integer, "Most entities listed, 1 to 1000.").default(json!(50)),
        ],
        "{total, entities: [{id, name, position, components: [types], distance_m (with \
         near)}]}",
        json!({"component": "plant", "near": [0, 0], "radius_m": 30}),
    )
    .query()
}

fn find(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p.str("name")?.map(str::to_lowercase);
    let component = p.str("component")?;
    let tag = p.str("tag")?;
    let near = p.point2("near")?;
    let radius = p.f64("radius_m")?;
    let inside = p.entity_named("in", session.current_world())?;
    if inside.is_some() && near.is_some() {
        return Err(bad(
            "`in` does not go with `near`: an item in a slot of a container has no place in \
             the world to measure from",
        ));
    }
    let held: Option<Vec<gamecraft_world::EntityId>> = inside
        .map(|id| {
            session
                .current_world()
                .entity(id)
                .and_then(Entity::container)
                .map(|c| c.items().collect())
                .ok_or_else(|| {
                    bad(format!(
                        "`in`: entity {id} has no `container` component, so it holds nothing"
                    ))
                })
        })
        .transpose()?;
    if radius.is_some() && near.is_none() {
        return Err(bad(
            "`radius_m` needs `near` [x, z], the point the radius is measured from",
        ));
    }
    if let Some(r) = radius
        && r < 0.0
    {
        return Err(bad(format!("`radius_m` is {r}; it must be 0 or more")));
    }
    let limit = p.u64("limit")?.unwrap_or(DEFAULT_FIND_LIMIT);
    if !(1..=MAX_FIND_LIMIT).contains(&limit) {
        return Err(bad(format!(
            "`limit` is {limit}; it must be from 1 to {MAX_FIND_LIMIT}"
        )));
    }
    let distance = |e: &Entity| {
        near.map(|[nx, nz]| {
            let [x, _, z] = e.position;
            let (dx, dz) = (x - nx, z - nz);
            (dx * dx + dz * dz).sqrt()
        })
    };
    let world = session.current_world();
    let mut matches: Vec<(Option<f64>, &Entity)> = world
        .entities()
        // An item in a slot has no place, so no spatial query finds it.
        .filter(|e| near.is_none() || !world.is_stowed(e.id))
        .filter(|e| held.as_ref().is_none_or(|ids| ids.contains(&e.id)))
        .filter(|e| {
            name.as_ref()
                .is_none_or(|n| e.name.to_lowercase().contains(n.as_str()))
        })
        .filter(|e| component.is_none_or(|k| e.components.iter().any(|c| c.kind() == k)))
        .filter(|e| tag.is_none_or(|t| e.has_tag(t)))
        .map(|e| (distance(e), e))
        .filter(|(d, _)| match (d, radius) {
            (Some(d), Some(r)) => *d <= r,
            _ => true,
        })
        .collect();
    if near.is_some() {
        matches.sort_by(|(da, a), (db, b)| {
            da.unwrap_or(f64::INFINITY)
                .total_cmp(&db.unwrap_or(f64::INFINITY))
                .then(a.id.cmp(&b.id))
        });
    }
    let total = matches.len();
    let take = usize::try_from(limit).unwrap_or(usize::MAX);
    let entities: Vec<Value> = matches
        .into_iter()
        .take(take)
        .map(|(d, e)| {
            let mut v = Map::new();
            v.insert("id".into(), json!(e.id.0));
            v.insert("name".into(), json!(e.name));
            v.insert("position".into(), json!(e.position));
            let kinds: Vec<&str> = e.components.iter().map(Component::kind).collect();
            v.insert("components".into(), json!(kinds));
            if let Some(d) = d {
                v.insert("distance_m".into(), json!(d));
            }
            Value::Object(v)
        })
        .collect();
    Ok(json!({"total": total, "entities": entities}))
}
