//! Doors (`docs/design/navigation.md`, *Doors*): `door.add`, `door.set` and `door.remove`,
//! which put the `door` component on an entity whose solid box is the panel, change its
//! numbers and its key, or take it off; `door.open`, `door.close`, `door.lock` and
//! `door.unlock`, which move it or keep it (World commands: they set the component, and while
//! the simulation runs the panel follows from the next tick); and `door.inspect`, a play
//! command that reads a door as the last step left it: how far its panel has turned, whether
//! it is on its way, who asked and who holds it. A character's `interact` does the same as
//! `door.open` and `door.close` together, from the simulation (`gamecraft_sim::doors`).

use crate::error::{CommandError, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::EventKind;
use gamecraft_world::{Component, Door, DoorWant, EntityId, Hinge, check_move};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: open_spec,
        handler: Handler::World(open),
    },
    Registration {
        spec: close_spec,
        handler: Handler::World(close),
    },
    Registration {
        spec: lock_spec,
        handler: Handler::World(lock),
    },
    Registration {
        spec: unlock_spec,
        handler: Handler::World(unlock),
    },
    Registration {
        spec: inspect_spec,
        handler: Handler::Play(inspect),
    },
];

/// A door as the answers show it: every field.
pub(crate) fn door_json(door: &Door) -> Value {
    json!({
        "open": door.open,
        "locked": door.locked,
        "open_s": door.open_s,
        "swing_deg": door.swing_deg,
        "hinge": door.hinge.name(),
        "key": door.key.map(|id| id.0),
        "close_after_s": door.close_after_s,
    })
}

const DOOR_SHAPE: &str = "{open, locked, open_s, swing_deg, hinge, key, close_after_s}";

const OPEN_S_DOC: &str = "How long the swing takes, 0.05 to 60 s. Left out, 1.";
const SWING_DOC: &str = "How far the panel turns from its closed pose, -180 to 180 and never 0: positive swings into the entity's front (-z) on a left hinge and into its back (+z) on a right hinge, negative the other way. Left out, 90.";
const HINGE_DOC: &str = "Which vertical edge of the panel stays: `left` (its -x edge, seen from the entity's own front) or `right`. Left out, `left`.";
const KEY_DOC: &str = "The item that unlocks it while it is locked: the id of an entity with an `item` component, which a character holds when the item is inside a container it holds. Left out, nothing unlocks it but door.unlock; `null` takes the key off.";
const CLOSE_AFTER_DOC: &str = "How long after it stood open the door closes by itself, the same swing back: 0.05 to 3600 s. It never closes on a character standing where the panel sweeps, nor before a behaviour that opened it on its way has passed it. Left out in door.add, it stays open until somebody closes it; `null` in door.set takes the time off.";

/// How the answers name the entity: its name when it has one, its id otherwise.
fn shown(world: &gamecraft_world::World, id: EntityId) -> String {
    match world.entity(id).filter(|e| !e.name.is_empty()) {
        Some(e) => format!("\"{}\" ({})", e.name, id.0),
        None => id.0.to_string(),
    }
}

/// The entity `p` names, which must be given.
fn entity_of(p: &Params<'_>, world: &gamecraft_world::World) -> Result<EntityId, CommandError> {
    p.entity_named("entity", world)?
        .ok_or_else(|| failed("missing `entity` (an id or name)"))
}

/// The door `p` names, with its component: an error naming `entity` when it is no door.
fn door_of_entity(
    p: &Params<'_>,
    world: &gamecraft_world::World,
) -> Result<(EntityId, Door), CommandError> {
    let id = entity_of(p, world)?;
    match world.entity(id).and_then(|e| e.door()).copied() {
        Some(door) => Ok((id, door)),
        None => Err(failed(format!(
            "`entity` ({}): entity {id} has no `door` component, so it is no door to move; give it one with door.add",
            shown(world, id)
        ))),
    }
}

/// Whether the entity can carry a door, as the world would refuse it otherwise: the error
/// names `entity` and the reason.
fn check_entity(world: &gamecraft_world::World, id: EntityId) -> Result<(), CommandError> {
    match world.entity(id) {
        Some(entity) => entity
            .check_door()
            .map_err(|why| failed(format!("`entity` ({}): {why}", shown(world, id)))),
        None => Err(failed(format!("no entity {id} in the world"))),
    }
}

