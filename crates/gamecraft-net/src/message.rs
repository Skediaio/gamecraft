//! The messages of the reliable channel, as JSON (`docs/design/networking.md`, *What
//! travels*).
//!
//! They are rare and must arrive, so they are written for a person and an agent to read, not
//! for size:
//!
//! - a client's **request**, `{"request": {"id", "method", "params"}}`: a command of the
//!   control protocol for the server's session, answered by a **reply**,
//!   `{"reply": {"id", "ok", "result" | "error"}}`;
//! - an **edit of the document**, `{"doc": {"journal", "command", "next_entity_id",
//!   "entities", "environment", "scenario", "soils", "soil", "terrain"}}`: what one journaled
//!   command, or the ticks since the last edit, changed of what every client holds (the
//!   entities that do not move, the environment, the scenario's variables and objectives,
//!   whole when one changed, the soils the world knows, the soil layer's samples that
//!   moved: a dig, a dump, a rut, and the terrain's strokes: a bump a game master raised),
//!   as records (`[id, entity]`, or `[id, null]` for one that is gone), as samples
//!   ([`SoilEdit`]) and as strokes ([`TerrainChange`]);
//! - the **records** of moving entities, `{"records": [[id, entity | null], ...]}`: the
//!   document record of an entity that moves travels to a client with its first replica and
//!   leaves with it, without its pose, which the replicas carry;
//! - a **notice**, `{"notice": {until_tick, shown_at_s, until_s, text, key?, args?, to,
//!   recipients, role?}}`: a line shown to the players (`message.show`, by a game master, a
//!   trigger or a script), to each seat it is for ([`Notice`]). A message on the HUD must not
//!   be lost, so it takes the channel the design gives what must arrive, and arrives exactly
//!   once;
//! - a seat's **role**, `{"seat": {id, role, entities}}`: what the server tells a seat the
//!   moment the host changes its role ([`SeatChange`]);
//! - a client's **resident cells**, `{"resident": {cell_m, cells, drop_rest}}`: the cells
//!   whose records it keeps, all of them each time they change, and, at its join and when it
//!   first says where it looks, whether it makes its whole document a view of them first
//!   ([`ResidentCells`]).
//!
//! What a tool or a body holds travels in its record, as its `load` component: a digging
//! bucket's record goes again each time what it holds changed.

use std::collections::BTreeMap;

use gamecraft_engine::{Keyed, Recipient};
use gamecraft_project::cells::{CELL_SIZE_MAX_M, CELL_SIZE_MIN_M, Cell, MAX_AREA_CELLS};
use gamecraft_world::{
    Entity, EntityId, Environment, Objective, PaintRule, SoilEntry, SoilSample, Terrain,
    TerrainEdit, TerrainLayer, TerrainSource, VarValue,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::NetError;
use crate::control::Role;
use crate::fall::{FallWord, falls_json, read_falls_lenient};

/// The most bytes of a notice's words. The engine shows at most 2000 characters, 8000 bytes
/// at most in UTF-8: this leaves room, so a message the engine shows is never dropped.
pub const MAX_NOTICE_TEXT_BYTES: usize = 16 * 1024;

/// The most bytes of a notice's key, of the name of one of its arguments, and of its role.
pub const MAX_NOTICE_NAME_BYTES: usize = 256;

/// The most arguments a text by key takes.
pub const MAX_NOTICE_ARGS: usize = 64;

/// The most characters a notice says it reaches.
pub const MAX_RECIPIENTS: usize = 4096;

/// The most cells one message names: the cells one update of the streamer looks at, at the
/// most (`gamecraft_project::cells::MAX_AREA_CELLS`).
pub const MAX_RESIDENT_CELLS: usize = MAX_AREA_CELLS;

/// What one command, or the ticks since the last edit, changed of the document every client
/// holds.
#[derive(Clone, Debug, PartialEq)]
pub struct DocEdit {
    /// How many entries the server's journal had after the change: the order of the edits.
    pub journal: u64,
    /// The command that made the change, `None` for what the ticks changed.
    pub command: Option<String>,
    /// The world's next entity id after the change, so a client can take an entity of that
    /// id.
    pub next_entity_id: u64,
    /// The entities that do not move and changed, in id order: the record, or `None` when the
    /// entity is gone.
    pub entities: Vec<(EntityId, Option<Entity>)>,
    /// The environment, when it changed.
    pub environment: Option<Environment>,
    /// The scenario's variables and objectives, whole, when one of them changed: what a
    /// player's interface reads (a score, a round's end).
    pub scenario: Option<ScenarioState>,
    /// The soils the world knows, whole, when the table changed (`soil.define`,
    /// `soil.forget`): a sample names its soil by a name the client must know.
    pub soils: Option<BTreeMap<String, SoilEntry>>,
    /// The soil layer's change ([`SoilEdit`]): `None` when no sample moved since the edit
    /// before. A seat with resident cells gets the samples that stand in them.
    pub soil: Option<SoilEdit>,
    /// The terrain's change ([`TerrainChange`]): `None` when no stroke was added, taken
    /// out or undone and the recipe under them stands, since the edit before. It is whole
    /// for every seat: the ground is rebuilt from it wherever a seat looks.
    pub terrain: Option<TerrainChange>,
}

/// The most strokes one edit of the terrain names: the document's own cap
/// (`MAX_TERRAIN_EDITS`).
pub const MAX_TERRAIN_STROKES: usize = gamecraft_world::limits::MAX_TERRAIN_EDITS;

/// The most samples one edit names: the layer's own cap (`SOIL_SAMPLES_MAX`).
pub const MAX_SOIL_SAMPLES: usize = gamecraft_world::limits::SOIL_SAMPLES_MAX;

/// What moved in the soil layer since the edit before (`docs/design/soil.md`, *Where the
/// moved soil lives*): a difference, never the layer, for the ground moves a sample at a
/// time (a bucket's cut, a heap let go, a wheel's rut written). Each sample travels as the
/// document writes it, so the client's ground is the server's to the bit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoilEdit {
    /// The samples as they are now, in the order of the layer: new ones, and those whose cut,
    /// fill or compacted part changed.
    pub set: Vec<SoilSample>,
    /// The samples that went out of the layer, `[col, row]`: the ground there is as the
    /// document opened (an undo, a load).
    pub gone: Vec<[u32; 2]>,
}

impl SoilEdit {
    /// Whether nothing moved.
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.gone.is_empty()
    }

    /// The samples it names, set and gone.
    pub fn len(&self) -> usize {
        self.set.len().saturating_add(self.gone.len())
    }

    /// The samples that stand in one of `cells`, cells of `cell_m` metres on a side:
    /// `place` says where a sample stands on the ground (`World::soil_sample_at`).
    pub fn in_cells(
        self,
        cells: &std::collections::BTreeSet<Cell>,
        cell_m: f64,
        place: &impl Fn([u32; 2]) -> Option<[f64; 2]>,
    ) -> SoilEdit {
        let keeps =
            |at: [u32; 2]| place(at).is_some_and(|[x, z]| cells.contains(&Cell::of(x, z, cell_m)));
        SoilEdit {
            set: self.set.into_iter().filter(|s| keeps(s.at)).collect(),
            gone: self.gone.into_iter().filter(|at| keeps(*at)).collect(),
        }
    }

    /// The edit as it travels: `{"set": [sample, ...], "gone": [[col, row], ...]}`.
    pub(crate) fn to_json(&self) -> Result<Value, NetError> {
        let set = serde_json::to_value(&self.set)
            .map_err(|e| malformed(format!("the soil layer cannot be written: {e}")))?;
        let gone: Vec<Value> = self.gone.iter().map(|at| json!([at[0], at[1]])).collect();
        Ok(json!({ "set": set, "gone": gone }))
    }

    /// Reads an edit's soil; any value whatever gives one or an error.
    fn from_json(value: Value) -> Result<SoilEdit, NetError> {
        let Value::Object(mut body) = value else {
            return Err(malformed("an edit's `soil` is not an object"));
        };
        let set = match take(&mut body, "set") {
            Value::Null => Vec::new(),
            Value::Array(list) => {
                if list.len() > MAX_SOIL_SAMPLES {
                    return Err(NetError::TooLarge {
                        what: "the samples an edit sets,",
                        size: list.len(),
                        max: MAX_SOIL_SAMPLES,
                    });
                }
                let list = Value::Array(list);
                serde_json::from_value(list)
                    .map_err(|e| malformed(format!("an edit's soil samples cannot be read: {e}")))?
            }
            _ => return Err(malformed("an edit's `soil.set` is not a list")),
        };
        let gone =
            match take(&mut body, "gone") {
                Value::Null => Vec::new(),
                Value::Array(list) => {
                    if list.len() > MAX_SOIL_SAMPLES {
                        return Err(NetError::TooLarge {
                            what: "the samples an edit says are gone,",
                            size: list.len(),
                            max: MAX_SOIL_SAMPLES,
                        });
                    }
                    let mut out = Vec::with_capacity(list.len());
                    for item in list {
                        let Value::Array(pair) = item else {
                            return Err(malformed("a gone soil sample is not a pair [col, row]"));
                        };
                        let mut pair = pair.into_iter();
                        let index =
                            |v: Value| {
                                v.as_u64().and_then(|i| u32::try_from(i).ok()).ok_or_else(|| {
                            malformed("a gone soil sample's `at` is not a pair of whole numbers")
                        })
                            };
                        let (Some(c), Some(r), None) = (pair.next(), pair.next(), pair.next())
                        else {
                            return Err(malformed("a gone soil sample is not a pair [col, row]"));
                        };
                        out.push([index(c)?, index(r)?]);
                    }
                    out
                }
                _ => return Err(malformed("an edit's `soil.gone` is not a list")),
            };
        if !body.is_empty() {
            let names: Vec<String> = body.keys().map(|name| format!("`{name}`")).collect();
            return Err(malformed(format!(
                "an edit's `soil` has fields that are not `set` or `gone`: {}",
                names.join(", ")
            )));
        }
        Ok(SoilEdit { set, gone })
    }
}

