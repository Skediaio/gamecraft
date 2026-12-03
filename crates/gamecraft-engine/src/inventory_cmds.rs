//! Items and containers: `inventory.get`, `inventory.spawn`, `inventory.move` and
//! `inventory.remove` (`docs/design/inventory.md`).
//!
//! An item is an entity with an `item` component, usually spawned from a prefab; it is in the
//! world, or in a slot of a container, which lists it. These commands are the game master's
//! hand: they take no character, so reach and time do not apply, but the accept rules, the
//! capacities and the nesting limits still hold. They act on the running world while a
//! simulation runs and on the document otherwise, like every world command.

use crate::error::{CommandError, bad, failed};
use crate::params::{Params, component};
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::inventory::NESTING_MAX;
use gamecraft_world::{
    Component, Entity, EntityId, Inside, Lootable, MassNotes, Slot, Spawn, StowError, World,
    expand_pattern,
};
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: get_spec,
        handler: Handler::Query(get),
    },
    Registration {
        spec: spawn_spec,
        handler: Handler::World(spawn),
    },
    Registration {
        spec: move_spec,
        handler: Handler::World(move_item),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
];

/// The most prefabs or ammunition ids an error lists as candidates.
const LISTED: usize = 10;

/// The refusal of the world as the command's error: the reason first, no command id in front.
fn stow_error(e: StowError) -> CommandError {
    match e {
        StowError::Refused(r) => CommandError::Refused(r.message),
        StowError::Bad(m) => failed(m),
    }
}

/// `{container, slot, index}` for `inside`, the slot by its name.
pub(crate) fn inside_json(world: &World, inside: Inside) -> Value {
    let name = world
        .entity(inside.container)
        .and_then(Entity::container)
        .and_then(|c| c.slots.get(inside.slot))
        .map_or("", |s| s.name.as_str());
    json!({"container": inside.container.0, "slot": name, "index": inside.index})
}

fn warnings(notes: &MassNotes) -> Vec<String> {
    let mut out = Vec::new();
    for ammo in &notes.unknown_ammo {
        out.push(format!(
            "ammunition \"{ammo}\" is not in the ammunition catalog: its rounds count 0 kg"
        ));
    }
    for ammo in &notes.unweighed_ammo {
        out.push(format!(
            "ammunition \"{ammo}\" has no cartridge_mass_kg: its rounds count 0 kg"
        ));
    }
    out
}

fn rule_json(slot: &Slot) -> Value {
    json!({"all": slot.accepts.all, "any": slot.accepts.any, "none": slot.accepts.none})
}

/// One item as `inventory.get` lists it: its units, what it carries with its contents, its tags
/// and, for a magazine, its rounds in firing order; for a container item its own slots while
/// `depth` allows.
fn item_json(world: &World, id: EntityId, depth: usize, notes: &mut MassNotes) -> Value {
    let Some(e) = world.entity(id) else {
        return Value::Null;
    };
    let mut out = Map::new();
    out.insert("id".into(), json!(id.0));
    out.insert("prefab".into(), json!(e.prefab));
    out.insert("name".into(), json!(e.name));
    out.insert("count".into(), json!(e.item().map_or(1, |i| i.count)));
    out.insert("mass_kg".into(), json!(world.carried_mass_kg(id, notes)));
    out.insert(
        "tags".into(),
        json!(e.item().map(|i| i.tags.clone()).unwrap_or_default()),
    );
    if let Some(magazine) = e.magazine() {
        out.insert(
            "rounds".into(),
            serde_json::to_value(magazine.effective_rounds()).unwrap_or(Value::Null),
        );
        out.insert("round_top".into(), json!(magazine.round_top()));
        out.insert("capacity".into(), json!(magazine.capacity));
    }
    if depth > 1 && e.container().is_some() {
        out.insert("slots".into(), slots_json(world, e, depth - 1, notes));
    }
    Value::Object(out)
}