/// Whether the door's key, when it has one, is an item of the world: the error names `key`.
fn check_key(
    world: &gamecraft_world::World,
    id: EntityId,
    door: &Door,
) -> Result<(), CommandError> {
    let Some(key) = door.key else {
        return Ok(());
    };
    match world.entity(key) {
        Some(keyed) if keyed.item().is_some() => Ok(()),
        Some(_) => Err(failed(format!(
            "`key` names entity {key}, which has no `item` component, and a key is an item a character holds; give it one first (item.add), name another, or leave the key out"
        ))),
        None => Err(failed(format!(
            "`key` of door {id} names entity {key}: no entity of this world has that id; name an entity that has an `item` component, or leave the key out"
        ))),
    }
}

/// The hinge the parameters name.
fn hinge_of(p: &Params<'_>) -> Result<Option<Hinge>, CommandError> {
    match p.str("hinge")? {
        None => Ok(None),
        Some(name) => Hinge::parse(name).map(Some).ok_or_else(|| {
            failed(format!(
                "`hinge` must be \"left\" or \"right\", got \"{name}\""
            ))
        }),
    }
}

/// The key the parameters name: an entity that is in the world, or `null` for none. Whether
/// it is an item is the world's check.
fn key_of(
    p: &Params<'_>,
    world: &gamecraft_world::World,
) -> Result<Option<Option<EntityId>>, CommandError> {
    if p.is_null("key") {
        return Ok(Some(None));
    }
    Ok(p.entity_named("key", world)?.map(Some))
}

/// The door the parameters say, on top of `was`: a field left out keeps its value.
fn door_of(
    p: &Params<'_>,
    was: Option<&Door>,
    world: &gamecraft_world::World,
) -> Result<Door, CommandError> {
    let mut door = was.copied().unwrap_or_default();
    if let Some(v) = p.f64("open_s")? {
        door.open_s = v;
    }
    if let Some(v) = p.f64("swing_deg")? {
        door.swing_deg = v;
    }
    if let Some(hinge) = hinge_of(p)? {
        door.hinge = hinge;
    }
    if let Some(key) = key_of(p, world)? {
        door.key = key;
    }
    if let Some(v) = p.bool("locked")? {
        door.locked = v;
    }
    if let Some(v) = p.bool("open")? {
        door.open = v;
    }
    if p.is_null("close_after_s") {
        door.close_after_s = None;
    } else if let Some(v) = p.f64("close_after_s")? {
        door.close_after_s = Some(v);
    }
    Ok(door)
}

fn add_spec() -> CommandSpec {
    spec(
        "door.add",
        "Add Door",
        "Gives the entity a `door` component: its solid box `shape` is the panel (x its width along the wall, z its thickness, y its height), standing upright, and the entity's pose is the panel's closed pose. While the simulation runs the panel swings about one of its edges over `open_s` seconds when a character interacts with it, a behaviour reaches it on its route or door.open asks for it: closed it blocks walking, rays, lines of sight and shots as its box does, open it does not block the doorway, and the navigation mesh places a way through it. A locked door is opened only by whoever holds its `key` (which unlocks it) or by door.unlock. With `close_after_s` it closes by itself once it stood open that long. An entity with a body, a joint, a vehicle or a character cannot be a door. Every number is checked and refused by name.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity: its id or name. It needs a solid box `shape` (shape.set), such as [0.9, 2, 0.04] for a door in a wall.",
            )
            .required(),
            param("open_s", T::Number, OPEN_S_DOC).unit("s"),
            param("swing_deg", T::Number, SWING_DOC).unit("deg"),
            param("hinge", T::String, HINGE_DOC).allowed(&["left", "right"]),
            param(
                "locked",
                T::Boolean,
                "Whether it starts locked. Left out, false.",
            ),
            param(
                "open",
                T::Boolean,
                "Whether it stands open from the start. Left out, false.",
            ),
            param("key", T::Entity, KEY_DOC),
            param("close_after_s", T::Number, CLOSE_AFTER_DOC).unit("s"),
        ],
        &format!("{{entity, door: {DOOR_SHAPE}}}"),
        json!({"entity": "Crate", "open_s": 0.6}),
    )
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let door = door_of(&p, None, &edit.world)?;
    check_key(&edit.world, id, &door)?;
    check_entity(&edit.world, id)?;
    let shown = door_json(&door);
    match edit.world.entity_mut(id) {
        Some(entity) => entity.set_component(Component::Door(door)),
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    Ok(json!({"entity": id.0, "door": shown}))
}