/// The state of a scenario every client holds: its variables and its objectives
/// (`docs/design/scenarios.md`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScenarioState {
    /// The variables, by name.
    pub vars: BTreeMap<String, VarValue>,
    /// The objectives, in the document's order.
    pub objectives: Vec<Objective>,
}

impl ScenarioState {
    /// The scenario state of `world`.
    pub fn of(world: &gamecraft_world::World) -> ScenarioState {
        ScenarioState {
            vars: world.vars.clone(),
            objectives: world.objectives.clone(),
        }
    }

    /// Whether `world` holds this state.
    pub fn held_by(&self, world: &gamecraft_world::World) -> bool {
        world.vars == self.vars && world.objectives == self.objectives
    }

    fn to_json(&self) -> Result<Value, NetError> {
        let vars: Map<String, Value> = self
            .vars
            .iter()
            .map(|(name, value)| (name.clone(), value.to_json()))
            .collect();
        let objectives = serde_json::to_value(&self.objectives)
            .map_err(|e| malformed(format!("the objectives cannot be written: {e}")))?;
        Ok(json!({"vars": vars, "objectives": objectives}))
    }

    fn from_json(value: Value) -> Result<ScenarioState, NetError> {
        let Value::Object(mut body) = value else {
            return Err(malformed("an edit's `scenario` is not an object"));
        };
        let vars = match take(&mut body, "vars") {
            Value::Object(vars) => vars
                .into_iter()
                .map(|(name, value)| {
                    VarValue::from_json(&value)
                        .map(|value| (name.clone(), value))
                        .map_err(|e| malformed(format!("the variable `{name}`: {e}")))
                })
                .collect::<Result<BTreeMap<_, _>, _>>()?,
            _ => return Err(malformed("a scenario's `vars` is not an object")),
        };
        let objectives = serde_json::from_value(take(&mut body, "objectives"))
            .map_err(|e| malformed(format!("the objectives cannot be read: {e}")))?;
        Ok(ScenarioState { vars, objectives })
    }
}

/// The terrain's recipe without its strokes: what the strokes lie over
/// (`gamecraft_world::Terrain`). A heightmap's samples never travel with it: they are the
/// ones the client opened its document with, which `content` names; the document is the
/// recipe, and the samples are the host's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainRest {
    /// Side of the square, metres.
    pub size_m: f64,
    /// Distance between height samples, metres.
    pub cell_m: f64,
    /// Where the heights come from.
    pub source: TerrainSource,
    /// The painted materials.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<TerrainLayer>,
    /// The automatic paint rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paint_rules: Vec<PaintRule>,
    /// What its ground is made of where a projectile meets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
}

impl TerrainRest {
    /// The recipe of `terrain`.
    pub fn of(terrain: &Terrain) -> TerrainRest {
        TerrainRest {
            size_m: terrain.size_m,
            cell_m: terrain.cell_m,
            source: terrain.source.clone(),
            layers: terrain.layers.to_vec(),
            paint_rules: terrain.paint_rules.to_vec(),
            material: terrain.material.clone(),
        }
    }

    /// Whether `terrain` lies over this recipe.
    pub fn is_under(&self, terrain: &Terrain) -> bool {
        self.size_m == terrain.size_m
            && self.cell_m == terrain.cell_m
            && self.source == terrain.source
            && self.layers.as_slice() == terrain.layers.as_slice()
            && self.paint_rules.as_slice() == terrain.paint_rules.as_slice()
            && self.material == terrain.material
    }

    /// This recipe with the strokes `edits` over it. A heightmap the client holds the
    /// samples of (`held`, the same `content`) keeps them: a message carries none.
    fn with_edits(&self, edits: Vec<TerrainEdit>, held: Option<&Terrain>) -> Terrain {
        let source = match (&self.source, held) {
            (TerrainSource::Heightmap { content, .. }, Some(held)) => match &held.source {
                TerrainSource::Heightmap {
                    content: own,
                    tiles,
                    ..
                } if own == content && !tiles.is_empty() => held.source.clone(),
                _ => self.source.clone(),
            },
            _ => self.source.clone(),
        };
        let mut terrain = Terrain::new(self.size_m, self.cell_m, source);
        terrain.layers = self.layers.clone().into();
        terrain.paint_rules = self.paint_rules.clone().into();
        terrain.edits = edits.into();
        terrain.material = self.material.clone();
        terrain
    }
}

/// What changed of the terrain since the edit before: its strokes as a difference, never
/// the ground (AGENTS.md rule 2: the document holds recipes, and the height field is
/// rebuilt from it). The clients rebuild the ground wherever they look, so what a game
/// master sculpts stands on every seat at once.
#[derive(Clone, Debug, PartialEq)]
pub enum TerrainChange {
    /// The terrain is gone (`terrain.clear`).
    Gone,
    /// The client keeps the first `keep` of its strokes, which are the server's, and its
    /// strokes from `keep` on are `set`: one appended (`keep` is the length of its list), one
    /// taken out or undone (`keep` is where they differ), or several at once. `rest` is the
    /// recipe the strokes lie over, whole, when any of it changed; `None` when only the
    /// strokes did.
    Strokes {
        /// How many of the strokes the client holds it keeps.
        keep: usize,
        /// The strokes from `keep` on.
        set: Vec<TerrainEdit>,
        /// The recipe under the strokes, when it changed.
        rest: Option<TerrainRest>,
    },
}

impl TerrainChange {
    /// How many strokes it names.
    pub fn strokes(&self) -> usize {
        match self {
            TerrainChange::Gone => 0,
            TerrainChange::Strokes { set, .. } => set.len(),
        }
    }

    /// What changed of the terrain from the one the clients hold (`before`) to the
    /// server's (`now`): `None` when nothing did.
    pub fn between(before: Option<&Terrain>, now: Option<&Terrain>) -> Option<TerrainChange> {
        match (before, now) {
            (None, None) => None,
            (Some(_), None) => Some(TerrainChange::Gone),
            (None, Some(now)) => Some(TerrainChange::whole(now)),
            (Some(before), Some(now)) => {
                if before == now {
                    return None;
                }
                let keep = before
                    .edits
                    .iter()
                    .zip(now.edits.iter())
                    .take_while(|(a, b)| a == b)
                    .count();
                Some(TerrainChange::Strokes {
                    keep,
                    set: now.edits.iter().skip(keep).cloned().collect(),
                    rest: (!TerrainRest::of(before).is_under(now)).then(|| TerrainRest::of(now)),
                })
            }
        }
    }

    /// The whole terrain, as a join edit gives it: whatever the client holds, its strokes
    /// and its recipe, comes to the server's.
    pub fn whole(now: &Terrain) -> TerrainChange {
        TerrainChange::Strokes {
            keep: 0,
            set: now.edits.to_vec(),
            rest: Some(TerrainRest::of(now)),
        }
    }

