//! What a player seat knows of the entities that move, and how the server's answers to a
//! player are cut down to it (`docs/design/networking.md`, *As built: what a player may
//! read*).
//!
//! A client holds the static document whole and the records of the moving entities that are
//! relevant to it, with what hangs on them ([`crate::session`]'s document stream,
//! [`crate::Server`]'s relevancy). So the server answers a player's reading only of what that
//! seat's client holds: before the command runs, [`Knowledge::check_params`] refuses a reading
//! whose parameters name a moving entity the seat does not hold, with a sentence an agent can
//! act on; after it ran, [`Knowledge::censor`] cuts the reply down. A game master, a
//! spectator, the host and a local session are not filtered: they see the whole world.
//!
//! **One place decides, by shape.** Both go by the JSON of the parameters and of the reply,
//! never by the command's id, so a reading a player may send is filtered the day it exists.
//! The rules, and the conventions a reading follows to be filtered exactly:
//!
//! - A row or a record **of** an entity names it under [`SUBJECT_KEYS`] (`id` with a `name`,
//!   `entity`, `who`, ...). One of an entity the seat does not hold is left out of its list,
//!   and the field that held it is left out; is the reply itself about one, the reading is
//!   refused.
//! - A key under which a reading maps ids to something ([`ID_MAP_KEYS`]: `names`) loses the
//!   entries of the entities the seat does not hold.
//! - A **reference** to an entity ([`REFERENCE_KEYS`]: `parent`, `children`, `sees`, ...)
//!   becomes null, or leaves the list it is in; the rest of the record stays. A key that is a
//!   point in one reading and an entity in another ([`POINT_OR_ENTITY_KEYS`]: `target`,
//!   `threat`) is looked at only when it is one whole number, never as a list: a point's
//!   coordinates are whole numbers too.
//! - A **ray that met** what the seat does not hold is answered as a ray that met nothing: a
//!   hit on nothing named would say where something stands.
//! - What **counts** entities ([`COUNT_KEYS`], and the teams of `gm.overview`) is left out of
//!   the reply of a player that holds a part of the movers, as is a diagnostic **sentence**
//!   that may name one ([`TEXT_KEYS`]): how many are not known is itself knowledge.
//! - A **journal entry** is kept for a command the seat could send itself and that names
//!   nothing it does not hold; a **message** is kept when it is for everybody or for one of
//!   the seat's characters.
//! - What is not an entity of the world is not looked at: the environment, the weather, the
//!   clock, the terrain, the simulation's own work counts and every entity that does not move.
//!
//! [`Knowledge::of`] says what a seat does not hold, by a [`KnowledgeIndex`] of the world read
//! once for the readings of a tick: what it holds is every entity that does not move, the
//! moving entities relevant to it and its own, and what hangs on them.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_engine::spec::{CommandSpec, ParamType};
use gamecraft_engine::{Right, Session};
use gamecraft_world::{EntityId, World};
use serde_json::{Map, Value};

use crate::session::{family, moving};

/// The keys under which a row or a record names the entity it is *of*. An object with such a
/// key, holding the id of an entity the seat does not hold, is left out whole.
pub const SUBJECT_KEYS: &[&str] = &[
    "entity", "item", "who", "source", "shooter", "by", "attacker", "mover", "worker", "patient",
    "healer",
];

/// The keys under which a reading refers to an entity besides the one it is about: the
/// reference becomes null, and a list of ids loses the element.
pub const REFERENCE_KEYS: &[&str] = &[
    "parent",
    "children",
    "downed_by",
    "asked_by",
    "held_by",
    "dragged_by",
    "sees",
    "recipients",
    "instances",
    "face_entity",
    "ground",
    "containers",
    "members",
    "missing",
    "vehicle",
    "container",
    "treater",
    "leader",
    "leading",
    "other",
    "occupant",
    "on",
    "waits_for",
    "seated_in",
    "aim_target",
    "around",
    "gave_up",
    "closes_by",
    "blockers",
];

/// The keys of a reply that are a point in one reading and an entity in another: only a whole
/// number is looked at, never a list (a point's coordinates are whole numbers too). `from` and
/// `to` are not among them: in a reply they are a point, a slot, a gear or a fraction as often
/// as an entity, and where they are an entity (what an item was moved from or to) it is one the
/// seat named itself, in a parameter that was checked before the command ran.
pub const POINT_OR_ENTITY_KEYS: &[&str] = &["target", "threat", "protected_by"];

/// The keys whose number or boolean counts or sizes a list of entities, with what it may not
/// show: left out for a player that holds a part of the movers.
pub const COUNT_KEYS: &[&str] = &[
    "total",
    "truncated",
    "entity_count",
    "instance_count",
    "characters_omitted",
    "entities_omitted",
    "problems_omitted",
    "omitted",
    "entry_count",
    "matched",
    "projectiles",
];

/// The keys of lists whose rows count the characters of every team.
pub const LIST_AGGREGATE_KEYS: &[&str] = &["teams"];

/// The keys of sentences about what the simulation could not do: they name entities.
pub const TEXT_KEYS: &[&str] = &["problems", "trigger_errors"];

/// The keys under which an object maps the ids of entities to something (a name): an entry of
/// an entity the seat does not hold is left out.
pub const ID_MAP_KEYS: &[&str] = &["names"];

/// The keys of a list of journaled commands (`{command, params, ...}`).
pub const JOURNAL_KEYS: &[&str] = &["entries"];

/// The keys of a list of messages shown (`{text, to, recipients, ...}`).
pub const MESSAGE_KEYS: &[&str] = &["messages"];

/// The keys of parameters that name an entity where their spec does not say so (a parameter
/// typed `any`: `to` of `query.aim`, `from` and `to` of `nav.path`, `threat` of `query.cover`).
/// A parameter typed `entity` is always looked at, whatever its key.
pub const PARAM_KEYS: &[&str] = &[
    "entity",
    "who",
    "by",
    "for",
    "in",
    "from",
    "to",
    "target",
    "threat",
    "item",
    "container",
    "vehicle",
    "attacker",
    "treater",
    "as",
    "launcher",
    "other",
    "source",
];

/// Adds to a counter without ever wrapping.
fn count(slot: &mut u64, n: u64) {
    *slot = slot.saturating_add(n);
}

/// What a player seat does not hold of the entities that move ([`Knowledge::of`]), and so is
/// never answered of.
#[derive(Clone, Debug, PartialEq)]
pub struct Knowledge {
    /// The moving entities of the world the seat's client does not hold.
    unknown: BTreeSet<EntityId>,
    /// The characters the seat plays.
    owned: Vec<EntityId>,
    /// How far from its characters an entity came to be relevant to the seat, metres: for the
    /// sentence of a refusal.
    enter_m: f64,
}