/// The slots of `holder` with what is in them.
fn slots_json(world: &World, holder: &Entity, depth: usize, notes: &mut MassNotes) -> Value {
    let Some(container) = holder.container() else {
        return json!([]);
    };
    let slots: Vec<Value> = container
        .slots
        .iter()
        .map(|slot| {
            let used = world.slot_use(slot, None, notes);
            let items: Vec<Value> = slot
                .items
                .iter()
                .map(|&id| item_json(world, id, depth, notes))
                .collect();
            let mut out = Map::new();
            out.insert("name".into(), json!(slot.name));
            out.insert("accepts".into(), rule_json(slot));
            out.insert("max_count".into(), json!(slot.max_count));
            out.insert("max_volume_l".into(), json!(slot.max_volume_l));
            out.insert("max_mass_kg".into(), json!(slot.max_mass_kg));
            out.insert("access_s".into(), json!(slot.access_s));
            out.insert("worn".into(), json!(slot.worn));
            out.insert("weapon_key".into(), json!(slot.weapon_key));
            out.insert("hidden".into(), json!(slot.hidden));
            out.insert(
                "used".into(),
                json!({"count": used.count, "volume_l": used.volume_l, "mass_kg": used.mass_kg}),
            );
            out.insert("items".into(), Value::Array(items));
            Value::Object(out)
        })
        .collect();
    Value::Array(slots)
}

/// The inventory of entity `id` as `inventory.get` answers it, `depth` levels of containers
/// deep; an error for an entity without a `container`.
pub(crate) fn inventory_json(
    world: &World,
    id: EntityId,
    depth: usize,
) -> Result<Value, CommandError> {
    let holder = world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    let Some(container) = holder.container() else {
        return Err(failed(format!(
            "entity {id} ({}) has no `container` component, so it has no inventory; add one \
             with entity.set_component",
            if holder.name.is_empty() {
                "unnamed"
            } else {
                holder.name.as_str()
            }
        )));
    };
    let mut notes = MassNotes::default();
    let slots = slots_json(world, holder, depth, &mut notes);
    let lootable = container
        .lootable
        .unwrap_or(if holder.character().is_some() {
            Lootable::Down
        } else {
            Lootable::Never
        });
    let mass = world.carried_mass_kg(id, &mut notes);
    Ok(json!({
        "entity": id.0,
        "mass_kg": mass,
        "slots": slots,
        "lootable": lootable,
        "warnings": warnings(&notes),
    }))
}

/// A `{container, slot}` object of a parameter: the container as an id or a name, and the
/// slot's name. Anything else in it is refused, naming the parameter.
fn slot_ref(p: &Params<'_>, name: &str, world: &World) -> Result<(EntityId, String), CommandError> {
    let Some(value) = p.value(name) else {
        return Err(bad(format!(
            "missing `{name}`: {{\"container\": id or name, \"slot\": name}}"
        )));
    };
    let Some(object) = value.as_object() else {
        return Err(bad(format!(
            "`{name}` must be an object {{\"container\": id or name, \"slot\": name}}, got {}",
            crate::spec::kind_of(value)
        )));
    };
    if let Some(key) = object
        .keys()
        .find(|k| !matches!(k.as_str(), "container" | "slot"))
    {
        return Err(bad(format!(
            "`{name}` has no key {:?}; it is {{\"container\": id or name, \"slot\": name}}",
            crate::spec::excerpt(key)
        )));
    }
    let inner = Params::new(Some(object));
    let container = inner
        .entity("container", world)
        .map_err(|e| match e {
            CommandError::Failed(m) => failed(format!("`{name}.container`: {m}")),
            CommandError::BadParams(m) => bad(format!("`{name}`: {m}")),
            other => other,
        })?
        .ok_or_else(|| bad(format!("`{name}` needs a `container` (id or name)")))?;
    let slot = inner
        .str("slot")
        .map_err(|e| bad(format!("`{name}`: {}", e.message())))?
        .ok_or_else(|| {
            bad(format!(
                "`{name}` needs a `slot` (a slot name of the container)"
            ))
        })?;
    Ok((container, slot.to_owned()))
}

// ----------------------------------------------------------------------------------- get