    /// The terrain a client holds after the change, over the one it holds (`None` without
    /// one): an edit that keeps strokes the client does not hold, or names a terrain that
    /// is not valid, is an error that says so.
    pub fn applied(&self, held: Option<&Terrain>) -> Result<Option<Terrain>, NetError> {
        let terrain = match self {
            TerrainChange::Gone => return Ok(None),
            TerrainChange::Strokes { keep, set, rest } => {
                // The strokes the client keeps are its own, as far as the server says they
                // are the server's; an edit that keeps more than the client holds names a
                // list it was never given.
                let mut strokes: Vec<TerrainEdit> = match held {
                    Some(held) if *keep <= held.edits.len() => {
                        held.edits.iter().take(*keep).cloned().collect()
                    }
                    Some(held) => {
                        return Err(malformed(format!(
                            "an edit's terrain keeps {keep} strokes of the document's, which \
                             holds {}",
                            held.edits.len()
                        )));
                    }
                    None => Vec::new(),
                };
                strokes.extend(set.iter().cloned());
                match (rest, held) {
                    (Some(rest), held) => rest.with_edits(strokes, held),
                    (None, Some(held)) => {
                        let mut terrain = held.clone();
                        terrain.edits = strokes.into();
                        terrain
                    }
                    (None, None) => {
                        return Err(malformed(
                            "an edit's terrain gives strokes and no recipe, and the document \
                             holds no terrain",
                        ));
                    }
                }
            }
        };
        terrain
            .validate()
            .map_err(|e| malformed(format!("an edit's terrain is not valid: {e}")))?;
        Ok(Some(terrain))
    }

    /// The change as it travels.
    pub(crate) fn to_json(&self) -> Result<Value, NetError> {
        match self {
            TerrainChange::Gone => Ok(json!({"cleared": true})),
            TerrainChange::Strokes { keep, set, rest } => {
                let edits = serde_json::to_value(set).map_err(|e| {
                    malformed(format!("the terrain's strokes cannot be written: {e}"))
                })?;
                let rest = match rest {
                    Some(rest) => serde_json::to_value(rest).map_err(|e| {
                        malformed(format!("the terrain's recipe cannot be written: {e}"))
                    })?,
                    None => Value::Null,
                };
                Ok(json!({"keep": keep, "edits": edits, "rest": rest}))
            }
        }
    }

    /// Reads a change from what travelled; any value whatever gives one or an error.
    fn from_json(value: Value) -> Result<TerrainChange, NetError> {
        let Value::Object(mut body) = value else {
            return Err(malformed("an edit's `terrain` is not an object"));
        };
        if let Some(Value::Bool(true)) = body.get("cleared") {
            body.remove("cleared");
            if !body.is_empty() {
                return Err(malformed(
                    "an edit's `terrain` is cleared and says more beside `cleared`",
                ));
            }
            return Ok(TerrainChange::Gone);
        }
        let keep = usize::try_from(number(&mut body, "keep")?).unwrap_or(usize::MAX);
        let set = match take(&mut body, "edits") {
            Value::Array(set) => set,
            _ => return Err(malformed("an edit's `terrain.edits` is not a list")),
        };
        if keep.saturating_add(set.len()) > MAX_TERRAIN_STROKES {
            return Err(NetError::TooLarge {
                what: "the strokes one edit of the terrain names,",
                size: keep.saturating_add(set.len()),
                max: MAX_TERRAIN_STROKES,
            });
        }
        let set = serde_json::from_value(Value::Array(set))
            .map_err(|e| malformed(format!("the terrain's strokes cannot be read: {e}")))?;
        let rest = match take(&mut body, "rest") {
            Value::Null => None,
            value => Some(
                serde_json::from_value(value)
                    .map_err(|e| malformed(format!("the terrain's recipe cannot be read: {e}")))?,
            ),
        };
        if !body.is_empty() {
            let names: Vec<String> = body.keys().map(|name| format!("`{name}`")).collect();
            return Err(malformed(format!(
                "an edit's `terrain` has fields that are not `keep`, `edits`, `rest` or \
                 `cleared`: {}",
                names.join(", ")
            )));
        }
        Ok(TerrainChange::Strokes { keep, set, rest })
    }
}

/// A message of the reliable channel.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// A command of a client for the server's session.
    Request {
        /// The client's number for it, echoed by the reply.
        id: u64,
        /// The command id.
        method: String,
        /// Its parameters.
        params: Value,
    },
    /// The answer to a request.
    Reply {
        /// The request's number.
        id: u64,
        /// The command's result, or the sentence of its error.
        result: Result<Value, String>,
    },
    /// An edit of the document every client holds.
    Document(Box<DocEdit>),
    /// Records of moving entities: the record without its pose, or `None` when the entity
    /// left the client.
    Records(Vec<(EntityId, Option<Entity>)>),
    /// What the server says of the falls of characters whose body fell ([`crate::fall`]):
    /// the word of a fall, as it is at the fall and again once the body rests, or `None` when
    /// the character is up again or the entity left the client; and the words it could not
    /// read, named, left out: one bad word never loses the others.
    Falls {
        falls: Vec<(EntityId, Option<FallWord>)>,
        unread: Vec<String>,
    },
    /// A line shown to the players, to a seat it is for.
    Notice(Box<Notice>),
    /// What the server tells a seat the moment the host changes its role.
    Seat(SeatChange),
    /// The cells a client keeps the records of, whenever they change.
    Resident(ResidentCells),
}

/// A message shown to the players (`message.show`, by a game master, a trigger or a script),
/// as it travels to each seat it is for: the line `sim.state` lists, with the server's tick
/// it stops at, so a client shows it as the server's own session does and drops it when its
/// time is over. Presentation only: never part of the state hash.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// Shown while the server's tick is below this: what a client drops it by.
    pub until_tick: u64,
    /// The words, in the language of the server.
    pub text: String,
    /// The key and arguments the words came from (`message.show` with a text by key): a
    /// client shows them in its own language.
    pub by_key: Option<Keyed>,
    /// Who it is for; everyone when `None`.
    pub to: Option<Recipient>,
    /// The characters it reached when the server sent it, in id order; everyone when `None`.
    pub recipients: Option<Vec<EntityId>>,
    /// What the line is for, which colours it on the HUD (`message.show`'s `role`); `None`:
    /// the HUD's own colour.
    pub role: Option<String>,
    /// When it was shown, seconds of the simulation.
    pub shown_at_s: f64,
    /// Until when, seconds of the simulation.
    pub until_s: f64,
}

/// The cells a client keeps the records of, as the server tells a seat whenever they change
/// (`docs/design/streaming.md`, *A client's resident set*): the records of the entities that
/// do not move and stand in these cells travel with the next `records` message, and those of
/// a cell that left go as drops.
#[derive(Clone, Debug, PartialEq)]
pub struct ResidentCells {
    /// The side of a cell on the ground, metres.
    pub cell_m: f64,
    /// The resident cells, in order (x, then z), each once: all of them, every time.
    pub cells: Vec<Cell>,
    /// Whether the client first makes its whole document a view of these cells: at its join
    /// (it opened the whole project, and keeps what stands in them), and when a seat that
    /// looked at nothing, and so held everything, says where it looks.
    pub drop_rest: bool,
}

impl ResidentCells {
    /// The cells as they travel.
    fn to_json(&self) -> Value {
        json!({
            "cell_m": self.cell_m,
            "cells": self.cells.iter().map(|c| json!([c.x, c.z])).collect::<Vec<_>>(),
            "drop_rest": self.drop_rest,
        })
    }

    /// Reads the cells; any value whatever gives them or an error.
    fn from_json(mut body: Map<String, Value>) -> Result<ResidentCells, NetError> {
        let cell_m = take(&mut body, "cell_m")
            .as_f64()
            .filter(|m| m.is_finite() && (CELL_SIZE_MIN_M..=CELL_SIZE_MAX_M).contains(m))
            .ok_or_else(|| {
                malformed(format!(
                    "a resident cell is {CELL_SIZE_MIN_M} to {CELL_SIZE_MAX_M} metres on a \
                     side, and `cell_m` is not"
                ))
            })?;
        let list = take(&mut body, "cells");
        let Value::Array(list) = list else {
            return Err(malformed("the resident `cells` are not a list"));
        };
        if list.len() > MAX_RESIDENT_CELLS {
            return Err(NetError::TooLarge {
                what: "the resident cells of a message,",
                size: list.len(),
                max: MAX_RESIDENT_CELLS,
            });
        }
        let mut cells = Vec::with_capacity(list.len());
        for item in list {
            let Value::Array(pair) = item else {
                return Err(malformed("a resident cell is not a pair [x, z]"));
            };
            let mut pair = pair.into_iter();
            let (Some(x), Some(z), None) = (pair.next(), pair.next(), pair.next()) else {
                return Err(malformed("a resident cell is not a pair [x, z]"));
            };
            let index = |v: Value| {
                v.as_i64()
                    .and_then(|i| i32::try_from(i).ok())
                    .ok_or_else(|| malformed("a resident cell's indices are whole numbers"))
            };
            cells.push(Cell {
                x: index(x)?,
                z: index(z)?,
            });
        }
        cells.sort_unstable();
        cells.dedup();
        let drop_rest = match take(&mut body, "drop_rest") {
            Value::Bool(drop_rest) => drop_rest,
            _ => {
                return Err(malformed(
                    "a resident message's `drop_rest` is not true or false",
                ));
            }
        };
        Ok(ResidentCells {
            cell_m,
            cells,
            drop_rest,
        })
    }
}

