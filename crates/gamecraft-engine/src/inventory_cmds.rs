//! Items and containers: `inventory.get`, `inventory.spawn`, `inventory.move`,
//! `inventory.pickup`, `inventory.drop`, `inventory.throw`, `inventory.find` and
//! `inventory.remove` (`docs/design/inventory.md`).
//!
//! An item is an entity with an `item` component, usually spawned from a prefab; it is in the
//! world, or in a slot of a container, which lists it. Without `who` these commands are the
//! game master's hand: no character, so reach and time do not apply, but the accept rules, the
//! capacities and the nesting limits still hold. With `who` (a character) a move is the game's:
//! checked for reach and state, it takes the access times of its slots, waits in the
//! character's queue while the simulation runs and lands at a tick boundary
//! (`gamecraft_sim`'s transfers); on a document that is not playing no time passes and it
//! lands at once. They act on the running world while a simulation runs and on the document
//! otherwise, like every world command.

use crate::error::{CommandError, bad, failed};
use crate::params::{Params, component};
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_math::yaw_forward;
use gamecraft_sim::DT;
use gamecraft_world::inventory::NESTING_MAX;
use gamecraft_world::{
    Component, Entity, EntityId, Inside, ItemThrow, Lootable, MassNotes, Slot, Spawn, StowError,
    TransferKind, TransferRequest, World, expand_pattern,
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
    Registration {
        spec: pickup_spec,
        handler: Handler::World(pickup),
    },
    Registration {
        spec: drop_spec,
        handler: Handler::World(drop_item),
    },
    Registration {
        spec: throw_spec,
        handler: Handler::World(throw_item),
    },
    Registration {
        spec: find_spec,
        handler: Handler::Query(find),
    },
];

/// How far in front of a character a dropped item lands when no place is given, metres.
const DROP_AHEAD_M: f64 = 0.8;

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