fn get_spec() -> CommandSpec {
    spec(
        "inventory.get",
        "Get Inventory",
        "What a container holds: for each slot its accept rule, its limits, what it holds now \
         and the items in it with their units, their carried mass (contents included, summed in \
         slot order and then by index), their tags and, for a magazine, its rounds in firing \
         order. An item that is a container lists its own slots while `depth` allows. \
         `mass_kg` is everything the entity carries; a character or a crate has no mass of its \
         own, an item has its `mass_kg` per unit. `warnings` names ammunition whose rounds count \
         0 kg because the catalog does not have it or its card has no `cartridge_mass_kg`, \
         once per round type. The view of a character (what it may see and reach) comes with \
         the transfer commands of a later slice.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity with a `container`: its id as a number, or its name as a string.",
            )
            .required(),
            param(
                "depth",
                T::Integer,
                "How many levels of containers to list, 1 to 4: 1 lists this entity's slots \
                 only, 2 also the slots of the container items in them.",
            )
            .default(json!(4)),
        ],
        "{entity, mass_kg, slots: [{name, accepts: {all, any, none}, max_count, max_volume_l, \
         max_mass_kg, access_s, worn, weapon_key, hidden, used: {count, volume_l, mass_kg}, \
         items: [{id, prefab, name, count, mass_kg, tags, rounds? (a magazine's, firing order: \
         [{ammo, n}]), round_top?, capacity?, slots? (a container item's)}]}], lootable, \
         warnings: [sentences]}",
        json!({"entity": "Locker"}),
    )
    .query()
}

fn get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let id = p.required_entity("entity", world)?;
    let depth = p.u64("depth")?.unwrap_or(NESTING_MAX as u64);
    if !(1..=NESTING_MAX as u64).contains(&depth) {
        return Err(bad(format!(
            "`depth` is {depth}; it must be from 1 to {NESTING_MAX}"
        )));
    }
    inventory_json(world, id, usize::try_from(depth).unwrap_or(NESTING_MAX))
}

// --------------------------------------------------------------------------------- spawn

fn spawn_spec() -> CommandSpec {
    spec(
        "inventory.spawn",
        "Spawn Item",
        "Spawns an item from a prefab with an `item` component, straight into a slot of a \
         container (`into`) or onto the ground (`at`), as the game master's hand: no reach and \
         no time, but the slot's accept rule, its capacity and the nesting limits hold, and a \
         refusal places nothing. `count` is the units of a stack (it needs a `stack_max` of at \
         least that). A magazine whose prefab has a `pattern` and no `rounds` is filled from the \
         pattern, repeated to its capacity, and the instance keeps the rounds it was spawned \
         with. `overrides` replace components of the prefab as in prefab.spawn. An item \
         prefab has no children. Works on a running world too.",
        vec![
            param(
                "prefab",
                T::String,
                "The id of a prefab with an `item` component.",
            )
            .required(),
            param(
                "into",
                T::Object,
                "The slot to put it in: {\"container\": id or name, \"slot\": name}. Give this \
                 or `at`, not both.",
            ),
            param(
                "at",
                T::Point2,
                "Puts it on the ground at [x, z]; an error where there is no ground. Give this \
                 or `into`, not both.",
            )
            .unit("m"),
            param(
                "count",
                T::Integer,
                "Units, 1 to the item's `stack_max`: the instance's `count`.",
            )
            .default(json!(1)),
            param(
                "overrides",
                T::Array,
                "Components that replace the prefab's of the same type (or add a type it \
                 lacks), at most one of each type, as in the file format.",
            )
            .default(json!([])),
        ],
        "{id, inside: null | {container, slot, index}, position}",
        json!({"prefab": "mag_a_30", "into": {"container": "Locker", "slot": "box"}}),
    )
}

/// The components of the list parameter `name` (`overrides[2]` in errors); none when left out.
fn components(p: &Params<'_>, name: &str) -> Result<Vec<Component>, CommandError> {
    let Some(list) = p.value(name).and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    list.iter()
        .enumerate()
        .map(|(i, v)| component(v, &format!("{name}[{i}]")))
        .collect()
}

/// The prefab ids a world has, the first few, for a sentence.
fn prefab_names(world: &World) -> String {
    let names: Vec<&str> = world
        .prefabs
        .iter()
        .take(LISTED)
        .map(|p| p.id.as_str())
        .collect();
    if names.is_empty() {
        "the world has no prefabs".to_owned()
    } else {
        format!("the world's prefabs are {}", names.join(", "))
    }
}