/// What the server tells a seat when the host changes its role (`net.role`): its role from now
/// on and the characters it plays (a seat made a player that played nothing is given the first
/// free character). A reliable message, so the seat's client reports the change within a
/// packet interval, lost packets or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatChange {
    /// The seat: the client's own.
    pub seat: u32,
    /// Its role from now on.
    pub role: Role,
    /// The characters it plays from now on.
    pub entities: Vec<EntityId>,
}

/// A malformed message's error.
fn malformed(detail: impl Into<String>) -> NetError {
    NetError::Malformed {
        what: "reliable message",
        detail: detail.into(),
    }
}

/// `[[id, entity | null], ...]`.
fn records_json(records: &[(EntityId, Option<Entity>)]) -> Result<Value, NetError> {
    let mut out = Vec::with_capacity(records.len());
    for (id, entity) in records {
        let body = match entity {
            Some(entity) => serde_json::to_value(entity)
                .map_err(|e| malformed(format!("entity {id} cannot be written: {e}")))?,
            None => Value::Null,
        };
        out.push(json!([id.0, body]));
    }
    Ok(Value::Array(out))
}

/// Reads `[[id, entity | null], ...]`.
fn read_records(value: Value) -> Result<Vec<(EntityId, Option<Entity>)>, NetError> {
    let Value::Array(items) = value else {
        return Err(malformed("the records are not a list"));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Value::Array(pair) = item else {
            return Err(malformed("a record is not a pair [id, entity]"));
        };
        let mut pair = pair.into_iter();
        let (Some(id), Some(body), None) = (pair.next(), pair.next(), pair.next()) else {
            return Err(malformed("a record is not a pair [id, entity]"));
        };
        let id = id
            .as_u64()
            .map(EntityId)
            .ok_or_else(|| malformed("a record's id is not a whole number"))?;
        if id == EntityId::NOBODY {
            return Err(malformed("a record of entity 0; entity ids start at 1"));
        }
        let entity = match body {
            Value::Null => None,
            body => {
                let entity: Entity = serde_json::from_value(body)
                    .map_err(|e| malformed(format!("entity {id} cannot be read: {e}")))?;
                if entity.id != id {
                    return Err(malformed(format!(
                        "the record of entity {id} holds entity {}",
                        entity.id
                    )));
                }
                Some(entity)
            }
        };
        out.push((id, entity));
    }
    Ok(out)
}

/// Takes the field `key` out of `map`.
fn take(map: &mut Map<String, Value>, key: &str) -> Value {
    map.remove(key).unwrap_or(Value::Null)
}

/// Reads a whole number field.
fn number(map: &mut Map<String, Value>, key: &str) -> Result<u64, NetError> {
    take(map, key)
        .as_u64()
        .ok_or_else(|| malformed(format!("`{key}` is not a whole number")))
}

/// Refuses a name over its cap.
fn short(what: &'static str, name: &str, max: usize) -> Result<(), NetError> {
    if name.len() > max {
        return Err(NetError::TooLarge {
            what,
            size: name.len(),
            max,
        });
    }
    Ok(())
}

impl Notice {
    /// Whether the line is for `entity`: for everyone, or among the characters it reached.
    pub(crate) fn is_for(&self, entity: EntityId) -> bool {
        self.to.is_none()
            || self
                .recipients
                .as_ref()
                .is_some_and(|ids| ids.contains(&entity))
    }

    /// The line as `sim.state` lists a message (`{text, to, recipients, shown_at_s,
    /// until_s, key?, args?, role?}`) with the ticks it was given and `left_s`, the time it
    /// has left at the server's tick the client knows (`None`: unknown, the words stand).
    pub(crate) fn listed(&self, server_tick: Option<u64>) -> Value {
        let left_s = server_tick.map_or(f64::NAN, |tick| {
            self.until_tick.saturating_sub(tick) as f64 / f64::from(gamecraft_sim::TICK_HZ)
        });
        let mut out = self.to_value();
        if let Value::Object(map) = &mut out {
            if let Some(keyed) = &self.by_key {
                let args: Map<String, Value> = keyed.args.iter().cloned().collect();
                map.insert("args".into(), Value::Object(args));
            }
            map.insert("left_s".into(), json!(left_s));
        }
        out
    }

    /// Whether the line is small enough to travel; the error names what is not.
    fn check(&self) -> Result<(), NetError> {
        short(
            "the words of a notice, in bytes,",
            &self.text,
            MAX_NOTICE_TEXT_BYTES,
        )?;
        if let Some(keyed) = &self.by_key {
            short(
                "the key of a notice, in bytes,",
                &keyed.key,
                MAX_NOTICE_NAME_BYTES,
            )?;
            if keyed.args.len() > MAX_NOTICE_ARGS {
                return Err(NetError::TooLarge {
                    what: "the arguments of a notice's text,",
                    size: keyed.args.len(),
                    max: MAX_NOTICE_ARGS,
                });
            }
            for (name, value) in &keyed.args {
                short(
                    "the name of an argument of a notice, in bytes,",
                    name,
                    MAX_NOTICE_NAME_BYTES,
                )?;
                let size = value.to_string().len();
                if size > MAX_NOTICE_TEXT_BYTES {
                    return Err(NetError::TooLarge {
                        what: "an argument of a notice's text, in bytes,",
                        size,
                        max: MAX_NOTICE_TEXT_BYTES,
                    });
                }
            }
        }
        if let Some(Recipient::Tag(tag)) = &self.to {
            short("the tag of a notice, in bytes,", tag, MAX_NOTICE_NAME_BYTES)?;
        }
        if let Some(role) = &self.role {
            short(
                "the role of a notice, in bytes,",
                role,
                MAX_NOTICE_NAME_BYTES,
            )?;
        }
        Ok(())
    }

    /// The line as it travels. A number of seconds that is not finite is written as null,
    /// which the reader refuses: it never comes to that, the engine's are finite.
    fn to_value(&self) -> Value {
        let mut out = Map::new();
        out.insert("until_tick".into(), json!(self.until_tick));
        out.insert("shown_at_s".into(), json!(self.shown_at_s));
        out.insert("until_s".into(), json!(self.until_s));
        out.insert("text".into(), Value::String(self.text.clone()));
        if let Some(keyed) = &self.by_key {
            // Pairs, in the order they were given: an object would sort them.
            let args: Vec<Value> = keyed
                .args
                .iter()
                .map(|(name, value)| json!([name, value]))
                .collect();
            out.insert("key".into(), Value::String(keyed.key.clone()));
            out.insert("args".into(), Value::Array(args));
        }
        out.insert(
            "to".into(),
            match &self.to {
                None => Value::Null,
                Some(Recipient::Entity(id)) => json!(id.0),
                Some(Recipient::Tag(tag)) => json!(format!("tag:{tag}")),
            },
        );
        out.insert(
            "recipients".into(),
            match &self.recipients {
                None => Value::Null,
                Some(ids) => Value::Array(ids.iter().map(|id| json!(id.0)).collect()),
            },
        );
        if let Some(role) = &self.role {
            out.insert("role".into(), Value::String(role.clone()));
        }
        Value::Object(out)
    }