fn set_spec() -> CommandSpec {
    spec(
        "door.set",
        "Set Door",
        "Changes the door of the entity: a field left out keeps its value. While the simulation runs, a panel that is on its way goes on to where the component says, a changed hinge or swing is read from the panel's closed pose, and a door that stands open with a new `close_after_s` counts from now. Refused for an entity without a door (door.add gives one).",
        vec![
            param("entity", T::Entity, "The door: its id or name.").required(),
            param("open_s", T::Number, OPEN_S_DOC).unit("s"),
            param("swing_deg", T::Number, SWING_DOC).unit("deg"),
            param("hinge", T::String, HINGE_DOC).allowed(&["left", "right"]),
            param("key", T::Entity, KEY_DOC),
            param("close_after_s", T::Number, CLOSE_AFTER_DOC).unit("s"),
        ],
        &format!("{{entity, door: {DOOR_SHAPE}}}"),
        json!({"entity": "Crate", "swing_deg": -90, "close_after_s": 5}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let was = edit.world.entity(id).and_then(|e| e.door()).copied();
    let Some(was) = was else {
        return Err(failed(format!(
            "`entity` ({}): entity {id} has no door to set; give it one with door.add",
            shown(&edit.world, id)
        )));
    };
    let door = door_of(&p, Some(&was), &edit.world)?;
    check_key(&edit.world, id, &door)?;
    let shown = door_json(&door);
    match edit.world.entity_mut(id) {
        Some(entity) => entity.set_component(Component::Door(door)),
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    Ok(json!({"entity": id.0, "door": shown}))
}

fn remove_spec() -> CommandSpec {
    spec(
        "door.remove",
        "Remove Door",
        "Takes the `door` component off the entity: the panel is a solid box again, where the document puts it. Taking it off an entity that has no door changes nothing.",
        vec![param("entity", T::Entity, "The door: its id or name.").required()],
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
        .remove_component("door")
        .is_some();
    Ok(json!({"entity": id.0, "removed": removed}))
}

/// Whether the character `who` (when one is named) is a character and reaches door `id`, as
/// the world's check says; the error names `who` and why. The lock is [`unlocked_for`].
fn reaches(
    who: Option<EntityId>,
    id: EntityId,
    want: DoorWant,
    world: &gamecraft_world::World,
) -> Result<(), CommandError> {
    let Some(who) = who else {
        return Ok(());
    };
    match check_move(world, id, Some(who), want) {
        Ok(()) => Ok(()),
        Err(gamecraft_world::DoorRefusal::NotACharacter(_)) => Err(failed(format!(
            "`who` ({}): entity {who} is not a character; give a character's id or name",
            shown(world, who)
        ))),
        Err(gamecraft_world::DoorRefusal::OutOfReach) => Err(failed(format!(
            "`who` ({}): entity {who} is further from door {id} than an interactable's reach ({} m); bring the character to the door first",
            shown(world, who),
            gamecraft_world::limits::DOOR_REACH_M
        ))),
        Err(_) => Ok(()),
    }
}

/// Whether the door may be opened as things stand: a locked door is refused unless `who`
/// holds its key; the error names `entity`, the door, the key and what to do, and a
/// character's try is raised as `door_locked_refused` whatever comes of the command.
fn unlocked_for(
    edit: &mut Edit<'_>,
    id: EntityId,
    door: &Door,
    who: Option<EntityId>,
) -> Result<(), CommandError> {
    if !door.locked {
        return Ok(());
    }
    if who.is_some_and(|w| door.key.is_some_and(|key| edit.world.holder_of(key) == w)) {
        return Ok(());
    }
    if let Some(who) = who {
        edit.raise_even_when_failed(EventKind::DoorLockedRefused {
            who: Some(who),
            target: id,
        });
    }
    Err(failed(match (door.key, who) {
        (Some(key), Some(w)) => format!(
            "`entity` ({}): door {id} is locked and `who` ({}) does not hold its key, item {key}; give the character the key (inventory.transfer into a container it holds) or unlock the door (door.unlock)",
            shown(&edit.world, id),
            shown(&edit.world, w)
        ),
        (Some(key), None) => format!(
            "`entity` ({}): door {id} is locked; its key is item {key}, which a character must hold (give `who`), or unlock it (door.unlock)",
            shown(&edit.world, id)
        ),
        (None, _) => format!(
            "`entity` ({}): door {id} is locked; unlock it first (door.unlock)",
            shown(&edit.world, id)
        ),
    }))
}

/// The character a closing of door `id` would meet: while the simulation runs, from the
/// panel where it stands; on the document, from where the component says it stands.
fn blocked_by(edit: &Edit<'_>, id: EntityId) -> Option<EntityId> {
    if let Some(sim) = edit.simulation() {
        return sim.door_blocked_by(id);
    }
    let entity = edit.world.entity(id)?;
    let door = entity.door()?;
    let panel = Door::panel(entity)?;
    let closed = Door::closed_of(entity);
    let from = if door.open { door.swing_deg } else { 0.0 };
    if from == 0.0 {
        return None;
    }
    edit.world.entities().find_map(|who| {
        let character = who.character()?;
        let disc = gamecraft_world::Disc {
            centre: who.position,
            radius_m: character.radius_m,
            height_m: gamecraft_sim::Posture::default().collider_height(character),
        };
        gamecraft_world::sweep_meets_from(door, &closed, &panel, from, 0.0, disc).then_some(who.id)
    })
}

fn open_spec() -> CommandSpec {
    spec(
        "door.open",
        "Open Door",
        "Swings the door open: the document shows it as `open`, and while the simulation runs the panel turns about its hinge from the next tick over `open_s` seconds, raising `door_opened` when it arrives. A locked door is refused unless `who` holds its key; a character that holds it unlocks the door as it opens it (`door_unlocked`, and from then on it is a door like any other until door.lock). With `who` (a character within an interactable's reach of the panel) the character is the one who opens it: the events name it, and a locked door without the key raises `door_locked_refused`. A door that stands open or is opening does nothing.",
        vec![
            param("entity", T::Entity, "The door: its id or name.").required(),
            param(
                "who",
                T::Entity,
                "The character that opens it: its id or name. Left out, the game master does, and no character needs to be near.",
            ),
        ],
        "{entity, open, locked}",
        json!({"entity": "Crate"}),
    )
}

fn open(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let (id, door) = door_of_entity(&p, &edit.world)?;
    let who = p.entity_named("who", &edit.world)?;
    let mut locked = door.locked;
    if !door.open {
        reaches(who, id, DoorWant::Open, &edit.world)?;
        unlocked_for(edit, id, &door, who)?;
        locked = unlock_for(edit, id, &door, who);
        set_open(edit, id, true, who)?;
    }
    Ok(json!({"entity": id.0, "open": true, "locked": locked}))
}

/// A character `who` that holds the key of the locked door unlocks it as it opens it: the
/// component is no longer locked (until `door.lock`) and, while the simulation runs,
/// `door_unlocked` is raised for it before the swing's `door_opened`. The game master
/// (`who` left out) opens a locked door and leaves it locked. Whether the door is locked
/// after that.
fn unlock_for(edit: &mut Edit<'_>, id: EntityId, door: &Door, who: Option<EntityId>) -> bool {
    let holds = who.is_some_and(|w| door.key.is_some_and(|key| edit.world.holder_of(key) == w));
    if !door.locked || !holds {
        return door.locked;
    }
    if let Some(component) = edit.world.entity_mut(id).and_then(|e| e.door_mut()) {
        component.locked = false;
    }
    edit.raise_even_when_failed(EventKind::DoorUnlocked { who, target: id });
    false
}

fn close_spec() -> CommandSpec {
    spec(
        "door.close",
        "Close Door",
        "Swings the door closed: the document shows it as not `open`, and while the simulation runs the panel turns back from the next tick, raising `door_closed` when it arrives. A door never closes on a character: one standing where the panel sweeps is refused with the character named (while the simulation runs the panel stops at it and `door.inspect` says who holds it). With `who` the character must reach the panel. A door that stands closed or is closing does nothing.",
        vec![
            param("entity", T::Entity, "The door: its id or name.").required(),
            param(
                "who",
                T::Entity,
                "The character that closes it: its id or name. Left out, the game master does.",
            ),
        ],
        "{entity, open, locked}",
        json!({"entity": "Crate"}),
    )
}

fn close(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let (id, door) = door_of_entity(&p, &edit.world)?;
    let who = p.entity_named("who", &edit.world)?;
    if door.open {
        reaches(who, id, DoorWant::Close, &edit.world)?;
        if let Some(holder) = blocked_by(edit, id) {
            return Err(failed(format!(
                "`entity` ({}): door {id} cannot close now: character {} stands where the panel sweeps; a door never closes on a character (while the simulation runs it stops at one and door.inspect says who holds it)",
                shown(&edit.world, id),
                shown(&edit.world, holder)
            )));
        }
        set_open(edit, id, false, who)?;
    }
    Ok(json!({"entity": id.0, "open": false, "locked": door.locked}))
}

/// Sets the component's `open` on the entity, and notes who asked while the simulation
/// runs, for the event when the panel arrives.
fn set_open(
    edit: &mut Edit<'_>,
    id: EntityId,
    open: bool,
    who: Option<EntityId>,
) -> Result<(), CommandError> {
    match edit.world.entity_mut(id).and_then(|e| e.door_mut()) {
        Some(door) => door.open = open,
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    edit.after(move |_, session| {
        if let Some(sim) = session.live_mut() {
            sim.door_asked_by(id, who);
        }
    });
    Ok(())
}

fn lock_spec() -> CommandSpec {
    spec(
        "door.lock",
        "Lock Door",
        "Locks the door: from now only a character that holds its `key` opens it, and a character that tries raises `door_locked_refused`. A door that is locked already does nothing. Locking does not close it: a panel on its way goes on.",
        vec![param("entity", T::Entity, "The door: its id or name.").required()],
        "{entity, open, locked}",
        json!({"entity": "Crate"}),
    )
}

fn lock(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    set_locked(edit, p, true)
}

fn unlock_spec() -> CommandSpec {
    spec(
        "door.unlock",
        "Unlock Door",
        "Unlocks the door: whoever reaches it opens it. A door that is not locked does nothing.",
        vec![param("entity", T::Entity, "The door: its id or name.").required()],
        "{entity, open, locked}",
        json!({"entity": "Crate"}),
    )
}

fn unlock(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    set_locked(edit, p, false)
}

fn set_locked(edit: &mut Edit<'_>, p: Params<'_>, locked: bool) -> Result<Value, CommandError> {
    let (id, door) = door_of_entity(&p, &edit.world)?;
    match edit.world.entity_mut(id).and_then(|e| e.door_mut()) {
        Some(component) => component.locked = locked,
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    Ok(json!({"entity": id.0, "open": door.open, "locked": locked}))
}

fn inspect_spec() -> CommandSpec {
    spec(
        "door.inspect",
        "Inspect Door",
        "Reads the door as the last step left it, while a simulation runs: whether it stands open or is on its way there (`open`, the component's), whether it is locked and which item is its key, how far the panel has turned from its closed pose (`angle_deg`) and how far it turns (`swing_deg`), how long the swing takes, whether it is on its way, who asked for the swing under way, and the character a closing panel stopped for in the last tick (`held_by`). A door that closes by itself says after how long (`close_after_s`) and how long is left (`closes_in_s`: 0 once the time is up and it waits for the way to be free), and one a character will close behind itself names it (`closes_by`). Before the first step the panel is where the document puts it.",
        vec![param("entity", T::Entity, "The door: its id or name.").required()],
        "{entity, open, locked, angle_deg, swing_deg, open_s, key, on_the_way, asked_by, held_by, close_after_s, closes_in_s, closes_by}",
        json!({"entity": "Crate"}),
    )
    .play()
}

fn inspect(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id = entity_of(&p, sim.world())?;
    state_json(sim, id)
}

/// Every door of the running world as `sim.state` lists them, in id order.
pub(crate) fn doors_json(sim: &gamecraft_sim::Sim) -> Result<Vec<Value>, CommandError> {
    sim.doors().map(|id| state_json(sim, id)).collect()
}

/// A door of the running world as the last step left it: `door.inspect`'s answer and one of
/// `sim.state`'s `doors`.
fn state_json(sim: &gamecraft_sim::Sim, id: EntityId) -> Result<Value, CommandError> {
    let state = sim.door(id).ok_or_else(|| {
        failed(format!(
            "`entity` ({}): entity {id} has no `door` component",
            shown(sim.world(), id)
        ))
    })?;
    Ok(json!({
        "entity": id.0,
        "open": state.open,
        "locked": state.locked,
        "angle_deg": state.angle_deg,
        "swing_deg": state.swing_deg,
        "open_s": state.open_s,
        "key": state.key.map(|id| id.0),
        "on_the_way": state.on_the_way,
        "asked_by": state.asked_by.map(|id| id.0),
        "held_by": state.held_by.map(|id| id.0),
        "close_after_s": state.close_after_s,
        "closes_in_s": state.closes_in_s,
        "closes_by": state.closes_by.map(|id| id.0),
    }))
}