/// What of a world decides what every seat holds, read once for the readings of a tick: the
/// entities that move ([`moving`]) and what hangs on what. It is out of date as soon as a
/// command changes the world.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KnowledgeIndex {
    /// The entities that move.
    movers: BTreeSet<EntityId>,
    /// The entities below each entity, in id order.
    children: BTreeMap<EntityId, Vec<EntityId>>,
}

impl KnowledgeIndex {
    /// Of `world`.
    pub fn of(world: &World) -> KnowledgeIndex {
        let mut children: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        for entity in world.entities() {
            if let Some(parent) = entity.parent {
                children.entry(parent).or_default().push(entity.id);
            }
        }
        KnowledgeIndex {
            movers: moving(world),
            children,
        }
    }
}

/// Where a value stands in a reply.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The reply itself.
    Top,
    /// The value of a field.
    Field,
    /// An element of a list.
    Element,
}

/// What a walk keeps of a field.
enum Kept {
    /// The value, as it was or cut down.
    Value(Value),
    /// A reference to an entity the seat does not hold: null.
    Null,
    /// Nothing: the field, the row or the count is left out.
    Nothing,
}

/// The reading a reply belongs to.
struct Context<'a> {
    method: &'a str,
    seat: u32,
    params: &'a Value,
    session: &'a Session,
}

impl Knowledge {
    /// What the seat does not hold, by the [`KnowledgeIndex`] of the world: every entity that moves
    /// that is neither relevant to the seat ([`crate::Server::relevant`], as of its last
    /// packet) nor its own (`owned`), nor hangs on one that is. `enter_m` is the radius within
    /// which an entity became relevant, for the sentences.
    pub fn of(
        index: &KnowledgeIndex,
        relevant: &[EntityId],
        owned: &[EntityId],
        enter_m: f64,
    ) -> Knowledge {
        let held = family(&index.children, relevant.iter().chain(owned).copied());
        Knowledge {
            unknown: index.movers.difference(&held).copied().collect(),
            owned: owned.to_vec(),
            enter_m,
        }
    }

    /// The same, reading `world` itself: for a host that answers a reading now and then.
    pub fn of_world(
        world: &World,
        relevant: &[EntityId],
        owned: &[EntityId],
        enter_m: f64,
    ) -> Knowledge {
        Knowledge::of(&KnowledgeIndex::of(world), relevant, owned, enter_m)
    }

    /// Whether the seat holds every entity that moves: no entity is filtered out of its
    /// readings (the messages for other characters still are).
    pub fn is_empty(&self) -> bool {
        self.unknown.is_empty()
    }

    /// The moving entities the seat does not hold, in id order.
    pub fn unknown(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.unknown.iter().copied()
    }