    /// Reads a notice; any value whatever gives a notice or an error.
    fn from_json(mut body: Map<String, Value>) -> Result<Notice, NetError> {
        let until_tick = number(&mut body, "until_tick")?;
        let shown_at_s = take(&mut body, "shown_at_s")
            .as_f64()
            .ok_or_else(|| malformed("a notice's `shown_at_s` is not a finite number"))?;
        let until_s = take(&mut body, "until_s")
            .as_f64()
            .ok_or_else(|| malformed("a notice's `until_s` is not a finite number"))?;
        let text = match take(&mut body, "text") {
            Value::String(text) if !text.is_empty() && text.len() <= MAX_NOTICE_TEXT_BYTES => text,
            Value::String(text) if text.is_empty() => {
                return Err(malformed("a notice's `text` is empty"));
            }
            Value::String(text) => {
                return Err(NetError::TooLarge {
                    what: "the words of a notice, in bytes,",
                    size: text.len(),
                    max: MAX_NOTICE_TEXT_BYTES,
                });
            }
            _ => return Err(malformed("a notice's `text` is not text")),
        };
        let key = match take(&mut body, "key") {
            Value::Null => None,
            Value::String(key) => {
                short(
                    "the key of a notice, in bytes,",
                    &key,
                    MAX_NOTICE_NAME_BYTES,
                )?;
                Some(key)
            }
            _ => return Err(malformed("a notice's `key` is not text")),
        };
        let args = match (key.as_ref(), take(&mut body, "args")) {
            (None, Value::Null) => Vec::new(),
            (None, _) => return Err(malformed("a notice's `args` come with a `key`")),
            (Some(_), Value::Array(args)) => {
                if args.len() > MAX_NOTICE_ARGS {
                    return Err(NetError::TooLarge {
                        what: "the arguments of a notice's text,",
                        size: args.len(),
                        max: MAX_NOTICE_ARGS,
                    });
                }
                let mut out = Vec::with_capacity(args.len());
                for pair in args {
                    let (name, value) = match pair {
                        Value::Array(mut pair) if pair.len() == 2 => {
                            let value = pair.pop().unwrap_or(Value::Null);
                            let name = match pair.pop() {
                                Some(Value::String(name)) => name,
                                _ => {
                                    return Err(malformed(
                                        "the name of an argument of a notice's text is not text",
                                    ));
                                }
                            };
                            (name, value)
                        }
                        _ => {
                            return Err(malformed(
                                "an argument of a notice's text is not a `[name, value]` pair",
                            ));
                        }
                    };
                    short(
                        "the name of an argument of a notice, in bytes,",
                        &name,
                        MAX_NOTICE_NAME_BYTES,
                    )?;
                    let short_value = match &value {
                        Value::String(text) => text.len() <= MAX_NOTICE_TEXT_BYTES,
                        Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
                        Value::Bool(_) => true,
                        _ => false,
                    };
                    if !short_value {
                        return Err(malformed(format!(
                            "the argument `{name}` of a notice's text is not a short value (a \
                             text, a number or a boolean)"
                        )));
                    }
                    out.push((name, value));
                }
                out
            }
            (Some(_), _) => return Err(malformed("a notice with a `key` has no `args`")),
        };
        let to = match take(&mut body, "to") {
            Value::Null => None,
            Value::Number(id) => Some(Recipient::Entity(EntityId(
                id.as_u64()
                    .ok_or_else(|| malformed("a notice's `to` is not a character's id"))?,
            ))),
            Value::String(reference) => {
                let tag = reference
                    .strip_prefix("tag:")
                    .filter(|tag| !tag.is_empty())
                    .ok_or_else(|| {
                        malformed(
                            "a notice's `to` is neither a character's id, `tag:<tag>` nor null",
                        )
                    })?;
                short("the tag of a notice, in bytes,", tag, MAX_NOTICE_NAME_BYTES)?;
                Some(Recipient::Tag(tag.to_string()))
            }
            _ => {
                return Err(malformed(
                    "a notice's `to` is neither a character's id, `tag:<tag>` nor null",
                ));
            }
        };
        let recipients = match take(&mut body, "recipients") {
            Value::Null => None,
            Value::Array(ids) => {
                if ids.len() > MAX_RECIPIENTS {
                    return Err(NetError::TooLarge {
                        what: "the characters a notice reaches,",
                        size: ids.len(),
                        max: MAX_RECIPIENTS,
                    });
                }
                let mut out = Vec::with_capacity(ids.len());
                for id in ids {
                    out.push(EntityId(id.as_u64().ok_or_else(|| {
                        malformed("a character a notice reaches is not an id")
                    })?));
                }
                Some(out)
            }
            _ => return Err(malformed("a notice's `recipients` is not a list nor null")),
        };
        let role = match take(&mut body, "role") {
            Value::Null => None,
            Value::String(role) => {
                short(
                    "the role of a notice, in bytes,",
                    &role,
                    MAX_NOTICE_NAME_BYTES,
                )?;
                Some(role)
            }
            _ => return Err(malformed("a notice's `role` is not text")),
        };
        Ok(Notice {
            until_tick,
            text,
            by_key: key.map(|key| Keyed { key, args }),
            to,
            recipients,
            role,
            shown_at_s,
            until_s,
        })
    }
}

impl SeatChange {
    /// The change as it travels.
    fn to_json(&self) -> Value {
        json!({
            "id": self.seat,
            "role": self.role.name(),
            "entities": self.entities.iter().map(|id| id.0).collect::<Vec<u64>>(),
        })
    }

    /// Reads the change; any value whatever gives one or an error.
    fn from_json(mut body: Map<String, Value>) -> Result<SeatChange, NetError> {
        let seat = u32::try_from(number(&mut body, "id")?).map_err(|_| NetError::Malformed {
            what: "seat",
            detail: "above the largest seat number".to_string(),
        })?;
        let role = match take(&mut body, "role") {
            Value::String(name) => Role::parse(&name).ok_or_else(|| {
                malformed(format!(
                    "`{name}` is no role; it is player, spectator or game_master"
                ))
            })?,
            _ => return Err(malformed("a seat's `role` is not text")),
        };
        let entities = match take(&mut body, "entities") {
            Value::Array(ids) => {
                if ids.len() > crate::server::MAX_OWNED {
                    return Err(NetError::TooLarge {
                        what: "the entities of a seat",
                        size: ids.len(),
                        max: crate::server::MAX_OWNED,
                    });
                }
                ids.into_iter()
                    .map(|id| {
                        id.as_u64()
                            .map(EntityId)
                            .ok_or_else(|| malformed("an entity of a seat is not an id"))
                    })
                    .collect::<Result<Vec<_>, _>>()?
            }
            _ => return Err(malformed("a seat's `entities` is not a list")),
        };
        Ok(SeatChange {
            seat,
            role,
            entities,
        })
    }
}

impl Message {
    /// The message as bytes.
    pub fn encode(&self) -> Result<Vec<u8>, NetError> {
        let value = match self {
            Message::Request { id, method, params } => {
                json!({"request": {"id": id, "method": method, "params": params}})
            }
            Message::Reply { id, result } => match result {
                Ok(result) => json!({"reply": {"id": id, "ok": true, "result": result}}),
                Err(error) => json!({"reply": {"id": id, "ok": false, "error": error}}),
            },
            Message::Document(edit) => {
                let mut doc = Map::new();
                doc.insert("journal".into(), json!(edit.journal));
                doc.insert("command".into(), json!(edit.command));
                doc.insert("next_entity_id".into(), json!(edit.next_entity_id));
                doc.insert("entities".into(), records_json(&edit.entities)?);
                if let Some(environment) = &edit.environment {
                    doc.insert(
                        "environment".into(),
                        serde_json::to_value(environment).map_err(|e| {
                            malformed(format!("the environment cannot be written: {e}"))
                        })?,
                    );
                }
                if let Some(scenario) = &edit.scenario {
                    doc.insert("scenario".into(), scenario.to_json()?);
                }
                if let Some(soils) = &edit.soils {
                    doc.insert(
                        "soils".into(),
                        serde_json::to_value(soils)
                            .map_err(|e| malformed(format!("the soils cannot be written: {e}")))?,
                    );
                }
                if let Some(soil) = &edit.soil {
                    doc.insert("soil".into(), soil.to_json()?);
                }
                if let Some(terrain) = &edit.terrain {
                    doc.insert("terrain".into(), terrain.to_json()?);
                }
                json!({ "doc": Value::Object(doc) })
            }
            Message::Records(records) => json!({ "records": records_json(records)? }),
            Message::Falls { falls, .. } => json!({ "falls": falls_json(falls) }),
            Message::Notice(notice) => {
                notice.check()?;
                json!({ "notice": notice.to_value() })
            }
            Message::Seat(change) => json!({ "seat": change.to_json() }),
            Message::Resident(cells) => json!({ "resident": cells.to_json() }),
        };
        serde_json::to_vec(&value).map_err(|e| malformed(format!("cannot be written: {e}")))
    }