/// The answer of a transfer with `copied: true` when the item comes out of a container with
/// endless stock (`design/inventory.md`, *Endless stock*): a copy of it lands and the item
/// stays. Left out otherwise, so the answer of a move out of limited stock is as it was.
fn with_copied(mut value: Value, copied: bool) -> Value {
    if copied && let Value::Object(fields) = &mut value {
        fields.insert("copied".to_owned(), json!(true));
    }
    value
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
    if let Some(container) = e.container() {
        out.insert("stock".into(), json!(container.stock));
        if depth > 1 {
            out.insert("slots".into(), slots_json(world, e, depth - 1, notes));
        }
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
            // An item with a transfer under way is in neither slot for queries: it is listed
            // under `moving` of the answer.
            let items: Vec<Value> = slot
                .items
                .iter()
                .filter(|&&id| !world.is_moving(id))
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
            out.insert("lootable_slot".into(), json!(slot.lootable_slot));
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
    inventory_view(world, id, depth, None)
}

/// The items of `world` with a transfer under way whose top holder is `id`, as `inventory.get`
/// lists them under `moving`: what they are, who moves them, where to and when it lands.
fn moving_json(world: &World, id: EntityId, notes: &mut MassNotes) -> Vec<Value> {
    world
        .moving_items()
        .filter(|(item, _)| world.holder_of(*item) == id)
        .map(|(item, who)| {
            let mut listed = item_json(world, item, 1, notes);
            if let Value::Object(fields) = &mut listed {
                fields.insert("moving".into(), json!(true));
                fields.insert("by".into(), json!(who.0));
                if let Some(t) = world.transfers_of(who).iter().find(|t| t.item == item) {
                    fields.insert("kind".into(), json!(t.kind.name()));
                    fields.insert("done_at_s".into(), json!(t.done_tick as f64 * DT));
                    fields.insert(
                        "to".into(),
                        t.to.as_ref().map_or(
                            Value::Null,
                            |to| json!({"container": to.container.0, "slot": to.slot}),
                        ),
                    );
                }
            }
            listed
        })
        .collect()
}

/// [`inventory_json`] as character `viewer` sees it: whether it `reachable` now, and when it is
/// not (out of reach, not lootable, the character is down) no slots; the worn slots of
/// another's body that are no `lootable_slot` are left out.
pub(crate) fn inventory_view(
    world: &World,
    id: EntityId,
    depth: usize,
    viewer: Option<EntityId>,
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
    let access = viewer.map(|who| world.access_check(who, id));
    let blocked = matches!(access, Some(Err(_)));
    let mut slots = if blocked {
        json!([])
    } else {
        slots_json(world, holder, depth, &mut notes)
    };
    if let Some(who) = viewer
        && !blocked
        && world.holder_of(id) != who
        && id == world.holder_of(id)
        && let Value::Array(listed) = &mut slots
    {
        // Another's body: the worn slots are not for the taking unless they say so.
        listed.retain(|s| {
            !(s.get("worn") == Some(&json!(true)) && s.get("lootable_slot") != Some(&json!(true)))
        });
    }
    let lootable = container
        .lootable
        .unwrap_or(if holder.character().is_some() {
            Lootable::Down
        } else {
            Lootable::Never
        });
    let mass = world.carried_mass_kg(id, &mut notes);
    let moving = if blocked {
        Vec::new()
    } else {
        moving_json(world, id, &mut notes)
    };
    let mut answer = json!({
        "entity": id.0,
        "mass_kg": if blocked { Value::Null } else { json!(mass) },
        "slots": slots,
        "moving": moving,
        "lootable": lootable,
        "stock": container.stock,
        "warnings": warnings(&notes),
    });
    if let (Some(access), Value::Object(fields)) = (access, &mut answer) {
        fields.insert("reachable".into(), json!(access.is_ok()));
        if let Err(e) = access {
            fields.insert("reason".into(), json!(stow_error(e).to_string()));
        }
    }
    Ok(answer)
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
         once per round type. An item with a transfer under way is in neither slot: it is \
         listed under `moving`, with who moves it, where to and when it lands. With `as` (a \
         character) it is what that character may see and reach now: `reachable` says whether \
         the container is its own or within its reach and lootable (else `reason` says why and \
         no slot is listed), and the worn slots of another's body that are not `lootable_slot` \
         are left out. `stock` says whether the container's stock runs out: `limited`, or \
         `endless`, when taking an item out lands a copy of it and of everything it holds and \
         the item stays (`design/inventory.md`, *Endless stock*); an item that is a container \
         says its own.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity with a `container`: its id as a number, or its name as a string.",
            )
            .required(),
            param(
                "as",
                T::Entity,
                "A character: list what it may see and reach now. Left out: everything, as the \
                 game master sees it.",
            ),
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
         [{ammo, n}]), round_top?, capacity?, stock? and slots? (a container item's)}]}], moving: [{id, ..., \
         moving: true, by, kind, to, done_at_s}], lootable, stock (limited or endless), warnings: [sentences], reachable? and \
         reason? (with `as`)}",
        json!({"entity": "Locker"}),
    )
    .query()
}