fn spawn(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p
        .str("prefab")?
        .ok_or_else(|| bad("missing `prefab` (a prefab id)"))?;
    let prefab = edit
        .world
        .prefab(id)
        .ok_or_else(|| {
            failed(format!(
                "no prefab has the id {id:?}; {}",
                prefab_names(&edit.world)
            ))
        })?
        .clone();
    let into = match p.has("into") {
        true => Some(slot_ref(&p, "into", &edit.world)?),
        false => None,
    };
    let at = p.point2("at")?;
    let position = match (&into, at) {
        (Some(_), Some(_)) => {
            return Err(bad(
                "give `into` (a slot) or `at` (a place on the ground), not both",
            ));
        }
        (None, None) => {
            return Err(bad(
                "missing `into` ({\"container\", \"slot\"}) or `at` ([x, z] on the ground); give one",
            ));
        }
        (Some(_), None) => [0.0; 3],
        (None, Some([x, z])) => [x, edit.ground(x, z)?, z],
    };
    if !prefab.children.is_empty() {
        return Err(failed(format!(
            "prefab \"{id}\" places {} children; an item prefab has none: an item is one \
             entity",
            prefab.children.len()
        )));
    }
    let mut overrides = components(&p, "overrides")?;
    let effective = prefab.effective(&overrides);
    let Some(mut item) = effective.iter().find_map(|c| match c {
        Component::Item(i) => Some(i.clone()),
        _ => None,
    }) else {
        return Err(failed(format!(
            "prefab \"{id}\" has no `item` component, so it is no item; an item definition is a \
             prefab with one (component.list describes it)"
        )));
    };
    let count = p.u64("count")?.unwrap_or(1);
    let Some(count) = u32::try_from(count)
        .ok()
        .filter(|c| (1..=item.stack_max).contains(c))
    else {
        return Err(bad(format!(
            "`count` is {count}; it must be from 1 to {}, the `stack_max` of prefab \"{id}\"",
            item.stack_max
        )));
    };
    let put = |c: Component, overrides: &mut Vec<Component>| match overrides
        .iter_mut()
        .find(|o| o.kind() == c.kind())
    {
        Some(slot) => *slot = c,
        None => overrides.push(c),
    };
    if count != item.count {
        item.count = count;
        put(Component::Item(item), &mut overrides);
    }
    if let Some(mut magazine) = effective.iter().find_map(|c| match c {
        Component::Magazine(m) => Some(m.clone()),
        _ => None,
    }) {
        if magazine.rounds.is_none()
            && let Some(pattern) = &magazine.pattern
        {
            magazine.rounds = Some(expand_pattern(pattern, magazine.capacity));
            put(Component::Magazine(magazine.clone()), &mut overrides);
        }
        check_ammo(&edit.world, &magazine)?;
    }
    let spawned = edit
        .world
        .spawn_prefab(
            id,
            Spawn {
                position,
                overrides,
                ..Spawn::default()
            },
        )
        .map_err(failed)?;
    let inside = match into {
        Some((container, slot)) => {
            let inside = edit
                .world
                .stow(spawned.id, container, &slot)
                .map_err(stow_error)?;
            inside_json(&edit.world, inside)
        }
        None => Value::Null,
    };
    Ok(json!({"id": spawned.id.0, "inside": inside, "position": position}))
}