    /// The first parameter of `params` that names an entity the seat does not hold: its key
    /// and the entity. A parameter is looked at when its spec types it `entity`, or when its
    /// key is one of [`PARAM_KEYS`]; a number is an id, a string a name, as the engine reads
    /// them.
    fn named<'a>(
        &self,
        params: &'a Value,
        spec: Option<&CommandSpec>,
        world: &World,
    ) -> Option<(&'a str, EntityId)> {
        let Value::Object(fields) = params else {
            return None;
        };
        fields.iter().find_map(|(key, value)| {
            let names = spec
                .and_then(|spec| spec.param(key))
                .is_some_and(|param| param.ty == ParamType::Entity)
                || PARAM_KEYS.contains(&key.as_str());
            if !names {
                return None;
            }
            let id = match value {
                Value::Number(n) => n
                    .as_u64()
                    .map(EntityId)
                    .filter(|id| world.entity(*id).is_some())?,
                Value::String(name) => world.find(name).ok()?,
                _ => return None,
            };
            self.unknown.contains(&id).then_some((key.as_str(), id))
        })
    }

    /// Whether a reading of this seat may run: `Err` when a parameter names a moving entity
    /// the seat does not hold, with the sentence of the refusal, which names the command, the
    /// seat, the parameter and the way out.
    pub fn check_params(
        &self,
        method: &str,
        seat: u32,
        params: &Value,
        session: &Session,
    ) -> Result<(), String> {
        let Some((key, id)) = self.named(params, session.spec(method), session.current_world())
        else {
            return Ok(());
        };
        Err(format!(
            "{method}: refused for seat {seat}: `{key}` names entity {}, which is not known to \
             this seat: a player is answered only of the moving entities its client holds (its \
             own, and those that came within {} m of them); ask again when it is near, or ask \
             a game master",
            id.0, self.enter_m
        ))
    }

    /// The reply of a reading of this seat, cut down to what it holds: the rows, references,
    /// counts and sentences about what it does not hold, and the messages for other
    /// characters; `hidden` counts what was left out. `Err` when the reply is about an
    /// entity the seat does not hold: the sentence of the refusal. A ray that met one is
    /// answered as a ray that met nothing (`params` gives the length of a line that was
    /// blocked by nothing it knows).
    pub fn censor(
        &self,
        method: &str,
        seat: u32,
        reply: Value,
        params: &Value,
        session: &Session,
        hidden: &mut u64,
    ) -> Result<Value, String> {
        let ctx = Context {
            method,
            seat,
            params,
            session,
        };
        self.walk(reply, Place::Top, &ctx, hidden)
            .map(|kept| kept.unwrap_or(Value::Null))
    }

    fn walk(
        &self,
        value: Value,
        place: Place,
        ctx: &Context<'_>,
        hidden: &mut u64,
    ) -> Result<Option<Value>, String> {
        match value {
            Value::Array(items) => {
                let mut kept = Vec::with_capacity(items.len());
                for item in items {
                    if let Some(item) = self.walk(item, Place::Element, ctx, hidden)? {
                        kept.push(item);
                    }
                }
                Ok(Some(Value::Array(kept)))
            }
            Value::Object(fields) => self.object(fields, place, ctx, hidden),
            other => Ok(Some(other)),
        }
    }

    /// An object: left out whole when it is about an entity the seat does not hold; else its
    /// fields, each by its key.
    fn object(
        &self,
        fields: Map<String, Value>,
        place: Place,
        ctx: &Context<'_>,
        hidden: &mut u64,
    ) -> Result<Option<Value>, String> {
        if let Some(id) = self.subject(&fields) {
            if place == Place::Top {
                return self.about_unknown(&fields, id, ctx, hidden);
            }
            count(hidden, 1);
            return Ok(None);
        }
        let was_blocked = fields.contains_key("blocked_by");
        let mut out = Map::new();
        for (key, value) in fields {
            let kept = if ID_MAP_KEYS.contains(&key.as_str()) {
                Kept::Value(self.id_map(value))
            } else if JOURNAL_KEYS.contains(&key.as_str()) {
                Kept::Value(self.journal(value, ctx, hidden))
            } else if MESSAGE_KEYS.contains(&key.as_str()) {
                Kept::Value(self.messages(value, ctx, hidden)?)
            } else if !self.unknown.is_empty()
                && (counts_entities(&key, &value) || TEXT_KEYS.contains(&key.as_str()))
            {
                count(hidden, 1);
                Kept::Nothing
            } else if REFERENCE_KEYS.contains(&key.as_str()) && self.is_unknown(&value) {
                count(hidden, 1);
                Kept::Null
            } else if let Value::Array(items) = &value
                && REFERENCE_KEYS.contains(&key.as_str())
                && items.iter().all(|item| !item.is_object())
            {
                let ids: Vec<Value> = items
                    .iter()
                    .filter(|item| !self.is_unknown(item))
                    .cloned()
                    .collect();
                count(hidden, (items.len().saturating_sub(ids.len())) as u64);
                Kept::Value(Value::Array(ids))
            } else if POINT_OR_ENTITY_KEYS.contains(&key.as_str()) && self.is_unknown(&value) {
                count(hidden, 1);
                Kept::Null
            } else {
                match self.walk(value, Place::Field, ctx, hidden)? {
                    Some(value) => Kept::Value(value),
                    None => Kept::Nothing,
                }
            };
            match kept {
                Kept::Value(value) => {
                    out.insert(key, value);
                }
                Kept::Null => {
                    out.insert(key, Value::Null);
                }
                Kept::Nothing => {}
            }
        }
        // A line whose blocker was left out is clear, as far as the seat knows.
        if was_blocked
            && !out.contains_key("blocked_by")
            && out.get("clear") == Some(&Value::Bool(false))
        {
            out.insert("clear".to_owned(), Value::Bool(true));
            match line_length(ctx.params) {
                Some(length) => {
                    out.insert("distance_m".to_owned(), Value::from(length));
                }
                None => {
                    out.remove("distance_m");
                }
            }
        }
        Ok(Some(Value::Object(out)))
    }

    /// The entity an object is about, when the seat does not hold it: `id` with a `name`, or a
    /// key of [`SUBJECT_KEYS`] holding its id.
    fn subject(&self, fields: &Map<String, Value>) -> Option<EntityId> {
        if let Some(id) = fields.get("id").and_then(Value::as_u64).map(EntityId)
            && fields.contains_key("name")
            && self.unknown.contains(&id)
        {
            return Some(id);
        }
        fields.iter().find_map(|(key, value)| {
            if !SUBJECT_KEYS.contains(&key.as_str()) {
                return None;
            }
            let id = value.as_u64().map(EntityId)?;
            self.unknown.contains(&id).then_some(id)
        })
    }

    /// The reply itself is about entity `id`, which the seat does not hold. A ray that met it
    /// is a ray that met nothing; any other reading is refused, naming the way out.
    fn about_unknown(
        &self,
        fields: &Map<String, Value>,
        id: EntityId,
        ctx: &Context<'_>,
        hidden: &mut u64,
    ) -> Result<Option<Value>, String> {
        if fields.get("hit") == Some(&Value::Bool(true)) {
            count(hidden, 1);
            return Ok(Some(serde_json::json!({ "hit": false })));
        }
        Err(format!(
            "{}: refused for seat {}: it is about entity {}, which is not known to this seat: \
             a player is answered only of the moving entities its client holds (its own, and \
             those that came within {} m of them); ask again when it is near, or ask a game \
             master",
            ctx.method, ctx.seat, id.0, self.enter_m
        ))
    }

    /// Whether `value` is the id of an entity the seat does not hold.
    fn is_unknown(&self, value: &Value) -> bool {
        value
            .as_u64()
            .map(EntityId)
            .is_some_and(|id| self.unknown.contains(&id))
    }

    /// An object that maps ids to something, without the ids the seat does not hold.
    fn id_map(&self, value: Value) -> Value {
        let Value::Object(map) = value else {
            return value;
        };
        let kept: Map<String, Value> = map
            .into_iter()
            .filter(|(key, _)| {
                !key.parse::<u64>()
                    .is_ok_and(|id| self.unknown.contains(&EntityId(id)))
            })
            .collect();
        Value::Object(kept)
    }

    /// A list of journaled commands: for a player, only the commands it could send itself,
    /// and that name nothing it does not hold.
    fn journal(&self, value: Value, ctx: &Context<'_>, hidden: &mut u64) -> Value {
        let Value::Array(entries) = value else {
            return value;
        };
        let world = ctx.session.current_world();
        let kept: Vec<Value> = entries
            .into_iter()
            .filter(|entry| {
                let Value::Object(fields) = entry else {
                    return true;
                };
                let (Some(command), Some(params)) = (
                    fields.get("command").and_then(Value::as_str),
                    fields.get("params"),
                ) else {
                    return true;
                };
                let Some(spec) = ctx.session.spec(command) else {
                    count(hidden, 1);
                    return false;
                };
                let kept = matches!(spec.right(), Right::Anyone | Right::Own)
                    && self.named(params, Some(spec), world).is_none();
                if !kept {
                    count(hidden, 1);
                }
                kept
            })
            .collect();
        Value::Array(kept)
    }

    /// A list of messages shown: one for other characters than the seat's is left out (one
    /// for nobody in particular is everybody's), and the rest is cut down like any row.
    fn messages(&self, value: Value, ctx: &Context<'_>, hidden: &mut u64) -> Result<Value, String> {
        let Value::Array(items) = value else {
            return Ok(value);
        };
        let mut kept = Vec::with_capacity(items.len());
        for item in items {
            let for_the_seat = item
                .get("recipients")
                .and_then(Value::as_array)
                .is_none_or(|ids| {
                    ids.iter().any(|id| {
                        id.as_u64()
                            .map(EntityId)
                            .is_some_and(|id| self.owned.contains(&id))
                    })
                });
            if !for_the_seat {
                count(hidden, 1);
                continue;
            }
            if let Some(item) = self.walk(item, Place::Element, ctx, hidden)? {
                kept.push(item);
            }
        }
        Ok(Value::Array(kept))
    }
}