fn get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let id = p.required_entity("entity", world)?;
    let viewer = p.entity("as", world)?;
    let depth = p.u64("depth")?.unwrap_or(NESTING_MAX as u64);
    if !(1..=NESTING_MAX as u64).contains(&depth) {
        return Err(bad(format!(
            "`depth` is {depth}; it must be from 1 to {NESTING_MAX}"
        )));
    }
    inventory_view(
        world,
        id,
        usize::try_from(depth).unwrap_or(NESTING_MAX),
        viewer,
    )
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
            param(
                "name",
                T::String,
                "The item's name; the prefab's name when left out. `inventory.throw` and every \
                 other command take an item by its name when no other entity has the same.",
            ),
            crate::arrivals::who_param(),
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
    let who = crate::felling_cmds::cutter(&p, edit)?;
    let spawned = edit
        .world
        .spawn_prefab(
            id,
            Spawn {
                name: p.str("name")?.map(str::to_owned),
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
    edit.arrived(spawned.id, Vec::new(), who)?;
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
         rule, and nothing moves. `count` splits that many units off a stack into a new item: \
         into `to`, or, without `to`, into the stack's own slot beside it (then from 1 to one \
         less than its units: the whole stack is no split, and an item on the ground, a single \
         unit or a stack out of endless stock is refused). Works on a running world too. With \
         `who` (a character) it is the game's move, not \
         the game master's: the character must not be down, the item (or the container it is \
         in) and the target container must be its own or within its `reach_m` of its eye, \
         another's container only as its `lootable` allows and the worn slots of a body only \
         with `lootable_slot` (`out_of_reach`, `not_lootable`, `down`, then the rules above); \
         while the simulation runs it is accepted at once, answers when it lands (`done_at_s`: \
         the `access_s` of the slot it leaves plus the slot it enters, in whole ticks, at least \
         one, after the character's earlier moves), queues behind the character's other moves \
         (at most 8 under way, else `busy`; an item already under way is `moving`), is checked \
         again when it lands and then emits `item_moved`, or `inventory_failed` with the reason \
         and leaves the item where it was; the character fires, aims and reloads nothing \
         meanwhile. On a document that is not playing no time passes: it lands at once. Out of \
         a slot of a container with endless stock (`stock: endless`, `design/inventory.md`, \
         *Endless stock*) the item is not moved, by whoever asks: a copy of it and of \
         everything it holds lands in the slot, every entity under a fresh id, and the item \
         stays where it was; the answer says `copied: true`, its `item` is the copy once it has \
         landed (the item's own id while it is queued), and `item_moved` names the copy. A copy \
         is at most 256 entities, the item and everything under it counted; a larger one is \
         refused with `too_large`, naming the item.",
        vec![
            param(
                "who",
                T::Entity,
                "The character that moves it, as the game's move: reach, state, time and a queue. \
                 Left out: the game master's move.",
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
                "The slot to move it to: {\"container\": id or name, \"slot\": name}. Left \
                 out with `count`, the units come off the stack into a new item beside it, in its \
                 own slot (a split, from 1 to one less than its units).",
            ),
            param(
                "count",
                T::Integer,
                "Units of a stack to move (a new item holds them; out of endless stock a copy \
                 of that many units, and the stack keeps them all); left out, the whole item \
                 moves. Without `to` it is a split in the stack's own slot.",
            ),
        ],
        "{item (the id that moved: a new one for a split, the copy out of endless stock once it \
         has landed), from: null | {container, slot, index}, to: {container, slot, index (null \
         until a move by `who` has landed)}, done_at_s (the time of the running world, 0 otherwise; \
         for `who` the time it lands), moving? (true: queued, `who` while playing), queued? (moves \
         ahead of it), copied? (true: the item comes out of a container with endless stock, a \
         copy lands and the item stays)}",
        json!({"item": "Spare Magazine", "to": {"container": "Locker", "slot": "box"}}),
    )
}

/// A transfer by character `who`, as the game's move: checked, then queued while the simulation
/// runs, or made at once on a document that is not playing.
fn transfer_by(
    edit: &mut Edit<'_>,
    kind: TransferKind,
    request: TransferRequest<'_>,
) -> Result<Value, CommandError> {
    let now = edit.tick();
    let planned = edit
        .world
        .plan_transfer(&request, now.unwrap_or(0), DT)
        .map_err(stow_error)?;
    let from = edit
        .world
        .inside(request.item)
        .map(|i| inside_json(&edit.world, i));
    if now.is_none() {
        if kind == TransferKind::Throw {
            return Err(failed(
                "a throw needs a running simulation: nothing falls on a document; sim.start \
                 first",
            ));
        }
        let applied = edit
            .world
            .apply_transfer(request.who, &planned)
            .map_err(stow_error)?;
        return Ok(match kind {
            TransferKind::Drop => with_copied(
                json!({
                    "item": applied.item.0,
                    "from": from,
                    "position": applied.position,
                    "done_at_s": 0.0,
                }),
                applied.copy_of.is_some(),
            ),
            _ => with_copied(
                json!({
                    "item": applied.item.0,
                    "from": from,
                    "to": applied.to.map(|i| inside_json(&edit.world, i)),
                    "done_at_s": 0.0,
                }),
                applied.copy_of.is_some(),
            ),
        });
    }
    // Out of a container with endless stock a copy lands and the item stays.
    let copied = edit.world.is_endless_stock(request.item);
    let queued = edit.world.transfers_of(request.who).len();
    let done_at_s = planned.done_tick as f64 * DT;
    edit.world
        .push_transfer(request.who, planned.clone())
        .map_err(stow_error)?;
    Ok(match kind {
        TransferKind::Throw => with_copied(
            json!({
                "item": request.item.0,
                "from": from,
                "done_at_s": done_at_s,
                "speed_mps": planned.speed_mps,
                "toward": planned.toward,
                "moving": true,
                "queued": queued,
            }),
            copied,
        ),
        TransferKind::Drop => with_copied(
            json!({
                "item": request.item.0,
                "from": from,
                "position": planned.at,
                "done_at_s": done_at_s,
                "moving": true,
                "queued": queued,
            }),
            copied,
        ),
        _ => with_copied(
            json!({
                "item": request.item.0,
                "from": from,
                "to": planned.to.as_ref().map(|to| {
                    json!({"container": to.container.0, "slot": to.slot, "index": Value::Null})
                }),
                "done_at_s": done_at_s,
                "moving": true,
                "queued": queued,
            }),
            copied,
        ),
    })
}

fn move_item(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let item = p.required_entity("item", &edit.world)?;
    // Without `to`, `count` splits the stack in its own slot (2026-12-08).
    let to = p
        .has("to")
        .then(|| slot_ref(&p, "to", &edit.world))
        .transpose()?;
    if let Some(who) = p.entity("who", &edit.world)? {
        let count = match p.u64("count")? {
            None => None,
            Some(n) => Some(u32::try_from(n).map_err(|_| {
                bad(format!(
                    "`count` is {n}; it must be a whole number of units, from 1"
                ))
            })?),
        };
        return transfer_by(
            edit,
            TransferKind::Move,
            TransferRequest {
                who,
                kind: TransferKind::Move,
                item,
                to: to.as_ref().map(|(c, s)| (*c, s.as_str())),
                count,
                at: None,
                throw: None,
            },
        );
    }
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
    let count = p.u64("count")?.unwrap_or(u64::from(units));
    let Some(count) = u32::try_from(count)
        .ok()
        .filter(|n| (1..=units).contains(n))
    else {
        return Err(bad(format!(
            "`count` is {count}; item {item} is a stack of {units}: it must be from 1 to \
             {units}"
        )));
    };
    // Without `to`, `count` units off a stack become a new item beside it (2026-12-08).
    let Some((container, slot)) = to else {
        return split_hand(edit, item, count);
    };
    // The item, `count` units of it as a new item, or a copy out of endless stock.
    let landed = edit
        .world
        .move_into(item, count, container, &slot)
        .map_err(stow_error)?;
    let to = inside_json(&edit.world, landed.inside);
    let answer = with_copied(
        json!({"item": landed.item.0, "from": from, "to": to, "done_at_s": 0.0}),
        landed.copy_of.is_some(),
    );
    edit.after(|result, session| {
        let now = session.live().map_or(0.0, |sim| sim.time_s());
        if let Value::Object(fields) = result {
            fields.insert("done_at_s".into(), json!(now));
        }
    });
    Ok(answer)
}

/// `inventory.move` with `count` and without `to`, as the game master's hand: a split of the
/// stack in its own slot ([`World::split_in_place`]), made at once.
fn split_hand(edit: &mut Edit<'_>, item: EntityId, count: u32) -> Result<Value, CommandError> {
    let (container, slot) = edit.world.split_in_place(item, count).map_err(stow_error)?;
    let from = edit.world.inside(item).map(|i| inside_json(&edit.world, i));
    let (new, at) = edit
        .world
        .split_stack(item, count, container, &slot)
        .map_err(stow_error)?;
    let to = inside_json(&edit.world, at);
    let answer = json!({"item": new.0, "from": from, "to": to, "done_at_s": 0.0});
    edit.after(|result, session| {
        let now = session.live().map_or(0.0, |sim| sim.time_s());
        if let Value::Object(fields) = result {
            fields.insert("done_at_s".into(), json!(now));
        }
    });
    Ok(answer)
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

// -------------------------------------------------------------------------------- pickup

fn pickup_spec() -> CommandSpec {
    spec(
        "inventory.pickup",
        "Pick Up Item",
        "A character picks an item up from the ground, as the game's move (`inventory.move` \
         with `who`): it must not be down, the item must be within its `reach_m` of its eye, \
         and the slot must take it (`out_of_reach`, `down`, `busy`, `moving`, then \
         `not_accepted`, `full_count`, `full_volume`, `full_mass`, `too_deep`). Without `to` the \
         item goes into the first slot that takes it among those the character's `pickup_order` \
         names (else among the slots of its own container, in order): a name is looked up in the \
         character's own container first, then in each container it wears (a pack's `main`); a \
         name whose slot is not worn now is skipped. The refusal of the first slot names why \
         when none does. It takes the `access_s` of the slot it goes into, queues like a \
         move while the simulation runs and then emits `item_picked` (or `inventory_failed`); \
         on a document that is not playing it lands at once. An item in a slot is moved with \
         `inventory.move`.",
        vec![
            param("who", T::Entity, "The character that picks it up.").required(),
            param(
                "item",
                T::Entity,
                "The item lying on the ground: its id as a number, or its name.",
            )
            .required(),
            param(
                "to",
                T::Object,
                "The slot to put it in: {\"container\": id or name, \"slot\": name}. Left out: \
                 the first slot that takes it among those the character's `pickup_order` names \
                 (its own slots, then those of what it wears; else its own slots in order).",
            ),
        ],
        "{item, from: null, to: {container, slot, index (null until it has landed)}, done_at_s \
         (the time it lands; 0 on a document), moving? and queued? while playing}",
        json!({"who": "Scout", "item": "Loose Magazine", "to": {"container": "Scout", "slot": "pouch"}}),
    )
}

fn pickup(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let who = p.required_entity("who", &edit.world)?;
    let item = p.required_entity("item", &edit.world)?;
    let to = match p.has("to") {
        true => Some(slot_ref(&p, "to", &edit.world)?),
        false => None,
    };
    transfer_by(
        edit,
        TransferKind::Pickup,
        TransferRequest {
            who,
            kind: TransferKind::Pickup,
            item,
            to: to.as_ref().map(|(c, s)| (*c, s.as_str())),
            count: None,
            at: None,
            throw: None,
        },
    )
}

// ---------------------------------------------------------------------------------- drop

fn drop_spec() -> CommandSpec {
    spec(
        "inventory.drop",
        "Drop Item",
        "Puts an item from a slot onto the ground. With `who` (a character) it is the game's \
         move: the item (or its container) must be within its reach, the place within its reach \
         of its eye (0.8 m in front of it unless `at` says), it takes the `access_s` of the slot \
         it leaves, queues like a move while the simulation runs and then emits `item_dropped` \
         (or `inventory_failed`); on a document that is not playing it lands at once, at rest on \
         the ground. While the simulation runs the item is let go from the hand as a rigid body: \
         it leaves where the hand is with the hand's motion plus what brings it down at `at` on \
         flat clear ground, falls, tumbles, slides and lies still where it comes to rest (then \
         `item_landed`); a character steps over it unless it weighs more than the world's \
         `physics.loose_items.pass_over_kg`, and may pick it up out of the air. Out of a slot of \
         a container with endless stock (`design/inventory.md`, *Endless stock*) a copy of the \
         item is dropped, `copied: true`, and the item stays in its slot. Without `who` it \
         is the game master's: `at` is required, no reach and no time, and the item is placed at \
         rest.",
        vec![
            param(
                "who",
                T::Entity,
                "The character that drops it. Left out: the game master's drop.",
            ),
            param(
                "item",
                T::Entity,
                "The item in a slot: its id as a number, or its name.",
            )
            .required(),
            param(
                "at",
                T::Point2,
                "Where it lands on the ground, [x, z]. Left out with `who`: in front of the \
                 character. Required without `who`.",
            )
            .unit("m"),
        ],
        "{item, from: {container, slot, index}, position: [x, y, z] (where it is aimed to come \
         down), done_at_s (the time it leaves the hand; 0 on a document), moving? and queued? \
         while playing, copied? (true: out of a container with endless stock; the item stays)}",
        json!({"who": "Scout", "item": "Carried Magazine"}),
    )
}

// ---------------------------------------------------------------------------------- throw

fn throw_spec() -> CommandSpec {
    spec(
        "inventory.throw",
        "Throw Item",
        "Throws an item from a slot of the character `who` out of its hand, as the game's move: \
         checked and queued like `inventory.drop` (reach, state, the `access_s` of the slot it \
         leaves), and when it lands the item is let go from the hand with `speed_mps` along the \
         line to `toward` (left out: the character's look), the character's own motion added. \
         From there it is a rigid body until it lies still: it falls, tumbles, slides, and may \
         be picked up out of the air or once it lies still; `item_thrown` says where it left \
         and how fast, `item_landed` where it came to rest. Out of a slot of a container with \
         endless stock (`design/inventory.md`, *Endless stock*) a copy of the item is thrown, \
         `copied: true`, and the item stays in its slot. Only while a simulation runs (there \
         is nothing to fall on a document), as a command on the running world; a character \
         steps over the thrown item unless it weighs more than the world's \
         `physics.loose_items.pass_over_kg`.",
        vec![
            param("who", T::Entity, "The character that throws it.").required(),
            param(
                "item",
                T::Entity,
                "The item in a slot: its id as a number, or its name.",
            )
            .required(),
            param(
                "speed_mps",
                T::Number,
                "How fast it leaves the hand, metres per second, 0.1 to 60.",
            )
            .required()
            .unit("m/s"),
            param(
                "toward",
                T::Point3,
                "A world point [x, y, z] the throw goes by, from the hand; left out, the \
                 character's look.",
            )
            .unit("m"),
        ],
        "{item, from: {container, slot, index}, done_at_s (the time it leaves the hand), \
         speed_mps, toward: [x, y, z] | null, moving: true, queued, copied? (true: out of a \
         container with endless stock; the item stays)}",
        json!({"who": "Scout", "item": "Carried Magazine", "speed_mps": 12, "toward": [0, 0.5, -8]}),
    )
}

fn throw_item(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    if edit.tick().is_none() {
        return Err(failed(
            "`inventory.throw` needs a running simulation: a thrown item is a rigid body until \
             it lies still, and nothing falls on a document; sim.start first (inventory.drop \
             places an item on a document)",
        ));
    }
    let who = p.required_entity("who", &edit.world)?;
    let item = p.required_entity("item", &edit.world)?;
    let speed = p
        .f64("speed_mps")?
        .ok_or_else(|| bad("missing `speed_mps` (how fast the item leaves the hand, in m/s)"))?;
    if !(speed.is_finite()
        && (gamecraft_world::limits::THROW_SPEED_MIN_MPS
            ..=gamecraft_world::limits::THROW_SPEED_MAX_MPS)
            .contains(&speed))
    {
        return Err(bad(format!(
            "`speed_mps` is {speed}; it must be from {} to {} metres per second",
            gamecraft_world::limits::THROW_SPEED_MIN_MPS,
            gamecraft_world::limits::THROW_SPEED_MAX_MPS
        )));
    }
    let toward = p.point3("toward")?;
    if let Some(toward) = toward
        && !toward.iter().all(|v| v.is_finite())
    {
        return Err(bad(format!(
            "`toward` is {toward:?}; give three finite numbers: x, y, z in metres, or leave it \
             out for the character's look"
        )));
    }
    if let Some(toward) = toward {
        // A point where the character stands gives no direction; the hand is within half a
        // metre of its position.
        let eye = edit
            .world
            .entity(who)
            .map(|e| e.position)
            .unwrap_or([0.0; 3]);
        let d = [toward[0] - eye[0], toward[1] - eye[1], toward[2] - eye[2]];
        if (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() < 0.5 {
            return Err(bad(format!(
                "`toward` is {toward:?}, less than 0.5 m from entity {who}; give a point the \
                 throw goes by, such as 10 m ahead of it, or leave it out for its look"
            )));
        }
    }
    transfer_by(
        edit,
        TransferKind::Throw,
        TransferRequest {
            who,
            kind: TransferKind::Throw,
            item,
            to: None,
            count: None,
            at: None,
            throw: Some(ItemThrow {
                speed_mps: speed,
                toward,
            }),
        },
    )
}

fn drop_item(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let item = p.required_entity("item", &edit.world)?;
    let who = p.entity("who", &edit.world)?;
    let at = p.point2("at")?;
    let actor = who
        .and_then(|w| edit.world.entity(w))
        .map(|e| (e.position, e.rotation_y_deg));
    let [x, z] = match (at, actor) {
        (Some(at), _) => at,
        (None, Some((position, yaw))) => {
            let f = yaw_forward(yaw);
            [
                position[0] + f.x * DROP_AHEAD_M,
                position[2] + f.z * DROP_AHEAD_M,
            ]
        }
        (None, None) => {
            return Err(bad(
                "`at` ([x, z] on the ground) is required without `who`: the game master says \
                 where it lands",
            ));
        }
    };
    let feet = actor.map_or(0.0, |(position, _)| position[1]);
    let y = edit.ground_or_none(x, z).unwrap_or(feet);
    if !(x.is_finite() && z.is_finite() && y.is_finite()) {
        return Err(bad("`at` must be finite numbers"));
    }
    let position = [x, y, z];
    if let Some(who) = who {
        return transfer_by(
            edit,
            TransferKind::Drop,
            TransferRequest {
                who,
                kind: TransferKind::Drop,
                item,
                to: None,
                count: None,
                at: Some(position),
                throw: None,
            },
        );
    }
    if edit.world.entity(item).and_then(Entity::item).is_none() {
        return Err(failed(format!(
            "entity {item} has no `item` component, so it cannot be dropped"
        )));
    }
    let Some(inside) = edit.world.inside(item) else {
        return Err(failed(format!(
            "item {item} is on the ground already; a drop takes an item from a slot"
        )));
    };
    let from = inside_json(&edit.world, inside);
    let units = edit
        .world
        .entity(item)
        .and_then(Entity::item)
        .map_or(1, |i| i.count);
    // The item, or a copy out of a container with endless stock, which leaves it in its slot.
    let taken = edit.world.take_out(item, units).map_err(stow_error)?;
    let dropped = taken.id();
    edit.world.unstow(dropped);
    if let Some(e) = edit.world.entity_mut(dropped) {
        e.position = position;
        e.pitch_deg = 0.0;
        e.roll_deg = 0.0;
    }
    edit.after(|result, session| {
        let now = session.live().map_or(0.0, |sim| sim.time_s());
        if let Value::Object(fields) = result {
            fields.insert("done_at_s".into(), json!(now));
        }
    });
    Ok(with_copied(
        json!({"item": dropped.0, "from": from, "position": position, "done_at_s": 0.0}),
        taken.is_copy(),
    ))
}

// ---------------------------------------------------------------------------------- find

fn find_spec() -> CommandSpec {
    spec(
        "inventory.find",
        "Find Within Reach",
        "What a character has within its reach now: the items lying on the ground and the \
         containers it may take from or put into (a crate that is always lootable, a body whose \
         container is lootable while it is down), within `radius_m` of its eye, measured as an \
         `interactable`'s reach is (to the nearest point of what it is). A character that is \
         down acts on nothing and is refused. Ids in order; its own containers are not listed.",
        vec![
            param(
                "who",
                T::Entity,
                "The character: its id as a number, or its name.",
            )
            .required(),
            param(
                "radius_m",
                T::Number,
                "How far to look, above 0 and at most the character's `reach_m` (2 by default), \
                 which it defaults to.",
            )
            .unit("m"),
        ],
        "{who, reach_m, radius_m, ground: [item ids], containers: [container ids]}",
        json!({"who": "Scout"}),
    )
    .query()
}

fn find(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let who = p.required_entity("who", world)?;
    let reach = world
        .entity(who)
        .map_or(gamecraft_world::REACH_DEFAULT_M, World::reach_m_of);
    let radius = p.f64("radius_m")?.unwrap_or(reach);
    if !(radius.is_finite() && radius > 0.0 && radius <= reach) {
        return Err(bad(format!(
            "`radius_m` is {radius}; it must be above 0 and at most {reach} metres, the reach of \
             entity {who}"
        )));
    }
    let found = world.find_in_reach(who, radius).map_err(stow_error)?;
    Ok(json!({
        "who": who.0,
        "reach_m": reach,
        "radius_m": radius,
        "ground": found.ground.iter().map(|i| i.0).collect::<Vec<_>>(),
        "containers": found.containers.iter().map(|i| i.0).collect::<Vec<_>>(),
    }))
}