    /// Reads a message. Any bytes whatever give a message or an error.
    pub fn decode(bytes: &[u8]) -> Result<Message, NetError> {
        let value: Value =
            serde_json::from_slice(bytes).map_err(|e| malformed(format!("it is not JSON: {e}")))?;
        let Value::Object(outer) = value else {
            return Err(malformed("it is not an object"));
        };
        let mut outer = outer.into_iter();
        let (Some((kind, body)), None) = (outer.next(), outer.next()) else {
            return Err(malformed(
                "it has not exactly one field: request, reply, doc, records, falls, notice, \
                 seat or resident",
            ));
        };
        if kind == "records" {
            return Ok(Message::Records(read_records(body)?));
        }
        if kind == "falls" {
            // A word that is not read is left out and named; the rest of the message is kept.
            let (falls, error) = read_falls_lenient(body);
            if let Some(ref error) = error
                && falls.is_empty()
            {
                return Err(error.clone());
            }
            return Ok(Message::Falls {
                falls,
                unread: error.map(|e| vec![e.to_string()]).unwrap_or_default(),
            });
        }
        let Value::Object(mut body) = body else {
            return Err(malformed(format!("`{kind}` is not an object")));
        };
        match kind.as_str() {
            "request" => {
                let id = number(&mut body, "id")?;
                let method = match take(&mut body, "method") {
                    Value::String(method) => method,
                    _ => return Err(malformed("a request's `method` is not text")),
                };
                Ok(Message::Request {
                    id,
                    method,
                    params: take(&mut body, "params"),
                })
            }
            "reply" => {
                let id = number(&mut body, "id")?;
                let result = match take(&mut body, "ok") {
                    Value::Bool(true) => Ok(take(&mut body, "result")),
                    Value::Bool(false) => match take(&mut body, "error") {
                        Value::String(error) => Err(error),
                        _ => return Err(malformed("a failed reply's `error` is not text")),
                    },
                    _ => return Err(malformed("a reply's `ok` is not true or false")),
                };
                Ok(Message::Reply { id, result })
            }
            "doc" => {
                let journal = number(&mut body, "journal")?;
                let command = match take(&mut body, "command") {
                    Value::Null => None,
                    Value::String(command) => Some(command),
                    _ => return Err(malformed("an edit's `command` is not text")),
                };
                let next_entity_id = number(&mut body, "next_entity_id")?;
                let entities = read_records(take(&mut body, "entities"))?;
                let environment =
                    match take(&mut body, "environment") {
                        Value::Null => None,
                        value => Some(serde_json::from_value(value).map_err(|e| {
                            malformed(format!("the environment cannot be read: {e}"))
                        })?),
                    };
                let scenario = match take(&mut body, "scenario") {
                    Value::Null => None,
                    value => Some(ScenarioState::from_json(value)?),
                };
                let soils = match take(&mut body, "soils") {
                    Value::Null => None,
                    value => Some(
                        serde_json::from_value(value)
                            .map_err(|e| malformed(format!("the soils cannot be read: {e}")))?,
                    ),
                };
                let soil = match take(&mut body, "soil") {
                    Value::Null => None,
                    value => Some(SoilEdit::from_json(value)?),
                };
                // Not there, as a server before the terrain sent one: the ground stands.
                let terrain = match take(&mut body, "terrain") {
                    Value::Null => None,
                    value => Some(TerrainChange::from_json(value)?),
                };
                Ok(Message::Document(Box::new(DocEdit {
                    journal,
                    command,
                    next_entity_id,
                    entities,
                    environment,
                    scenario,
                    soils,
                    soil,
                    terrain,
                })))
            }
            "notice" => Ok(Message::Notice(Box::new(Notice::from_json(body)?))),
            "seat" => Ok(Message::Seat(SeatChange::from_json(body)?)),
            "resident" => Ok(Message::Resident(ResidentCells::from_json(body)?)),
            other => Err(malformed(format!(
                "`{other}` is no message; request, reply, doc, records, falls, notice, seat \
                 and resident are"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use gamecraft_world::{EntityDraft, Soil, World};

    fn notice() -> Notice {
        Notice {
            until_tick: 480,
            text: "The ember changed hands.".to_string(),
            by_key: Some(Keyed {
                key: "hearthward.msg_passed".to_string(),
                args: vec![
                    ("who".to_string(), json!("Ana")),
                    ("passes".to_string(), json!(2)),
                    ("cold".to_string(), json!(false)),
                ],
            }),
            to: Some(Recipient::Tag("player".to_string())),
            recipients: Some(vec![EntityId(3), EntityId(4)]),
            role: Some("objective".to_string()),
            shown_at_s: 2.0,
            until_s: 6.0,
        }
    }

    fn soil_edit() -> SoilEdit {
        SoilEdit {
            set: vec![
                SoilSample::new([127, 111], 0.1, 0.0, Some("sand")),
                SoilSample::new([128, 111], 0.0, 0.25, Some("sand")).with_compacted(0.05, 0.1),
            ],
            gone: vec![[130, 111]],
        }
    }

    fn stroke(center: [f64; 2], strength_m: f64) -> TerrainEdit {
        TerrainEdit::Raise {
            center,
            radius_m: 3.0,
            strength_m,
            falloff: 0.5,
        }
    }

    fn terrain_change() -> TerrainChange {
        TerrainChange::Strokes {
            keep: 1,
            set: vec![
                stroke([4.0, -2.5], 1.0),
                TerrainEdit::Paint {
                    layer: "grass".to_string(),
                    center: [0.0, 0.0],
                    radius_m: 2.0,
                    strength: 0.5,
                    falloff: 0.5,
                },
            ],
            rest: Some(TerrainRest {
                size_m: 128.0,
                cell_m: 1.0,
                source: TerrainSource::Noise {
                    seed: 7,
                    relief_m: 12.0,
                    feature_m: 90.0,
                    octaves: 4,
                    roughness: 0.5,
                },
                layers: Vec::new(),
                paint_rules: Vec::new(),
                material: Some("earth".to_string()),
            }),
        }
    }

    fn flat(size_m: f64) -> Terrain {
        Terrain::new(size_m, 1.0, TerrainSource::Flat { height_m: 0.0 })
    }

    fn seat() -> SeatChange {
        SeatChange {
            seat: 7,
            role: Role::GameMaster,
            entities: vec![EntityId(9)],
        }
    }

    fn entity() -> Entity {
        let mut world = World::new("m", 1);
        let id = world
            .add_entity(EntityDraft {
                name: "crate".to_string(),
                position: [1.5, 0.0, -3.25],
                ..EntityDraft::default()
            })
            .unwrap();
        world.entity(id).unwrap().clone()
    }

    #[test]
    fn every_message_comes_back_as_it_went() {
        let environment = Environment {
            time_of_day_h: 17.25,
            ..Environment::default()
        };
        let messages = [
            Message::Request {
                id: 4,
                method: "entity.add".to_string(),
                params: json!({"name": "a", "position": [1, 2, 3]}),
            },
            Message::Reply {
                id: 4,
                result: Ok(json!({"id": 12})),
            },
            Message::Reply {
                id: 5,
                result: Err("entity.add: bad parameters".to_string()),
            },
            Message::Document(Box::new(DocEdit {
                journal: 3,
                command: Some("entity.add".to_string()),
                next_entity_id: 13,
                entities: vec![(EntityId(1), Some(entity())), (EntityId(9), None)],
                environment: Some(environment),
                scenario: Some(ScenarioState {
                    vars: BTreeMap::from([
                        ("passes".to_string(), VarValue::Number(1.0)),
                        ("carrier".to_string(), VarValue::Text("3".to_string())),
                        ("lit".to_string(), VarValue::Bool(true)),
                    ]),
                    objectives: serde_json::from_value(json!([
                        {"id": "hearth", "title": "Light the hearth", "status": "done"}
                    ]))
                    .unwrap(),
                }),
                soils: Some(BTreeMap::from([(
                    "sand".to_string(),
                    SoilEntry::of(Soil::SAND),
                )])),
                soil: Some(soil_edit()),
                terrain: Some(terrain_change()),
            })),
            Message::Records(vec![(EntityId(1), Some(entity()))]),
            Message::Notice(Box::new(notice())),
            Message::Notice(Box::new(Notice {
                by_key: None,
                to: None,
                recipients: None,
                role: None,
                ..notice()
            })),
            Message::Notice(Box::new(Notice {
                to: Some(Recipient::Entity(EntityId(12))),
                recipients: Some(vec![EntityId(12)]),
                ..notice()
            })),
            Message::Seat(seat()),
            Message::Seat(SeatChange {
                role: Role::Player,
                entities: Vec::new(),
                ..seat()
            }),
            Message::Resident(ResidentCells {
                cell_m: 512.0,
                cells: vec![Cell { x: -2, z: 3 }, Cell { x: 0, z: 0 }],
                drop_rest: true,
            }),
            Message::Resident(ResidentCells {
                cell_m: 16.0,
                cells: Vec::new(),
                drop_rest: false,
            }),
        ];
        for message in messages {
            assert_eq!(
                Message::decode(&message.encode().unwrap()).unwrap(),
                message
            );
        }
    }

    #[test]
    fn an_edit_of_an_older_client_carries_no_soil_and_one_of_too_many_samples_is_refused() {
        // A message without the two fields, as a client before the soil sent one: both absent.
        let Message::Document(edit) =
            Message::decode(br#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": []}}"#)
                .unwrap()
        else {
            panic!("not a document");
        };
        assert!(edit.soils.is_none() && edit.soil.is_none() && edit.terrain.is_none());
        // The cap of the layer bounds a message: one sample more is an error that names it.
        let too_many: Vec<Value> = (0..=MAX_SOIL_SAMPLES)
            .map(|i| json!({"at": [i, 0], "cut_m": 0.1}))
            .collect();
        let text = json!({"doc": {
            "journal": 1, "next_entity_id": 1, "entities": [],
            "soil": {"set": too_many}
        }})
        .to_string();
        match Message::decode(text.as_bytes()) {
            Err(NetError::TooLarge { max, .. }) => assert_eq!(max, MAX_SOIL_SAMPLES),
            other => panic!("not the cap's error: {other:?}"),
        }
        let gone: Vec<Value> = (0..=MAX_SOIL_SAMPLES).map(|i| json!([i, 0])).collect();
        let text = json!({"doc": {
            "journal": 1, "next_entity_id": 1, "entities": [],
            "soil": {"gone": gone}
        }})
        .to_string();
        match Message::decode(text.as_bytes()) {
            Err(NetError::TooLarge { max, .. }) => assert_eq!(max, MAX_SOIL_SAMPLES),
            other => panic!("not the cap's error: {other:?}"),
        }
    }

    #[test]
    fn an_edit_of_soil_is_cut_to_the_cells_a_seat_holds() {
        let mut world = World::new("soil-cells", 7);
        world.terrain = Some(gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 0.25,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..gamecraft_world::Terrain::default()
        });
        // A block of samples four columns wide (127 to 130) and six rows (111 to 116), and
        // two gone. Column 127 stands at x -0.25 m, in cell -1 of 8 m; columns 128 to 130 at
        // 0 to 0.5 m, in cell 0; every row stands at z -4.25 to -3 m, in cell -1.
        let edit = SoilEdit {
            set: (0..24)
                .map(|i| SoilSample::new([127 + i % 4, 111 + i / 4], 0.1, 0.0, Some("sand")))
                .collect(),
            gone: vec![[127, 111], [130, 116]],
        };
        assert_eq!(edit.len(), 26);
        let place = |at: [u32; 2]| world.soil_sample_at(at);
        let one = BTreeSet::from([Cell { x: 0, z: -1 }]);
        let cut = edit.clone().in_cells(&one, 8.0, &place);
        assert_eq!(cut.set.len(), 18, "the three columns of cell (0, -1)");
        assert!(cut.set.iter().all(|sample| sample.at[0] >= 128));
        assert_eq!(cut.gone, vec![[130, 116]]);
        let both = BTreeSet::from([Cell { x: -1, z: -1 }, Cell { x: 0, z: -1 }]);
        assert_eq!(edit.clone().in_cells(&both, 8.0, &place), edit);
        let elsewhere = BTreeSet::from([Cell { x: 5, z: 5 }]);
        assert!(edit.in_cells(&elsewhere, 8.0, &place).is_empty());
    }

    #[test]
    fn a_change_of_the_terrain_is_a_difference_of_the_strokes_and_the_recipe_when_it_moved() {
        let mut before = flat(64.0);
        before.edits = vec![stroke([0.0, 0.0], 1.0), stroke([5.0, 0.0], 2.0)].into();
        before.validate().unwrap();
        assert!(TerrainChange::between(Some(&before), Some(&before)).is_none());
        assert!(TerrainChange::between(None, None).is_none());
        // A stroke appended: the client keeps the two it holds and takes the third.
        let mut now = before.clone();
        now.edits.push(stroke([-5.0, 0.0], 0.5));
        let added = TerrainChange::between(Some(&before), Some(&now)).unwrap();
        assert_eq!(
            added,
            TerrainChange::Strokes {
                keep: 2,
                set: vec![stroke([-5.0, 0.0], 0.5)],
                rest: None,
            }
        );
        assert_eq!(added.strokes(), 1);
        assert_eq!(added.applied(Some(&before)).unwrap(), Some(now.clone()));
        // The first one taken out: both strokes after it come again.
        let mut now = before.clone();
        now.edits.remove(0);
        let removed = TerrainChange::between(Some(&before), Some(&now)).unwrap();
        assert_eq!(
            removed,
            TerrainChange::Strokes {
                keep: 0,
                set: vec![stroke([5.0, 0.0], 2.0)],
                rest: None,
            }
        );
        assert_eq!(removed.applied(Some(&before)).unwrap(), Some(now.clone()));
        // The recipe moved under the same strokes: it travels whole, with no stroke.
        let mut now = before.clone();
        now.material = Some("earth".to_string());
        let repainted = TerrainChange::between(Some(&before), Some(&now)).unwrap();
        assert_eq!(
            repainted,
            TerrainChange::Strokes {
                keep: 2,
                set: Vec::new(),
                rest: Some(TerrainRest::of(&now)),
            }
        );
        assert_eq!(repainted.applied(Some(&before)).unwrap(), Some(now.clone()));
        // Gone, and whole as a join gives it.
        assert_eq!(
            TerrainChange::between(Some(&before), None),
            Some(TerrainChange::Gone)
        );
        assert_eq!(
            TerrainChange::between(None, Some(&now)),
            Some(TerrainChange::whole(&now))
        );
        assert_eq!(
            TerrainChange::whole(&now).applied(None).unwrap(),
            Some(now.clone())
        );
        assert_eq!(TerrainChange::Gone.applied(Some(&now)).unwrap(), None);
        // An edit that keeps what the client does not hold, or gives strokes to a world
        // without a terrain or a recipe, is an error that says so.
        let bare = flat(64.0);
        let refused = added.applied(Some(&bare)).unwrap_err().to_string();
        assert!(refused.contains("keeps 2 strokes"), "{refused}");
        // So with a recipe beside: the strokes kept are looked for before it is laid under.
        let refused = repainted.applied(Some(&bare)).unwrap_err().to_string();
        assert!(refused.contains("keeps 2 strokes"), "{refused}");
        let refused = added.applied(None).unwrap_err().to_string();
        assert!(refused.contains("no recipe"), "{refused}");
        // The strokes as they travel.
        let Message::Document(edit) = Message::Document(Box::new(DocEdit {
            terrain: Some(added.clone()),
            ..empty_edit()
        })) else {
            panic!("not a document");
        };
        let Message::Document(back) = Message::decode(edit_text(&edit).as_bytes()).unwrap() else {
            panic!("not a document");
        };
        assert_eq!(back.terrain, Some(added));
    }

    #[test]
    fn a_heightmap_keeps_the_samples_a_client_holds_and_takes_none_from_a_message() {
        let samples = gamecraft_world::Heightmap::from_samples(3, 3, |c, r| {
            f64::from(c) + 10.0 * f64::from(r)
        })
        .unwrap();
        let content = gamecraft_world::Heightmap::content_text(samples.content_hash());
        let mut held = flat(64.0);
        held.source = TerrainSource::Heightmap {
            cols: 3,
            rows: 3,
            content: content.clone(),
            tiles: samples.clone(),
        };
        held.validate().unwrap();
        // The same heightmap under other strokes: the samples are the client's own.
        let mut now = held.clone();
        now.edits.push(stroke([1.0, 1.0], 1.0));
        let change = TerrainChange::between(Some(&held), Some(&now)).unwrap();
        assert_eq!(
            change,
            TerrainChange::Strokes {
                keep: 0,
                set: now.edits.to_vec(),
                rest: None
            }
        );
        let after = change.applied(Some(&held)).unwrap().unwrap();
        assert_eq!(after.heightmap(), Some(&samples));
        // Another heightmap: a message carries no samples, so what comes has none, and
        // says it needs them (the server never sends one: `NetServer` counts it).
        let rest = TerrainRest {
            source: TerrainSource::Heightmap {
                cols: 3,
                rows: 3,
                content: "0000000000000000".to_string(),
                tiles: gamecraft_world::Heightmap::new(),
            },
            ..TerrainRest::of(&held)
        };
        let come = TerrainChange::Strokes {
            keep: 0,
            set: Vec::new(),
            rest: Some(rest),
        };
        let after = come.applied(Some(&held)).unwrap().unwrap();
        assert!(after.needs_samples());
    }

    fn empty_edit() -> DocEdit {
        DocEdit {
            journal: 1,
            command: None,
            next_entity_id: 1,
            entities: Vec::new(),
            environment: None,
            scenario: None,
            soils: None,
            soil: None,
            terrain: None,
        }
    }

    fn edit_text(edit: &DocEdit) -> String {
        String::from_utf8(Message::Document(Box::new(edit.clone())).encode().unwrap()).unwrap()
    }

    #[test]
    fn a_change_of_the_terrain_that_is_not_well_formed_is_an_error_never_a_panic() {
        let with = |terrain: Value| {
            json!({
                "doc": {
                    "journal": 1, "next_entity_id": 1, "entities": [], "terrain": terrain
                }
            })
            .to_string()
        };
        for terrain in [
            json!(3),
            json!([]),
            json!({"cleared": true, "keep": 1}),
            json!({"keep": 1}),
            json!({"keep": -1, "edits": []}),
            json!({"keep": 0.5, "edits": []}),
            json!({"edits": []}),
            json!({"keep": 0, "edits": 3}),
            json!({"keep": 0, "edits": [{"op": "raise"}]}),
            json!({"keep": 0, "edits": [{"op": "nope"}]}),
            json!({"keep": 0, "edits": [], "rest": 3}),
            json!({"keep": 0, "edits": [], "other": 1}),
        ] {
            let refused = Message::decode(with(terrain).as_bytes())
                .unwrap_err()
                .to_string();
            assert!(!refused.is_empty(), "{refused}");
        }
        // The cap of the document bounds a message: one stroke more is an error that names it.
        let too_many: Vec<Value> = (0..=MAX_TERRAIN_STROKES)
            .map(|i| json!({"op": "raise", "center": [i, 0], "radius_m": 1, "strength_m": 1}))
            .collect();
        for terrain in [
            json!({"keep": 0, "edits": too_many}),
            json!({"keep": MAX_TERRAIN_STROKES + 1, "edits": []}),
        ] {
            match Message::decode(with(terrain).as_bytes()) {
                Err(NetError::TooLarge { max, .. }) => assert_eq!(max, MAX_TERRAIN_STROKES),
                other => panic!("not the cap's error: {other:?}"),
            }
        }
        // A stroke that is not valid reads, and is refused before a client holds it: the
        // terrain that comes out of an edit is checked as a document's is, so a radius
        // under nought or a paint that names a layer the terrain lacks never builds.
        for stroke in [
            json!({"op": "raise", "center": [0, 0], "radius_m": -1, "strength_m": 1}),
            json!({"op": "paint", "layer": "grass", "center": [0, 0], "radius_m": 2}),
        ] {
            let text = with(json!({"keep": 0, "edits": [stroke]}));
            let Message::Document(edit) = Message::decode(text.as_bytes()).unwrap() else {
                panic!("not a document: {text}");
            };
            let refused = edit
                .terrain
                .unwrap()
                .applied(Some(&flat(64.0)))
                .unwrap_err()
                .to_string();
            assert!(refused.contains("not valid"), "{refused}");
        }
    }

    /// Id 0 is nobody (`EntityId::NOBODY`): no record brings an entity in under it.
    #[test]
    fn a_record_of_entity_0_is_refused() {
        let nobody = Entity {
            id: EntityId::NOBODY,
            ..entity()
        };
        let text = Message::Records(vec![(EntityId::NOBODY, Some(nobody))])
            .encode()
            .unwrap();
        let e = Message::decode(&text).unwrap_err().to_string();
        assert!(e.contains("entity 0") && e.contains("start at 1"), "{e}");
    }

    #[test]
    fn malformed_messages_are_errors_never_panics() {
        for text in [
            "",
            "[]",
            "{}",
            r#"{"a": 1, "b": 2}"#,
            r#"{"request": 1}"#,
            r#"{"request": {"id": -1, "method": "x"}}"#,
            r#"{"reply": {"id": 1, "ok": 3}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [[1]]}}"#,
            r#"{"records": [[1, {"id": 2}]]}"#,
            r#"{"records": [["x", null]]}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "scenario": 3}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "scenario": {"vars": []}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "scenario": {"vars": {"a": null}, "objectives": []}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "scenario": {"vars": {}, "objectives": [{"id": 1}]}}}"#,
            r#"{"nothing": {}}"#,
            r#"{"notice": 1}"#,
            r#"{"notice": {}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": ""}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": null, "until_s": 1, "text": "a"}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "to": "tag:"}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "to": "Scout"}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "to": -3}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "recipients": [1, "x"]}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "recipients": 3}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "key": "k"}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "args": {}}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "key": "k", "args": [["x", [1]]]}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "key": "k", "args": [["x"]]}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "key": "k", "args": [["x", 1], 3]}}"#,
            r#"{"notice": {"until_tick": 2, "shown_at_s": 0, "until_s": 1, "text": "a", "role": 3}}"#,
            r#"{"notice": {"until_tick": -2, "shown_at_s": 0, "until_s": 1, "text": "a"}}"#,
            r#"{"seat": 1}"#,
            r#"{"seat": {"id": 1, "role": "warden", "entities": []}}"#,
            r#"{"seat": {"id": 1, "role": "player", "entities": ["x"]}}"#,
            r#"{"seat": {"id": 1, "role": "player"}}"#,
            r#"{"seat": {"role": "player", "entities": []}}"#,
            r#"{"resident": 1}"#,
            r#"{"resident": {}}"#,
            r#"{"resident": {"cell_m": 0, "cells": [], "drop_rest": false}}"#,
            r#"{"resident": {"cell_m": 16385, "cells": [], "drop_rest": false}}"#,
            r#"{"resident": {"cell_m": 512, "cells": [[0, 0], 3], "drop_rest": false}}"#,
            r#"{"resident": {"cell_m": 512, "cells": [[0, "x"]], "drop_rest": false}}"#,
            r#"{"resident": {"cell_m": 512, "cells": [[0, 0, 0]], "drop_rest": false}}"#,
            r#"{"resident": {"cell_m": 512, "cells": [[0]], "drop_rest": false}}"#,
            r#"{"resident": {"cell_m": 512, "cells": [[1.5, 0]], "drop_rest": false}}"#,
            r#"{"resident": {"cell_m": 512, "cells": [], "drop_rest": "yes"}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": 3}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": []}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"set": 3}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"gone": 3}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"set": [3]}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"set": [{"at": [1]}]}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"set": [{"cut_m": 0}]}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"gone": [3]}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"gone": [[1]]}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"gone": [[1, 2, 3]]}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"gone": [[1, "x"]]}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"gone": [[1, -2]]}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"gone": [[1, 1.5]]}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soil": {"set": [], "other": 1}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soils": 3}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soils": {"sand": 3}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "soils": {"sand": {"other": 1}}}}"#,
        ] {
            assert!(Message::decode(text.as_bytes()).is_err(), "{text}");
        }
    }

    #[test]
    fn the_cells_of_a_resident_message_are_sorted_and_once() {
        let body = serde_json::from_value(json!({
            "cell_m": 64,
            "cells": [[3, -1], [0, 0], [3, -1], [-2, 5]],
            "drop_rest": false
        }))
        .unwrap();
        let cells = ResidentCells::from_json(body).unwrap();
        assert_eq!(
            cells,
            ResidentCells {
                cell_m: 64.0,
                cells: vec![
                    Cell { x: -2, z: 5 },
                    Cell { x: 0, z: 0 },
                    Cell { x: 3, z: -1 }
                ],
                drop_rest: false
            }
        );
        // More cells than one update may look at is an error, not a memory the sender chose.
        let many: Vec<Value> = (0..=MAX_RESIDENT_CELLS).map(|i| json!([i, 0])).collect();
        assert!(
            Message::decode(
                json!({"resident": {"cell_m": 64, "cells": many, "drop_rest": false}})
                    .to_string()
                    .as_bytes()
            )
            .is_err()
        );
        let most: Vec<Value> = (0..MAX_RESIDENT_CELLS).map(|i| json!([i, 0])).collect();
        assert!(
            Message::decode(
                json!({"resident": {"cell_m": 64, "cells": most, "drop_rest": false}})
                    .to_string()
                    .as_bytes()
            )
            .is_ok()
        );
    }

    #[test]
    fn a_notice_over_its_caps_is_refused_before_it_travels() {
        let long = Notice {
            text: "x".repeat(MAX_NOTICE_TEXT_BYTES + 1),
            ..notice()
        };
        assert!(matches!(
            Message::Notice(Box::new(long)).encode(),
            Err(NetError::TooLarge { .. })
        ));
        let long = Notice {
            by_key: Some(Keyed {
                key: "k".repeat(MAX_NOTICE_NAME_BYTES + 1),
                args: Vec::new(),
            }),
            ..notice()
        };
        assert!(matches!(
            Message::Notice(Box::new(long)).encode(),
            Err(NetError::TooLarge { .. })
        ));
        let many = Notice {
            recipients: Some(vec![EntityId(1); MAX_RECIPIENTS + 1]),
            ..notice()
        };
        assert!(
            Message::decode(&Message::Notice(Box::new(many)).encode().unwrap()).is_err(),
            "the reader caps what the writer did not"
        );
    }

    #[test]
    fn a_notice_is_listed_as_sim_state_lists_a_message() {
        let listed = notice().listed(Some(300));
        assert_eq!(listed["text"], "The ember changed hands.");
        assert_eq!(listed["to"], "tag:player");
        assert_eq!(listed["recipients"], json!([3, 4]));
        assert_eq!(listed["key"], "hearthward.msg_passed");
        assert_eq!(
            listed["args"],
            json!({"who": "Ana", "passes": 2, "cold": false})
        );
        assert_eq!(listed["role"], "objective");
        assert_eq!(listed["shown_at_s"], 2.0);
        assert_eq!(listed["until_s"], 6.0);
        assert_eq!(listed["until_tick"], 480);
        assert_eq!(listed["left_s"], 3.0);
        // Past its time nothing is left, never a negative time.
        assert_eq!(notice().listed(Some(900))["left_s"], 0.0);
        assert_eq!(notice().listed(None)["left_s"], Value::Null);
        assert!(notice().is_for(EntityId(4)));
        assert!(!notice().is_for(EntityId(5)));
        let everyone = Notice {
            to: None,
            recipients: None,
            ..notice()
        };
        assert!(everyone.is_for(EntityId(5)));
    }
}