/// The ammunition a magazine names is in the catalog when the world has one.
fn check_ammo(world: &World, magazine: &gamecraft_world::Magazine) -> Result<(), CommandError> {
    if world.ammo_catalog().is_empty() {
        return Ok(());
    }
    let named = magazine
        .rounds
        .iter()
        .chain(&magazine.pattern)
        .flatten()
        .map(|run| run.ammo.as_str());
    for ammo in named {
        if world.ammo(ammo).is_none() {
            let known: Vec<&str> = world
                .ammo_catalog()
                .keys()
                .take(LISTED)
                .map(String::as_str)
                .collect();
            return Err(failed(format!(
                "the magazine names ammunition {ammo:?}, which is not in the ammunition \
                 catalog; the catalog has {}",
                known.join(", ")
            )));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------- move

fn move_spec() -> CommandSpec {
    spec(
        "inventory.move",
        "Move Item",
        "Moves an item into a slot of a container, own or another's, from wherever it is (a \
         slot, or the ground), as the game master's hand: no reach and no time, but the accept \
         rule, the capacity in count, volume and mass, and the nesting limits hold. A refusal \
         is an error whose first word is the reason (`not_accepted`, `full_count`, \
         `full_volume`, `full_mass`, `cycle`, `too_deep`), then the item, the slot and the \
         rule, and nothing moves. `count` splits that many units off a stack into a new item. \
         Works on a running world too. A move by a character (`who`: reach, time, a queue) \
         comes with a later slice and is refused as unsupported now.",
        vec![
            param(
                "who",
                T::Entity,
                "Not supported yet: a move by a character takes reach and time. Leave it out.",
            ),
            param(
                "item",
                T::Entity,
                "The item: its id as a number, or its name.",
            )
            .required(),
            param(
                "to",
                T::Object,
                "The slot to move it to: {\"container\": id or name, \"slot\": name}.",
            )
            .required(),
            param(
                "count",
                T::Integer,
                "Units of a stack to move (a new item holds them); left out, the whole item \
                 moves.",
            ),
        ],
        "{item (the id that moved: a new one for a split), from: null | {container, slot, \
         index}, to: {container, slot, index}, done_at_s (the time of the running world, 0 \
         otherwise)}",
        json!({"item": "Spare Magazine", "to": {"container": "Locker", "slot": "box"}}),
    )
}

fn move_item(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    if p.has("who") {
        return Err(failed(
            "`who` is not supported yet: a move by a character, with reach, time and a queue, \
             comes with a later slice; leave `who` out to move as the game master",
        ));
    }
    let item = p.required_entity("item", &edit.world)?;
    let (container, slot) = slot_ref(&p, "to", &edit.world)?;
    let units = edit
        .world
        .entity(item)
        .and_then(Entity::item)
        .map(|i| i.count)
        .ok_or_else(|| {
            failed(format!(
                "entity {item} has no `item` component, so it cannot be moved into a slot"
            ))
        })?;
    let from = edit.world.inside(item).map(|i| inside_json(&edit.world, i));
    let (moved, inside) =
        match p.u64("count")? {
            None => (
                item,
                edit.world
                    .stow(item, container, &slot)
                    .map_err(stow_error)?,
            ),
            Some(n) if n == u64::from(units) => (
                item,
                edit.world
                    .stow(item, container, &slot)
                    .map_err(stow_error)?,
            ),
            Some(n) => {
                let n = u32::try_from(n).ok().filter(|n| (1..units).contains(n)).ok_or_else(|| {
                bad(format!(
                    "`count` is {n}; item {item} is a stack of {units}: it must be from 1 to \
                     {units}"
                ))
            })?;
                edit.world
                    .split_stack(item, n, container, &slot)
                    .map_err(stow_error)?
            }
        };
    let to = inside_json(&edit.world, inside);
    edit.after(|result, session| {
        let now = session.live().map_or(0.0, |sim| sim.time_s());
        if let Value::Object(fields) = result {
            fields.insert("done_at_s".into(), json!(now));
        }
    });
    Ok(json!({"item": moved.0, "from": from, "to": to, "done_at_s": 0.0}))
}

// -------------------------------------------------------------------------------- remove

fn remove_spec() -> CommandSpec {
    spec(
        "inventory.remove",
        "Remove Item",
        "Removes an item and everything inside it from the world, as the game master's hand: it \
         leaves the slot it was in, and what its own slots hold goes with it. Refused for an \
         entity that is no item (entity.remove removes those). Works on a running world too.",
        vec![
            param(
                "item",
                T::Entity,
                "The item: its id as a number, or its name.",
            )
            .required(),
        ],
        "null",
        json!({"item": "Spare Magazine"}),
    )
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let item = p.required_entity("item", &edit.world)?;
    if edit.world.entity(item).and_then(Entity::item).is_none() {
        return Err(failed(format!(
            "entity {item} has no `item` component, so inventory.remove does not remove it; \
             entity.remove removes any entity"
        )));
    }
    edit.world.remove_entity(item);
    Ok(Value::Null)
}