/// Whether the field `key` with `value` counts or sizes entities the seat may not know: a
/// number or a boolean under a key of [`COUNT_KEYS`], or a list of the teams of `gm.overview`
/// (rows with `alive`), which count everyone.
fn counts_entities(key: &str, value: &Value) -> bool {
    if matches!(value, Value::Number(_) | Value::Bool(_)) && COUNT_KEYS.contains(&key) {
        return true;
    }
    LIST_AGGREGATE_KEYS.contains(&key)
        && value.as_array().is_some_and(|rows| {
            rows.iter()
                .any(|row| row.as_object().is_some_and(|row| row.contains_key("alive")))
        })
}

/// The length in metres of the line `from`–`to` of the parameters, when both are points.
fn line_length(params: &Value) -> Option<f64> {
    let point = |name: &str| -> Option<[f64; 3]> {
        let items = params.get(name)?.as_array()?;
        let mut out = [0.0; 3];
        for (slot, item) in out.iter_mut().zip(items.iter().take(3)) {
            *slot = item.as_f64()?;
        }
        (items.len() == 3 && out.iter().all(|v| v.is_finite())).then_some(out)
    };
    let (from, to) = (point("from")?, point("to")?);
    let squared: f64 = from
        .iter()
        .zip(to.iter())
        .map(|(a, b)| (a - b) * (a - b))
        .sum();
    Some(squared.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_engine::example_world;
    use gamecraft_math::Rng;
    use gamecraft_world::{Body, Character, Component, EntityDraft, Shape, ShapeKind};
    use serde_json::json;

    /// A session of the example world: entity 1 `Crate` (a solid box), 2 `Oak` and 3 `Scout`
    /// (a character, so an entity that moves).
    fn session() -> Session {
        Session::new(example_world())
    }

    /// What a seat that holds no character does not know there.
    fn scout_unknown() -> Knowledge {
        Knowledge {
            unknown: BTreeSet::from([EntityId(3)]),
            owned: Vec::new(),
            enter_m: 1000.0,
        }
    }

    /// Cuts `reply` to `knowledge`'s seat 7, and says how much was left out.
    fn cut(
        knowledge: &Knowledge,
        method: &str,
        reply: Value,
        params: Value,
    ) -> (Result<Value, String>, u64) {
        let session = session();
        let mut hidden = 0;
        let out = knowledge.censor(method, 7, reply, &params, &session, &mut hidden);
        (out, hidden)
    }

    fn refused(method: &str, params: Value) -> String {
        scout_unknown()
            .check_params(method, 7, &params, &session())
            .expect_err("refused")
    }

    #[test]
    fn a_seat_holds_what_does_not_move_its_own_the_relevant_and_what_hangs_on_them() {
        let mut world = World::new("knowledge", 1);
        let add = |world: &mut World, name: &str, at: [f64; 3], components: Vec<Component>| {
            world
                .add_entity(EntityDraft {
                    name: name.to_owned(),
                    position: at,
                    components,
                    ..EntityDraft::default()
                })
                .unwrap()
        };
        let character = || vec![Component::Character(Character::default())];
        let box_ = || {
            vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.0; 3],
                ..Shape::default()
            })]
        };
        let mut body = box_();
        body.push(Component::Body(Body::default()));
        let ana = add(&mut world, "ana", [0.0, 0.0, 0.0], character());
        let ben = add(&mut world, "ben", [2000.0, 0.0, 0.0], character());
        let barrel = add(&mut world, "barrel", [5.0, 0.0, 0.0], body);
        let lid = world
            .add_entity_under(
                EntityDraft {
                    name: "lid".to_owned(),
                    position: [5.0, 1.0, 0.0],
                    components: Vec::new(),
                    ..EntityDraft::default()
                },
                barrel,
            )
            .unwrap();
        // A solid that does not move, far away: everybody's, it is in the static document.
        add(&mut world, "far crate", [2000.0, 0.0, 5.0], box_());
        assert_eq!(moving(&world), BTreeSet::from([ana, ben, barrel, lid]));

        let none = Knowledge::of_world(&world, &[], &[], 1000.0);
        assert_eq!(
            none.unknown().collect::<Vec<_>>(),
            vec![ana, ben, barrel, lid]
        );
        // What is relevant, and what hangs on it, is held.
        let near = Knowledge::of_world(&world, &[barrel], &[], 1000.0);
        assert_eq!(near.unknown().collect::<Vec<_>>(), vec![ana, ben]);
        // Its own characters too.
        let own = Knowledge::of_world(&world, &[], &[ana, ben], 1000.0);
        assert_eq!(own.unknown().collect::<Vec<_>>(), vec![barrel, lid]);
        assert!(Knowledge::of_world(&world, &[barrel], &[ana, ben], 1000.0).is_empty());
        assert!(!near.is_empty());
        // The server reads the world once for the readings of a tick and asks per seat.
        let index = KnowledgeIndex::of(&world);
        assert_eq!(Knowledge::of(&index, &[], &[], 1000.0), none);
        assert_eq!(Knowledge::of(&index, &[barrel], &[], 1000.0), near);
        // Everything that is not held is a mover: nothing that stands still is ever unknown.
        for id in none.unknown() {
            let entity = world.entity(id).unwrap();
            assert!(
                entity.character().is_some() || entity.body().is_some() || entity.parent.is_some()
            );
        }
    }

    #[test]
    fn a_reading_that_names_what_the_seat_does_not_hold_is_refused_naming_the_way_out() {
        // By id and by name, for a parameter typed `entity`.
        for params in [
            json!({"id": 3}),
            json!({"id": "Scout"}),
            json!({"id": "scout"}),
        ] {
            let sentence = refused("entity.get", params);
            assert!(
                sentence.starts_with(
                    "entity.get: refused for seat 7: `id` names entity 3, which \
                                      is not known to this seat"
                ),
                "{sentence}"
            );
            assert!(sentence.contains("came within 1000 m"), "{sentence}");
            assert!(sentence.contains("ask a game master"), "{sentence}");
        }
        // For one typed `any`, by its key.
        let sentence = refused(
            "nav.path",
            json!({"from": [0, 0, 0], "to": 3, "agent": {"radius_m": 0.3}}),
        );
        assert!(
            sentence.starts_with("nav.path: refused for seat 7: `to` names entity 3"),
            "{sentence}"
        );
        // What does not move, an id that is no entity, a point and another key: the engine's.
        for params in [
            json!({"id": "Crate"}),
            json!({"id": 1}),
            json!({"id": 99}),
            json!({"id": null}),
            json!({"id": [3]}),
        ] {
            assert!(
                scout_unknown()
                    .check_params("entity.get", 7, &params, &session())
                    .is_ok(),
                "{params}"
            );
        }
        assert!(
            scout_unknown()
                .check_params(
                    "nav.path",
                    7,
                    &json!({"from": [3, 0, 3], "to": [0, 3, 0]}),
                    &session()
                )
                .is_ok()
        );
        // A seat that holds the character asks for it.
        let own = Knowledge {
            unknown: BTreeSet::new(),
            owned: vec![EntityId(3)],
            enter_m: 1000.0,
        };
        assert!(
            own.check_params("entity.get", 7, &json!({"id": 3}), &session())
                .is_ok()
        );
    }

    #[test]
    fn a_list_leaves_out_the_rows_of_what_the_seat_does_not_hold_and_what_counts_them() {
        let knowledge = scout_unknown();
        // `entity.find`: the rows and the total.
        let (found, hidden) = cut(
            &knowledge,
            "entity.find",
            json!({
                "total": 3,
                "entities": [
                    {"id": 1, "name": "Crate", "position": [-6.0, 0.0, 4.0], "components": ["shape"]},
                    {"id": 3, "name": "Scout", "position": [0.0, 0.0, 0.0], "components": ["character"], "distance_m": 0.0},
                    {"id": 2, "name": "Oak", "position": [8.0, 0.0, -10.0], "components": ["plant"]}
                ]
            }),
            json!({"component": "character"}),
        );
        assert_eq!(
            found.unwrap(),
            json!({"entities": [
                {"id": 1, "name": "Crate", "position": [-6.0, 0.0, 4.0], "components": ["shape"]},
                {"id": 2, "name": "Oak", "position": [8.0, 0.0, -10.0], "components": ["plant"]}
            ]})
        );
        assert_eq!(hidden, 2);
        // `sim.state`: every list by the key its rows name their entity with.
        let (state, hidden) = cut(
            &knowledge,
            "sim.state",
            json!({
                "playing": true, "tick": 3, "time_s": 0.05,
                "characters": [
                    {"id": 3, "name": "Scout", "position": [0.0, 0.0, 0.0], "health": {"current": 100.0}}
                ],
                "vehicles": [{"entity": 3, "speed_mps": 1.0, "wheels": []}],
                "doors": [{"entity": 2, "open": false, "asked_by": 3, "held_by": null}],
                "bodies": [{"entity": 3, "position": [0.0, 0.0, 0.0], "sleeping": false}],
                "projectiles": [
                    {"id": 3, "shooter": 1, "position": [1.0, 1.0, 0.0], "velocity": [1.0, 0.0, 0.0]},
                    {"id": 9, "shooter": 3, "position": [2.0, 1.0, 0.0], "velocity": [1.0, 0.0, 0.0]}
                ],
                "loose_items": [{"item": 4, "who": 3, "ticks": 1, "speed_mps": 1.0}],
                "inputs": [{"entity": 3, "forward": 1.0}],
                "problems": ["entity 3 (Scout): its collider could not be built"],
                "work": {"awake_bodies": 3, "contact_pairs": 3}
            }),
            json!({}),
        );
        assert_eq!(
            state.unwrap(),
            json!({
                "playing": true, "tick": 3, "time_s": 0.05,
                "characters": [],
                "vehicles": [],
                "doors": [{"entity": 2, "open": false, "asked_by": null, "held_by": null}],
                "bodies": [],
                // A projectile's own id is no entity: only its shooter says whose it is.
                "projectiles": [
                    {"id": 3, "shooter": 1, "position": [1.0, 1.0, 0.0], "velocity": [1.0, 0.0, 0.0]}
                ],
                "loose_items": [],
                "inputs": [],
                "work": {"awake_bodies": 3, "contact_pairs": 3}
            }),
            "hidden {hidden}"
        );
        // `world.inspect`: the count, the truncation and a prefab's instances.
        let (inspected, _) = cut(
            &knowledge,
            "world.inspect",
            json!({
                "name": "Example valley", "entity_count": 3, "truncated": false,
                "trigger_count": 1,
                "entities": [
                    {"id": 1, "name": "Crate", "position": [-6.0, 0.0, 4.0], "rotation_y_deg": 0.0, "scale": 1, "components": []},
                    {"id": 3, "name": "Scout", "position": [0.0, 0.0, 0.0], "rotation_y_deg": 0.0, "scale": 1, "components": []}
                ],
                "prefabs": [{"id": "marker", "name": "Marker", "components": [], "children": [], "instances": [1, 3], "instance_count": 2}]
            }),
            json!({}),
        );
        assert_eq!(
            inspected.unwrap(),
            json!({
                "name": "Example valley", "trigger_count": 1,
                "entities": [
                    {"id": 1, "name": "Crate", "position": [-6.0, 0.0, 4.0], "rotation_y_deg": 0.0, "scale": 1, "components": []}
                ],
                "prefabs": [{"id": "marker", "name": "Marker", "components": [], "children": [], "instances": [1]}]
            })
        );
        // `gm.overview`: the characters, the teams that count everyone, the names and the
        // count of projectiles in flight.
        let (overview, _) = cut(
            &knowledge,
            "gm.overview",
            json!({
                "playing": true, "tick": 3,
                "characters": [
                    {"id": 1, "name": "Crate", "team": null, "position": [0.0, 0.0, 0.0], "sees": [3], "target": 3},
                    {"id": 3, "name": "Scout", "team": "red", "position": [0.0, 0.0, 0.0], "sees": []}
                ],
                "characters_omitted": 0,
                "teams": [{"team": "red", "alive": 1, "down": 0}],
                "events": [
                    {"tick": 1, "event": "hit", "who": 3, "target": 1},
                    {"tick": 2, "event": "time", "time_of_day_h": 12.0}
                ],
                "names": {"1": "Crate", "3": "Scout"},
                "projectiles": 2,
                "vars": {"score": 3}
            }),
            json!({}),
        );
        assert_eq!(
            overview.unwrap(),
            json!({
                "playing": true, "tick": 3,
                "characters": [
                    {"id": 1, "name": "Crate", "team": null, "position": [0.0, 0.0, 0.0], "sees": [], "target": null}
                ],
                "events": [{"tick": 2, "event": "time", "time_of_day_h": 12.0}],
                "names": {"1": "Crate"},
                "vars": {"score": 3}
            })
        );
        // `gm.characters`: the ask that names a character the seat does not hold runs, and its
        // answer has no row of it and names it nowhere else.
        let asked = json!({"ids": [1, 3], "sees": true});
        assert_eq!(
            knowledge.check_params("gm.characters", 7, &asked, &session()),
            Ok(())
        );
        let (rows, _) = cut(
            &knowledge,
            "gm.characters",
            json!({
                "playing": true, "tick": 3,
                "characters": [
                    {"id": 1, "name": "Crate", "team": null, "position": [0.0, 0.0, 0.0], "sees": [3], "target": 3},
                    {"id": 3, "name": "Scout", "team": "red", "position": [0.0, 0.0, 0.0], "sees": [1]}
                ]
            }),
            asked,
        );
        assert_eq!(
            rows.unwrap(),
            json!({
                "playing": true, "tick": 3,
                "characters": [
                    {"id": 1, "name": "Crate", "team": null, "position": [0.0, 0.0, 0.0], "sees": [], "target": null}
                ]
            })
        );
    }

    #[test]
    fn a_reference_becomes_null_and_the_record_stays() {
        let knowledge = scout_unknown();
        let (reply, hidden) = cut(
            &knowledge,
            "entity.get",
            json!({
                "id": 1, "name": "Crate", "position": [0.0, 0.0, 0.0], "tick": 3,
                "parent": 3, "children": [3, 2], "downed_by": 3, "face_entity": 3,
                "sees": [3], "held_by": 3, "vehicle": 3,
                "occupant": 3, "waits_for": 3, "blockers": [3, 1],
                "light": {"on": false, "lumens": 76},
                "behaviour": {"state": "engage", "target": 3, "waypoint": [0.0, 0.0, 0.0]},
                "seated": {"vehicle": 3, "seat": "driver", "role": "driver", "weapons": true},
                "nav.held": {"since_s": 1.0, "by": {"id": 3, "name": "Scout"}, "tries": 2},
                "treating": {"treater": 3, "zone": "left_arm", "left_s": 2.0},
                "inventory": {"entity": 1, "slots": [{"name": "main", "items": [{"id": 5, "name": "Rifle"}]}]}
            }),
            json!({"id": 1}),
        );
        assert_eq!(
            reply.unwrap(),
            json!({
                "id": 1, "name": "Crate", "position": [0.0, 0.0, 0.0], "tick": 3,
                "parent": null, "children": [2], "downed_by": null, "face_entity": null,
                "sees": [], "held_by": null, "vehicle": null,
                "occupant": null, "waits_for": null, "blockers": [1],
                // A light that is off is no entity.
                "light": {"on": false, "lumens": 76},
                "behaviour": {"state": "engage", "target": null, "waypoint": [0.0, 0.0, 0.0]},
                "seated": {"vehicle": null, "seat": "driver", "role": "driver", "weapons": true},
                "treating": {"treater": null, "zone": "left_arm", "left_s": 2.0},
                "inventory": {"entity": 1, "slots": [{"name": "main", "items": [{"id": 5, "name": "Rifle"}]}]},
                // A record of it under another key is left out whole.
                "nav.held": {"since_s": 1.0, "tries": 2}
            })
        );
        assert_eq!(hidden, 14);
    }

    #[test]
    fn a_point_is_never_taken_for_an_id() {
        let knowledge = scout_unknown();
        let (reply, hidden) = cut(
            &knowledge,
            "nav.path",
            json!({
                "ok": true,
                "points": [[3.0, 0.0, 3.0], [0.0, 3.0, 0.0]],
                "links": [{"kind": "ladder", "at": [3, 0, 3], "from": [3, 0, 3], "to": [3, 3, 0], "entity": null}],
                "walk": {"to": [3, 0, 0], "corner": [3, 3, 3], "corners": 3},
                "query": {"target": [3, 0, 0], "threat": [3, 3, 3], "from": [3, 0, 3], "to": [3, 3, 3]}
            }),
            json!({"from": [0, 0, 0], "to": [3, 3, 3]}),
        );
        assert_eq!(
            reply.unwrap(),
            json!({
                "ok": true,
                "points": [[3.0, 0.0, 3.0], [0.0, 3.0, 0.0]],
                "links": [{"kind": "ladder", "at": [3, 0, 3], "from": [3, 0, 3], "to": [3, 3, 0], "entity": null}],
                "walk": {"to": [3, 0, 0], "corner": [3, 3, 3], "corners": 3},
                "query": {"target": [3, 0, 0], "threat": [3, 3, 3], "from": [3, 0, 3], "to": [3, 3, 3]}
            })
        );
        assert_eq!(hidden, 0);
        // One whole number under such a key is an entity. `from` and `to` are never looked
        // at in a reply: here they are a way to go and a height, not entities.
        let (reply, hidden) = cut(
            &knowledge,
            "ai.inspect",
            json!({"entity": 1, "drive": {"to": 3, "target": 3}, "zones": [{"from": 3, "to": 3}]}),
            json!({"entity": 1}),
        );
        assert_eq!(
            reply.unwrap(),
            json!({"entity": 1, "drive": {"to": 3, "target": null}, "zones": [{"from": 3, "to": 3}]})
        );
        assert_eq!(hidden, 1);
    }

    #[test]
    fn a_ray_that_met_what_the_seat_does_not_hold_met_nothing() {
        let knowledge = scout_unknown();
        // A raycast: the character two kilometres off is not there, as far as the seat knows.
        let (reply, hidden) = cut(
            &knowledge,
            "query.raycast",
            json!({
                "hit": true, "kind": "character", "entity": 3, "name": "Scout", "solid": false,
                "point": [1999.6, 1.0, 0.0], "normal": [-1.0, 0.0, 0.0], "distance_m": 1999.6,
                "visibility": 1.0
            }),
            json!({"origin": [0, 1, 0], "direction": [1, 0, 0], "max_m": 3000}),
        );
        assert_eq!(reply.unwrap(), json!({"hit": false}));
        assert_eq!(hidden, 1);
        // The terrain and a solid are answered as they are: the world is still measured.
        for hit in [
            json!({"hit": false, "leaves": [], "visibility": 1.0}),
            json!({"hit": true, "kind": "terrain", "point": [0.0, 0.0, 0.0], "normal": [0.0, 1.0, 0.0], "distance_m": 1.0}),
            json!({"hit": true, "kind": "entity", "entity": 1, "name": "Crate", "solid": true, "point": [-5.5, 0.5, 4.0], "normal": [1.0, 0.0, 0.0], "distance_m": 0.5}),
            json!({"hit": true, "kind": "entity", "entity": 0, "name": "", "solid": false, "point": [0.0, 0.0, 0.0], "normal": [0.0, 1.0, 0.0], "distance_m": 1.0}),
        ] {
            let (reply, hidden) = cut(&knowledge, "query.raycast", hit.clone(), json!({}));
            assert_eq!(reply.unwrap(), hit);
            assert_eq!(hidden, 0);
        }
        // A line of sight: blocked by what it does not hold is clear, as long as the line.
        let (reply, hidden) = cut(
            &knowledge,
            "query.line_of_sight",
            json!({
                "clear": false, "distance_m": 1999.6, "visibility": 1.0, "under_water_m": 0.0,
                "water": [],
                "blocked_by": {"kind": "character", "entity": 3, "name": "Scout", "point": [1999.6, 1.0, 0.0], "distance_m": 1999.6}
            }),
            json!({"from": [0, 1, 0], "to": [3000, 1, 0]}),
        );
        assert_eq!(
            reply.unwrap(),
            json!({"clear": true, "distance_m": 3000.0, "visibility": 1.0, "under_water_m": 0.0, "water": []})
        );
        assert_eq!(hidden, 1);
        // Without the line's ends in the parameters the length is not told either.
        let (reply, _) = cut(
            &knowledge,
            "query.line_of_sight",
            json!({"clear": false, "distance_m": 10.0, "blocked_by": {"kind": "body", "entity": 3, "point": [0.0, 0.0, 0.0], "distance_m": 10.0}}),
            json!({}),
        );
        assert_eq!(reply.unwrap(), json!({"clear": true}));
        // Blocked by the terrain, or by a solid the seat holds: as it is.
        let blocked = json!({
            "clear": false, "distance_m": 900.0, "visibility": 1.0, "under_water_m": 0.0, "water": [],
            "blocked_by": {"kind": "entity", "entity": 1, "name": "Crate", "point": [-6.0, 1.0, 4.0], "distance_m": 900.0}
        });
        let (reply, hidden) = cut(
            &knowledge,
            "query.line_of_sight",
            blocked.clone(),
            json!({"from": [0, 1, 0], "to": [3000, 1, 0]}),
        );
        assert_eq!(reply.unwrap(), blocked);
        assert_eq!(hidden, 0);
        // An overlap lists only what the seat holds; the ground is still told.
        let (reply, _) = cut(
            &knowledge,
            "query.overlap",
            json!({"entities": [{"id": 1, "name": "Crate", "kind": "solid"}, {"id": 3, "name": "Scout", "kind": "character"}], "terrain": true}),
            json!({}),
        );
        assert_eq!(
            reply.unwrap(),
            json!({"entities": [{"id": 1, "name": "Crate", "kind": "solid"}], "terrain": true})
        );
    }

    #[test]
    fn the_reply_itself_about_what_the_seat_does_not_hold_is_refused() {
        let knowledge = scout_unknown();
        for (method, reply) in [
            (
                "entity.get",
                json!({"id": 3, "name": "Scout", "position": [0.0, 0.0, 0.0]}),
            ),
            ("ai.inspect", json!({"entity": 3, "drive": null})),
            ("query.contacts", json!({"entity": 3, "contacts": []})),
            (
                "task.inspect",
                json!({"id": 3, "name": "Scout", "state": "moving"}),
            ),
        ] {
            let (reply, _) = cut(&knowledge, method, reply, json!({}));
            let sentence = reply.expect_err(method);
            assert!(
                sentence.starts_with(&format!(
                    "{method}: refused for seat 7: it is about entity 3, which is not known to \
                     this seat"
                )),
                "{sentence}"
            );
        }
        // The same shapes about what it holds are its.
        for (method, reply) in [
            (
                "entity.get",
                json!({"id": 1, "name": "Crate", "position": [0.0, 0.0, 0.0]}),
            ),
            ("entity.get", json!({"id": 2, "name": "Oak", "parent": 3})),
            ("query.overlap", json!({"entities": [], "terrain": false})),
        ] {
            let (cut_reply, _) = cut(&knowledge, method, reply.clone(), json!({}));
            let cut_reply = cut_reply.unwrap();
            if method == "entity.get" && reply["id"] == json!(2) {
                assert_eq!(cut_reply["parent"], json!(null));
            } else {
                assert_eq!(cut_reply, reply);
            }
        }
    }

    #[test]
    fn a_journal_keeps_what_the_seat_could_have_sent_and_a_message_what_is_for_it() {
        let knowledge = scout_unknown();
        let (reply, hidden) = cut(
            &knowledge,
            "journal.get",
            json!({
                "recording": true, "world": "Example valley", "entry_count": 5, "matched": 5,
                "entries": [
                    {"index": 0, "tick": 1, "command": "entity.add", "params": {"name": "far one", "position": [2000.0, 0.0, 0.0]}, "hash": "00"},
                    {"index": 1, "tick": 2, "command": "sim.input", "params": {"entity": 3, "forward": 1.0}, "hash": "01"},
                    {"index": 2, "tick": 3, "command": "sim.input", "params": {"entity": 1, "forward": 1.0}, "hash": "02"},
                    {"index": 3, "tick": 4, "command": "body.put_down", "params": {"entity": 3}, "hash": "03"},
                    {"index": 4, "tick": 5, "hash": "04"}
                ],
                "final": {"tick": 5, "hash": "04"}, "truncated": false
            }),
            json!({}),
        );
        assert_eq!(
            reply.unwrap(),
            json!({
                "recording": true, "world": "Example valley",
                "entries": [
                    {"index": 2, "tick": 3, "command": "sim.input", "params": {"entity": 1, "forward": 1.0}, "hash": "02"},
                    {"index": 4, "tick": 5, "hash": "04"}
                ],
                "final": {"tick": 5, "hash": "04"}
            }),
            "hidden {hidden}"
        );
        // Messages: one for other characters is not the seat's, even in its words.
        let other = Knowledge {
            unknown: BTreeSet::new(),
            owned: vec![EntityId(1)],
            enter_m: 1000.0,
        };
        let (reply, hidden) = cut(
            &other,
            "sim.state",
            json!({"messages": [
                {"text": "To the hearth", "to": null, "recipients": null, "shown_at_s": 0.0, "until_s": 5.0},
                {"text": "Flank left", "to": 3, "recipients": [3], "shown_at_s": 0.0, "until_s": 5.0},
                {"text": "Keepers, to the hearth", "to": "tag:player", "recipients": [1, 3], "shown_at_s": 0.0, "until_s": 5.0},
                {"text": "Nobody", "recipients": [], "shown_at_s": 0.0, "until_s": 5.0}
            ]}),
            json!({}),
        );
        assert_eq!(
            reply.unwrap(),
            json!({"messages": [
                {"text": "To the hearth", "to": null, "recipients": null, "shown_at_s": 0.0, "until_s": 5.0},
                {"text": "Keepers, to the hearth", "to": "tag:player", "recipients": [1, 3], "shown_at_s": 0.0, "until_s": 5.0}
            ]}),
            "hidden {hidden}"
        );
        assert_eq!(hidden, 2);
    }

    #[test]
    fn what_the_seat_holds_whole_changes_nothing() {
        let session = session();
        let all = Knowledge::of_world(
            session.current_world(),
            &[EntityId(3)],
            &[EntityId(3)],
            1000.0,
        );
        assert!(all.is_empty());
        let reply = json!({
            "total": 3, "truncated": false, "entities": [{"id": 3, "name": "Scout", "parent": 3}],
            "teams": [{"team": "red", "alive": 1}], "problems": ["nothing"], "hit": true,
            "blocked_by": {"entity": 3},
            "messages": [{"text": "x", "recipients": [3]}, {"text": "all", "recipients": null}]
        });
        let mut hidden = 0;
        let cut = all
            .censor(
                "entity.get",
                7,
                reply.clone(),
                &json!({}),
                &session,
                &mut hidden,
            )
            .unwrap();
        assert_eq!(cut, reply);
        assert_eq!(hidden, 0);
    }

    #[test]
    fn hostile_json_is_cut_or_refused_and_never_panics() {
        let keys = [
            "id",
            "name",
            "entity",
            "total",
            "hit",
            "blocked_by",
            "clear",
            "distance_m",
            "children",
            "names",
            "entries",
            "command",
            "params",
            "messages",
            "recipients",
            "tick",
            "position",
            "teams",
            "alive",
            "from",
            "to",
            "target",
            "who",
            "sees",
            "sim.input",
            "entity.get",
            "list",
        ];
        fn random(rng: &mut Rng, keys: &[&str], depth: u64) -> Value {
            match rng.below(if depth == 0 { 4 } else { 6 }) {
                0 => Value::Null,
                1 => Value::Bool(rng.below(2) == 0),
                2 => Value::from(rng.below(6)),
                3 => Value::from(rng.range(-10.0, 10.0)),
                4 => Value::Array(
                    (0..rng.below(4))
                        .map(|_| random(rng, keys, depth - 1))
                        .collect(),
                ),
                _ => Value::Object(
                    (0..rng.below(5))
                        .map(|_| {
                            let key =
                                keys[usize::try_from(rng.below(keys.len() as u64)).unwrap_or(0)];
                            (key.to_owned(), random(rng, keys, depth - 1))
                        })
                        .collect(),
                ),
            }
        }
        let session = session();
        let knowledge = Knowledge::of_world(session.current_world(), &[], &[], 1000.0);
        for seed in 0..40 {
            let mut rng = Rng::new(seed);
            for _ in 0..200 {
                let reply = random(&mut rng, &keys, 4);
                let params = random(&mut rng, &keys, 3);
                let mut hidden = 0;
                let cut = knowledge.censor(
                    "entity.get",
                    u32::MAX,
                    reply.clone(),
                    &params,
                    &session,
                    &mut hidden,
                );
                let mut again = 0;
                let twice =
                    knowledge.censor("entity.get", u32::MAX, reply, &params, &session, &mut again);
                match (cut, twice) {
                    (Ok(a), Ok(b)) => assert_eq!(a, b),
                    (Err(a), Err(b)) => assert_eq!(a, b),
                    (a, b) => panic!("{a:?} then {b:?}"),
                }
                assert_eq!(hidden, again);
                let _ = knowledge.check_params("entity.get", u32::MAX, &params, &session);
                let _ = knowledge.check_params("nav.path", u32::MAX, &params, &session);
            }
        }
    }

    /// A body that fell out of a seat's sight is nothing to it: the row `sim.state` gives
    /// of it, with the fall and where it lies, is left out, and `entity.get` of it is
    /// refused; the same answers about a body the seat holds keep the fall whole.
    #[test]
    fn a_body_that_fell_out_of_the_seat_s_sight_tells_it_nothing() {
        // The example world's scout falls when it goes down; the session plays until it rests.
        let mut world = example_world();
        let scout = world
            .entities()
            .find(|e| e.character().is_some())
            .expect("the scout")
            .id;
        *world
            .entity_mut(scout)
            .expect("the scout")
            .character_mut()
            .expect("a character") = Character::falling();
        let mut playing = Session::new(world);
        playing.run("sim.start", &json!({})).unwrap();
        playing
            .run(
                "entity.set_component",
                &json!({"id": scout.0, "component": {"type": "health", "max": 100, "current": 0}}),
            )
            .unwrap();
        playing.run("sim.step", &json!({"ticks": 400})).unwrap();
        let resting = playing
            .live()
            .and_then(|sim| sim.fallen(scout))
            .is_some_and(|fallen| fallen.stage == gamecraft_sim::collapse::FallStage::Resting);
        assert!(resting, "the scout lies at rest");
        let state = playing.run("sim.state", &json!({})).unwrap();
        let row = state["characters"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == json!(scout.0)))
            .expect("the scout's row");
        assert!(
            row.get("fallen").is_some_and(|fallen| !fallen.is_null()),
            "a row of a fallen body says so: {row}"
        );
        // A seat that does not hold the scout: its row is gone, and nothing of the fall stays.
        let knowledge = Knowledge {
            unknown: BTreeSet::from([scout]),
            owned: Vec::new(),
            enter_m: 50.0,
        };
        let (cut_state, hidden) = cut(&knowledge, "sim.state", state, json!({}));
        let cut_state = cut_state.unwrap();
        assert!(
            cut_state["characters"]
                .as_array()
                .is_none_or(|rows| rows.iter().all(|row| row["id"] != json!(scout.0))),
            "{cut_state}"
        );
        assert!(hidden > 0);
        assert!(
            !cut_state.to_string().contains("\"fallen\""),
            "nothing of the fall: {cut_state}"
        );
        let get = playing.run("entity.get", &json!({"id": scout.0})).unwrap();
        assert!(get.get("fallen").is_some_and(|fallen| !fallen.is_null()));
        let (refused, _) = cut(&knowledge, "entity.get", get, json!({"id": scout.0}));
        let sentence = refused.expect_err("refused");
        assert!(
            sentence.contains("which is not known to this seat"),
            "{sentence}"
        );
    }
}
