//! The world document and its `.gamecraft` JSON format.

use crate::attachments::{Socket, Sockets};
use crate::audio::AudioEnvironment;
use crate::decompose::{Decompose, ModelDecomposition};
use crate::deformation::Deformation;
use crate::error::Ctx;
use crate::format::{Format, Read};
use crate::held::{HeldModel, HeldModels};
use crate::instance::{ChildEdit, Lookup, Pending, Written, mark_written, place_derived};
use crate::layers::{self, Layers};
use crate::limits::{
    ACTUATOR_CHAIN_MAX, MAX_ENTITIES, MAX_HIERARCHY_DEPTH, MAX_MATERIALS, MAX_PHYSICS_JOINTS,
    MAX_PREFABS, MAX_RIGID_BODIES, MAX_SHEETS, MAX_TOOLS, MAX_VEHICLES, TILEMAPS_MAX,
};
use crate::material::{Material, MaterialUsers, UnknownMaterial, unknown_material};
use crate::measured::{Copies, Kept, Measure, Measured};
use crate::mixer::Audio;
use crate::model::{
    MAX_COLLIDER_NAME_CHARS, MAX_MODEL_CLIPS, MAX_MODEL_NODES, MAX_MODEL_PARTS, Model, ModelClip,
    ModelClips, ModelCollider, ModelHull, ModelHulls, ModelMesh, ModelMeshes, ModelPart, NodePart,
    Nodes,
};
use crate::network::Network;
use crate::prefab::{check_components, check_removed, place_child, relative, same_turn};
use crate::runoff::Runoff;
use crate::sides::{Relation, Sides};
use crate::soil::{SoilEntry, SoilLayer};
use crate::sound::Sound;
use crate::sprite::{Sheet, frame_out_of_range, is_sheet_name, unknown_sheet};
use crate::store::EntityMap;
use crate::surface::Surface;
use crate::terrain::Shared;
use crate::{
    Ammo, Component, Entity, EntityDraft, EntityId, Environment, HeightField, Heightmap, Inside,
    MarkingKind, ModelBounds, ModelBox, Objective, Prefab, Scale, Script, Spawn, Spawned, Terrain,
    Timer, Trigger, VarValue, View, WorldError,
};
use gamecraft_math::Orientation;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// How the writer of the document's text reads an entity: the world's own, or the same seen
/// another way (`World::write`).
pub(crate) type Seen<'r, 'w> = &'r (dyn Fn(EntityId) -> Option<Cow<'w, Entity>> + 'r);

/// What differs between a world and an earlier copy of it, when their entities can be
/// compared one by one ([`World::changes_since`]): what is derived from the entities and kept
/// up to date in place is brought up to date for these and nothing else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The entities that are new or not the very ones of the earlier world, in id order.
    pub changed: Vec<EntityId>,
    /// The entities of the earlier world that are gone, in id order.
    pub removed: Vec<EntityId>,
}

impl Changes {
    /// Every entity the change touched: the changed and the removed, in id order, each once.
    /// What was derived from them is out of date for these, whether they are still there or
    /// not.
    pub fn touched(&self) -> Vec<EntityId> {
        merged(self.changed.clone(), self.removed.clone())
    }
}

/// The version of the `.gamecraft` file format this crate reads and writes.
pub const FORMAT_VERSION: u32 = 1;

/// The `.gamecraft` document's format: its version key, the version this engine writes
/// ([`FORMAT_VERSION`]) and the steps from older versions. Every document ever written is
/// version 1, so there are no steps: a new optional key does not move the version
/// (`docs/design/formats.md`).
pub const DOCUMENT_FORMAT: Format = Format {
    kind: "the world document",
    key: "gamecraft",
    current: FORMAT_VERSION,
    steps: &[],
};

/// Most candidates listed in a [`WorldError::NotFound`] or [`WorldError::Ambiguous`].
const MAX_CANDIDATES: usize = 10;

/// Whether the document leaves its `runoff` section out: absent, or saying nothing.
fn runoff_unsaid(runoff: &Option<Runoff>) -> bool {
    runoff.as_ref().is_none_or(Runoff::is_default)
}

/// A world: terrain recipe, environment, entities and the scenario. The source of truth of a
/// game world.
///
/// Entities live in id order; ids are handed out by [`World::add_entity`] from a counter that
/// only grows, so an id is never reused within a document, not even after
/// [`World::remove_entity`] or a save and load.
#[derive(Clone, Debug, PartialEq)]
pub struct World {
    /// Name of the world, at most 200 characters.
    pub name: String,
    /// The world seed, from which every generator derives its own random stream.
    pub seed: u64,
    /// The terrain recipe; `None` means no ground.
    pub terrain: Option<Terrain>,
    /// Time, place and weather.
    pub environment: Environment,
    /// How the world is seen when it is played in a window: the view it starts in, whether the
    /// third person may be chosen, the crosshair.
    pub view: View,
    /// The scenario's variables, by name: numbers, booleans or strings. Commands set them;
    /// trigger conditions read them.
    pub vars: BTreeMap<String, VarValue>,
    /// The scenario's objectives, in the order given; ids unique.
    pub objectives: Vec<Objective>,
    /// The scenario's timers, in the order given; ids unique. Named countdowns that commands
    /// start and the simulation runs down.
    pub timers: Vec<Timer>,
    /// The scenario's triggers, in the order given (the order they run in); ids unique. A
    /// list the copies of the world share until one of them changes it ([`Shared`]), like
    /// the scripts and the prefabs: a copy of a world costs none of them.
    pub triggers: Shared<Trigger>,
    /// The scenario's scripts, identified by id.
    pub scripts: Shared<Script>,
    /// How sound travels: what may be heard, and what a step and an impact sound like
    /// (`sound`, `docs/design/sound.md`). `None`: a shot is heard within its launcher's
    /// `sound_range_m` and nothing else sounds, as every world did before.
    pub sound: Option<Sound>,
    /// How a shared world treats its players (`network`, `docs/design/networking.md`): what
    /// becomes of a dropped player's characters and how long its seat waits. `None`: a
    /// network server keeps its own configuration.
    pub network: Option<Network>,
    /// The prefabs entities are placed from, in the order given; ids unique. Change them
    /// with [`World::put_prefab`] and [`World::remove_prefab`], which keep the instances in
    /// step.
    pub prefabs: Shared<Prefab>,
    /// Where a sound is heard: the environment outside every `audio_zone` and the window's
    /// HDR mix (`audio_environment`, `docs/design/sound.md`, *Zones*). `None`: the defaults,
    /// and the file writes none.
    pub audio_environment: Option<AudioEnvironment>,
    /// The mixer as data (`audio`, `docs/design/sound.md`, *Music and the mixer*): the buses
    /// beyond the built-in ones, the music tracks and the ducks. `None`: the built-in buses
    /// alone, and the file writes none.
    pub audio: Option<Audio>,
    /// The collision layers of the world ([`crate::layers`]): up to 16 names, `default`
    /// always among them, that a body's, a solid shape's and a character's `layer` and
    /// `collides_with` name. `None`: only `default`, as every world had.
    pub physics: Option<Layers>,
    /// The materials of the world, by name: what its surfaces are made of where a projectile
    /// meets them, and how hard each is to go through ([`crate::material`]). Named by a
    /// `material` component, by the terrain and by the collider nodes of model assets. Empty:
    /// every surface stops every round, and the file writes none.
    pub materials: BTreeMap<String, Material>,
    /// What a tyre finds on what the world is made of, by the name of a material
    /// ([`crate::surface`]): the share of its grip the surface leaves and its rolling
    /// resistance. Empty: the engine's surfaces by name and full grip for any other, and the
    /// file writes none.
    pub surfaces: BTreeMap<String, Surface>,
    /// The soils of the world, by name ([`crate::soil`]): what each changes of the engine's
    /// soil of that name, and whole for a soil the engine does not know. Empty: the engine's
    /// six, and the file writes none.
    pub soils: BTreeMap<String, SoilEntry>,
    /// The ground a tool moved ([`crate::soil`]): per height sample of the terrain, how deep
    /// the firm ground was cut and how high loose soil lies on it. `None`: nothing was moved,
    /// and the file writes none.
    pub soil: Option<SoilLayer>,
    /// The ruts the wheels of a run left in soft ground ([`crate::deformation`]): state of
    /// the running world, which the document holds only where a session kept the result of a
    /// run. `None`: no rut is kept, and the file writes none.
    pub deformation: Option<Deformation>,
    /// Water that runs over the terrain ([`crate::runoff`], `docs/design/run-water.md`): the
    /// layer's numbers and the water standing on the ground where nobody plays. While the
    /// world plays the document keeps no cell of it: the layer is the running world's.
    /// `None`: the world says nothing of it, and the file writes none.
    pub runoff: Option<Runoff>,
    /// The sheets of the world, by name: the images of its packs cut into frames, which the
    /// `sprite` and `tilemap` components show ([`crate::sprite`]). Empty: the file writes
    /// none.
    pub sheets: BTreeMap<String, Sheet>,
    /// How the sides of the world stand to each other (`sides`, [`crate::sides`]): a relation
    /// per pair and a default for the rest. Empty: two sides are enemies and a side is its own
    /// friend, as every world's were, and the file writes none.
    pub sides: Sides,
    /// Shared between copies of the world: copying a world, or changing one entity of a
    /// copy, costs O(log n), not O(n) (`store.rs`).
    pub(crate) entities: EntityMap,
    pub(crate) next_entity_id: EntityId,
    /// What the host handed over beside the document, never written to the file
    /// ([`crate::measured`]): what it measured of the model assets (their bounding boxes,
    /// collision parts with what each is made of, convex hulls, triangles, convex parts,
    /// default colliders, sockets, holds, named nodes and clips, each by asset path) and the
    /// catalogs of the packs (ammunition, marking kinds, effect presets, each by id).
    measured: Measured,
    /// Counts the copies of worlds ([`crate::world_copies`]); holds nothing.
    copies: Copies,
}

/// How much of a document [`World::to_text`] writes around the entities it is handed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// All of it.
    Whole,
    /// The fields written before the entities but the prefabs; the prefabs and the fields
    /// after the entities as an empty document's.
    Head,
    /// The prefabs; every other field as an empty document's.
    Prefabs,
    /// The fields written after the entities; those before them as an empty document's.
    Tail,
}

/// A world document, typed: the `.gamecraft` file layout, in the order the fields are
/// written. [`World::from_json`] and [`World::from_value`] read it from JSON, and a host
/// that assembles a document from many files (a project's layers and cells) and has its
/// entities typed already hands it to [`World::from_document`]: the same checks and the
/// same errors, with no JSON value built per entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    /// The format version, [`FORMAT_VERSION`]. A document without the key is version 1, so the
    /// field takes that when it is absent: the version was read before this layout
    /// ([`DOCUMENT_FORMAT`]), and anything but the current version was refused or brought up
    /// by then.
    #[serde(default = "format_version")]
    pub gamecraft: u32,
    #[serde(default)]
    pub name: String,
    /// The world seed, from which every generator derives its own random stream.
    #[serde(default)]
    pub seed: u64,
    /// The terrain recipe; `None` means no ground.
    #[serde(default)]
    pub terrain: Option<Terrain>,
    /// Time, place and weather.
    #[serde(default)]
    pub environment: Environment,
    /// Absent when it is the default ([`View::is_default`]), so a world that says nothing
    /// about it writes the text it always wrote.
    #[serde(default, skip_serializing_if = "View::is_default")]
    pub view: View,
    /// The prefabs, in the order given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefabs: Vec<Prefab>,
    /// Absent: one more than the highest entity id.
    #[serde(default)]
    pub next_entity_id: Option<EntityId>,
    /// True when the children of prefab instances are derived from their prefabs and only
    /// their differences are written (`instance.rs`); absent in files of earlier engines,
    /// which write every child in full.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub derived_children: bool,
    /// The entities, as the file holds them; the world places them in id order.
    #[serde(default)]
    pub entities: Vec<EntityFile>,
    /// The scenario's variables, by name.
    #[serde(
        default,
        deserialize_with = "crate::scenario::deserialize_vars",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub vars: BTreeMap<String, VarValue>,
    /// The scenario's objectives, in the order given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objectives: Vec<Objective>,
    /// The scenario's triggers, in the order they run in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<Trigger>,
    /// Event scripts, absent from documents without scripts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<Script>,
    /// The scenario's timers; absent in files of engines without timers, which write none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timers: Vec<Timer>,
    /// Absent when the world has none, so a world without materials writes the text it always
    /// did.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, Material>,
    /// Absent when the world has none, so a world without surfaces writes the text it always
    /// did.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<String, Surface>,
    /// Absent when the world has none, so a world without soils writes the text it always
    /// did (`docs/design/soil.md`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub soils: BTreeMap<String, SoilEntry>,
    /// Absent when no ground was moved, so a world without a soil layer writes the text it
    /// always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soil: Option<SoilLayer>,
    /// Absent when the document keeps no rut, so a world without a deformation layer writes
    /// the text it always wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deformation: Option<Deformation>,
    /// Absent when the world says nothing of water that runs over the terrain, so a world
    /// without it writes the text it always wrote (`docs/design/run-water.md`).
    #[serde(default, skip_serializing_if = "runoff_unsaid")]
    pub runoff: Option<Runoff>,
    /// Absent when the world has no sheets, so it writes the text it always did
    /// (`docs/design/sprites.md`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sheets: BTreeMap<String, Sheet>,
    /// How the sides stand to each other (`sides`, [`crate::sides`]); absent where the section
    /// says nothing, so a world of an engine without it loads with the defaults and writes the
    /// text it always wrote.
    #[serde(default, skip_serializing_if = "Sides::is_empty")]
    pub sides: Sides,
    /// Absent when the world hears as every world did before, so it writes the text it
    /// always wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<Sound>,
    /// Absent when the world says nothing of how it is shared, so it writes the text it
    /// always wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<Network>,
    /// Absent when the world says nothing about where sound is heard, so it writes the text
    /// it always wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_environment: Option<AudioEnvironment>,
    /// Absent when the world says nothing of its mixer, so it writes the text it always wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<Audio>,
    /// Absent when the world names no layer besides `default`, so it writes the text it
    /// always wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<Layers>,
}

/// The format version of a document that does not say it: the first version.
fn format_version() -> u32 {
    FORMAT_VERSION
}

fn default_scale() -> Scale {
    Scale::ONE
}

/// An entity as a document holds it ([`Document::entities`]): an instance of a prefab keeps
/// its prefab and overrides instead of its components.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityFile {
    /// The entity's id, unique in the document and below the document's `next_entity_id`.
    pub id: EntityId,
    /// The entity's name; empty when the document gives none.
    #[serde(default)]
    pub name: String,
    /// Where the entity stands, in metres.
    #[serde(default)]
    pub position: [f64; 3],
    /// How the entity is turned around y, in degrees.
    #[serde(default)]
    pub rotation_y_deg: f64,
    /// The entity's pitch, in degrees; absent when it is 0, so a world that is not tilted
    /// writes the text it always wrote.
    #[serde(default, skip_serializing_if = "crate::entity::is_zero")]
    pub pitch_deg: f64,
    /// The entity's roll, in degrees; absent when it is 0.
    #[serde(default, skip_serializing_if = "crate::entity::is_zero")]
    pub roll_deg: f64,
    /// The entity's scale.
    #[serde(default = "default_scale")]
    pub scale: Scale,
    /// The prefab the entity is an instance of, when it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<String>,
    /// The entity's parent, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<EntityId>,
    /// The layer the entity is on; `None` is the world's default layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// The entity's own components; an instance of a prefab has none here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<Vec<Component>>,
    /// What an instance replaces of its prefab's components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Vec<Component>>,
    /// The component types the instance does not have though its prefab does (since
    /// 2026-12-26): what `entity.remove_component` took off it, kept so that a later change
    /// of the prefab does not bring them back. Only for an instance, each a type the prefab
    /// has; written only when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_components: Option<Vec<String>>,
    /// An instance's children by prefab child (`null`: removed), when they are not the ids
    /// it was spawned with. Read only from a document with `derived_children` set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Option<EntityId>>>,
    /// What differs in an instance's children from what its prefab places.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_edits: Option<Vec<ChildEdit>>,
}

impl EntityFile {
    /// The file form of `e`; `prefab` is the prefab it names, if it names one.
    fn of(e: &Entity, prefab: Option<&Prefab>) -> EntityFile {
        let (components, overrides, removed) = match prefab {
            Some(p) => {
                let overrides = p.overrides_of(&e.components);
                let removed = p.removed_of(&e.components);
                (
                    None,
                    (!overrides.is_empty()).then_some(overrides),
                    (!removed.is_empty()).then_some(removed),
                )
            }
            None => (Some(e.components.clone()), None, None),
        };
        EntityFile {
            id: e.id,
            name: e.name.clone(),
            position: e.position,
            rotation_y_deg: e.rotation_y_deg,
            pitch_deg: e.pitch_deg,
            roll_deg: e.roll_deg,
            scale: e.scale,
            prefab: e.prefab.clone(),
            parent: e.parent,
            layer: e.layer.clone(),
            components,
            overrides,
            removed_components: removed,
            children: None,
            child_edits: None,
        }
    }

    /// The entity, its components materialised from its prefab in `prefabs`.
    fn into_entity(self, prefabs: &[Prefab]) -> Result<Entity, WorldError> {
        let ctx = Ctx::entity(self.id);
        let components = match &self.prefab {
            Some(id) => {
                if self.components.is_some() {
                    return Err(ctx.invalid(
                        "components",
                        "given",
                        format!(
                            "an entity placed from prefab \"{id}\" takes its prefab's \
                             components; give its own as `overrides`, which replace the \
                             prefab's components of the same type"
                        ),
                    ));
                }
                let prefab = prefabs
                    .iter()
                    .find(|p| p.id == *id)
                    .ok_or_else(|| unknown_prefab(ctx, id, prefabs))?;
                let overrides = self.overrides.unwrap_or_default();
                check_components(&overrides, "overrides").map_err(|e| in_entity(e, self.id))?;
                let removed = self.removed_components.unwrap_or_default();
                check_removed(&removed, &overrides, "removed_components")
                    .map_err(|e| in_entity(e, self.id))?;
                prefab.without(&overrides, &removed)
            }
            None => {
                if self.overrides.is_some() {
                    return Err(ctx.invalid(
                        "overrides",
                        "given",
                        "overrides belong to an entity placed from a prefab; give `prefab`, \
                         or put the components in `components`",
                    ));
                }
                if self.removed_components.is_some() {
                    return Err(ctx.invalid(
                        "removed_components",
                        "given",
                        "removed_components belong to an entity placed from a prefab; give \
                         `prefab`, or leave the components out of `components`",
                    ));
                }
                self.components.unwrap_or_default()
            }
        };
        Ok(Entity {
            id: self.id,
            name: self.name,
            position: self.position,
            rotation_y_deg: self.rotation_y_deg,
            pitch_deg: self.pitch_deg,
            roll_deg: self.roll_deg,
            scale: self.scale,
            prefab: self.prefab,
            parent: self.parent,
            layer: self.layer,
            prefab_child: None,
            components,
        })
    }
}

/// The error of an entity that names a prefab that does not exist.
fn unknown_prefab(ctx: Ctx, id: &str, prefabs: &[Prefab]) -> WorldError {
    let known: Vec<&str> = prefabs
        .iter()
        .take(MAX_CANDIDATES)
        .map(|p| p.id.as_str())
        .collect();
    let expected = if known.is_empty() {
        "no prefab has that id; the world has no prefabs".to_string()
    } else {
        format!(
            "no prefab has that id; the prefabs are: {}",
            known.join(", ")
        )
    };
    ctx.invalid("prefab", format!("{id:?}"), expected)
}

/// `e` as an error of entity `id`.
fn in_entity(e: WorldError, id: EntityId) -> WorldError {
    match e {
        WorldError::Invalid {
            field,
            value,
            expected,
            ..
        } => WorldError::Invalid {
            entity: Some(id),
            field,
            value,
            expected,
        },
        other => other,
    }
}

/// Reads only the format version, ignoring everything else, so a document of another
/// version is reported as such rather than as a list of unknown fields.
#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default)]
    gamecraft: Option<serde_json::Value>,
}

/// The error for text that is valid JSON but not an object, so not a document.
fn not_an_object() -> WorldError {
    WorldError::Json {
        message: "a world document is a JSON object".to_string(),
        line: 0,
        column: 0,
    }
}

/// An entity's placement: its base position, how it is turned and its scale.
type Pose = ([f64; 3], Orientation, Scale);

/// Where an entity stood before a move of its tree and where it stands after it.
#[derive(Clone, Copy)]
struct Moved {
    from: Pose,
    to: Pose,
}

impl World {
    /// An empty world: no terrain, the default environment, no entities, next id 1.
    pub fn new(name: &str, seed: u64) -> World {
        World {
            name: name.to_string(),
            seed,
            terrain: None,
            environment: Environment::default(),
            view: View::default(),
            vars: BTreeMap::new(),
            objectives: Vec::new(),
            timers: Vec::new(),
            triggers: Shared::default(),
            scripts: Shared::default(),
            sound: None,
            network: None,
            audio_environment: None,
            audio: None,
            physics: None,
            prefabs: Shared::default(),
            materials: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            soils: BTreeMap::new(),
            soil: None,
            deformation: None,
            runoff: None,
            sheets: BTreeMap::new(),
            sides: Sides::default(),
            entities: EntityMap::default(),
            next_entity_id: EntityId(1),
            measured: Measured::default(),
            copies: Copies,
        }
    }

    /// Everything the host handed this world beside its document ([`Measured`]): what a
    /// world made apart from this one takes to have the same ([`World::share_measured`]), and
    /// what tells whether two worlds were handed the same ([`Measured::same`]).
    pub fn measured(&self) -> &Measured {
        &self.measured
    }

    /// Takes the kind `what` of what a host handed over from `from`, the
    /// [`World::measured`] of another world, in place of this world's own: the same as
    /// handing this world what the other was handed, without a copy of it. Derived data: it
    /// is not written to the file and does not change the document's text.
    pub fn share_measured(&mut self, what: Measure, from: &Measured) {
        self.measured.take(what, from);
    }

    /// The bounding box of the model asset `asset` (a path inside a pack's `assets/` folder),
    /// as the host derived it; `None` when the host gave none.
    pub fn model_bounds(&self, asset: &str) -> Option<&ModelBounds> {
        self.measured.bounds.get(asset)
    }

    /// Every asset's bounding box the host gave, by path.
    pub fn all_model_bounds(&self) -> &BTreeMap<String, ModelBounds> {
        &self.measured.bounds
    }

    /// Replaces the derived bounding boxes of the model assets (by asset path). Derived data:
    /// it is not written to the file and does not change the document's text. Bounds with a
    /// number that is not finite, or a minimum above the maximum, are left out.
    pub fn set_model_bounds(&mut self, bounds: BTreeMap<String, ModelBounds>) {
        self.measured.bounds = bounds.into_iter().filter(|(_, b)| b.is_valid()).collect();
    }

    /// The collision parts of the model asset `asset`, as the host derived them for the `mesh`
    /// collider; `None` when the host gave none.
    pub fn model_parts(&self, asset: &str) -> Option<&[ModelBox]> {
        self.measured.parts.get(asset).map(Vec::as_slice)
    }

    /// Every asset's collision parts the host gave, by path.
    pub fn all_model_parts(&self) -> &BTreeMap<String, Vec<ModelBox>> {
        &self.measured.parts
    }

    /// Replaces the derived collision parts of the model assets (by asset path), with what
    /// each part is made of: `materials` gives, per asset, a material's name per part in the
    /// order of the parts, as the part's node declares in `extras.gamecraft.material` (a part
    /// without one has `None`, and so has every part of an asset left out of `materials`).
    /// Derived data: neither is written to the file and neither changes the document's text.
    /// An empty list, one with a part that is not finite or with a half extent below 0, or one
    /// longer than [`MAX_MODEL_PARTS`], is left out (the model then collides with nothing as
    /// `mesh`). A material list for an asset without parts is dropped, and one longer than the
    /// asset's parts is cut to them. The parts replace those the world had, and so do their
    /// materials: hand both together.
    pub fn set_model_parts(
        &mut self,
        parts: BTreeMap<String, Vec<ModelBox>>,
        materials: BTreeMap<String, Vec<Option<String>>>,
    ) {
        self.measured.parts = parts
            .into_iter()
            .filter(|(_, list)| !list.is_empty() && list.len() <= MAX_MODEL_PARTS)
            .filter(|(_, list)| {
                list.iter().all(|p| {
                    p.center.iter().chain(&p.half).all(|v| v.is_finite())
                        && p.half.iter().all(|h| *h >= 0.0)
                })
            })
            .collect();
        self.measured.part_materials = materials
            .into_iter()
            .filter_map(|(asset, list)| {
                let count = self.measured.parts.get(&asset)?.len();
                let kept: Vec<Option<String>> = list.into_iter().take(count).collect();
                // A list that names no material is not kept: nothing reads it.
                kept.iter().any(Option::is_some).then_some((asset, kept))
            })
            .collect();
    }

    /// What each collision part of the model asset `asset` is made of, in the order of the
    /// parts: the name its node declares in `extras.gamecraft.material`, `None` where it
    /// declares none. `None` when the host gave none, or the asset has no parts.
    pub fn model_part_materials(&self, asset: &str) -> Option<&[Option<String>]> {
        self.measured.part_materials.get(asset).map(Vec::as_slice)
    }

    /// The materials of the collision parts of every model asset the host gave, by asset path.
    pub fn all_model_part_materials(&self) -> &BTreeMap<String, Vec<Option<String>>> {
        &self.measured.part_materials
    }

    /// The boxes the collider of `entity`'s model meets: its own (the bounding box for `box`;
    /// every part placed for the entity for `mesh`, its bounding box until the host handed
    /// the parts over; the box around each hull for `convex` and each mesh for `trimesh`;
    /// none for `none`), then one per
    /// attachment of it that declares a collider, where the attachment lands
    /// ([`crate::attachments::collider`]), in the order the file lists them, whatever the
    /// model's own collider is: the root's collision is the union of its own and its
    /// attachments'. Nothing without a model. Each usable box goes to `visit`; how many were
    /// given is returned.
    pub fn model_boxes(&self, entity: &Entity, visit: &mut impl FnMut(ModelBox)) -> usize {
        self.model_boxes_with_materials(entity, &mut |b, _| visit(b))
    }

    /// [`World::model_boxes`], and with each box the material its part is made of: the name
    /// the part's node declares in `extras.gamecraft.material` ([`World::set_model_parts`]),
    /// `None` for the bounding box, for a part that declares none and for an attachment's
    /// box. A name the world's `materials` does not have is given as it is. A convex hull and
    /// a mesh are given as the box around them; [`World::model_parts_placed`] gives the hull
    /// and the mesh themselves.
    pub fn model_boxes_with_materials<'m>(
        &'m self,
        entity: &'m Entity,
        visit: &mut impl FnMut(ModelBox, Option<&'m str>),
    ) -> usize {
        self.model_boxes_described(entity, &mut |b, part, _| visit(b, part))
    }

    /// [`World::model_boxes_with_materials`], and with each box the path of the attachment
    /// whose collider it is, its socket names from the entity's model down (valid for the
    /// call: keep a copy to name it later; [`crate::attachments::Attachment::collider`]):
    /// `None` for the entity's own model's boxes, a hull's box around it included. So a ray,
    /// a shot or a query that meets a box names what it met (`hit.attachment`). Nothing is
    /// allocated for an entity without an attachment that has a collider.
    pub fn model_boxes_described<'m>(
        &'m self,
        entity: &'m Entity,
        visit: &mut impl FnMut(ModelBox, Option<&'m str>, Option<&[&str]>),
    ) -> usize {
        let mut given = 0;
        self.model_parts_described(entity, &mut |part, material, attachment| {
            if let Some(b) = part.box_around(entity) {
                visit(b, material, attachment);
                given += 1;
            }
        });
        given
    }

    /// The collider `entity`'s model has: its own, or for `auto` the default its asset's file
    /// declares ([`World::set_model_defaults`]), else `box`. `None` without a model.
    pub fn model_collider<'a>(&'a self, entity: &'a Entity) -> Option<&'a ModelCollider> {
        let model = entity.model()?;
        Some(match &model.collider {
            ModelCollider::Auto => self
                .measured
                .defaults
                .get(&model.asset)
                .unwrap_or(crate::model::the_box()),
            own => own,
        })
    }

    /// Every collider part of `entity`'s model, placed for the entity in the world
    /// ([`ModelPart`]), each with what it is made of (`None` for the bounding box and for a
    /// part that declares no material): the bounding box for `box`; for `mesh` every part
    /// the host handed over, else the bounding box; for `convex` the hull of every collision
    /// mesh of the asset, or of the one `from` names, else the bounding box
    /// ([`World::model_hull_trouble`] says why); for `decomposed` each convex part of every
    /// collision mesh of the asset, else the bounding box
    /// ([`World::model_decomposition_trouble`] says why); for `trimesh` the triangles of every
    /// collision mesh of the asset, else the bounding box ([`World::model_mesh_trouble`] says
    /// why); nothing for `none` or without a model; then
    /// one box per attachment of it that declares a collider, where the attachment lands, of
    /// what the entity is made. How many were given is returned.
    pub fn model_parts_placed<'m>(
        &'m self,
        entity: &Entity,
        visit: &mut impl FnMut(ModelPart, Option<&'m str>),
    ) -> usize {
        self.model_parts_described(entity, &mut |part, material, _| visit(part, material))
    }

    /// [`World::model_parts_placed`], and with each part the path of the attachment whose
    /// collider it is ([`World::model_boxes_described`]): `None` for the entity's own model's
    /// parts, its hulls included.
    pub fn model_parts_described<'m>(
        &'m self,
        entity: &Entity,
        visit: &mut impl FnMut(ModelPart, Option<&'m str>, Option<&[&str]>),
    ) -> usize {
        let Some(model) = entity.model() else {
            return 0;
        };
        let own = self.model_parts_own(entity, model, &mut |part, material| {
            visit(part, material, None)
        });
        let mut given = 0;
        crate::attachments::visit_colliders(
            entity,
            model,
            &self.measured.sockets,
            &mut |path, collider| {
                let orientation = crate::attachments::collider_orientation(collider.rotation);
                visit(
                    ModelPart::Box(ModelBox {
                        center: collider.center,
                        half: collider.half,
                        yaw_deg: orientation.yaw_deg,
                        pitch_deg: orientation.pitch_deg,
                        roll_deg: orientation.roll_deg,
                    }),
                    None,
                    Some(path),
                );
                given += 1;
            },
        );
        own + given
    }

    /// The entity's own model's parts, without those of its attachments, as
    /// [`World::model_parts_placed`] gives them.
    fn model_parts_own<'m>(
        &'m self,
        entity: &Entity,
        model: &Model,
        visit: &mut impl FnMut(ModelPart, Option<&'m str>),
    ) -> usize {
        let collider = self
            .model_collider(entity)
            .unwrap_or(crate::model::the_box());
        match collider {
            ModelCollider::None => 0,
            ModelCollider::Mesh if self.measured.parts.contains_key(&model.asset) => {
                let materials = self.measured.part_materials.get(&model.asset);
                let Some(parts) = self.measured.parts.get(&model.asset) else {
                    return 0;
                };
                let mut given = 0;
                for (i, part) in parts.iter().enumerate() {
                    if let Some(b) = ModelBox::part(entity, part.center, part.half) {
                        let material = materials.and_then(|m| m.get(i)).and_then(Option::as_deref);
                        visit(ModelPart::Box(b), material);
                        given += 1;
                    }
                }
                given
            }
            ModelCollider::Convex { from } => {
                let hulls = self.model_hulls_of(&model.asset, from.as_deref());
                if hulls.is_empty() {
                    return self.give_the_box(entity, visit);
                }
                let scale = entity.scale.times([model.scale; 3]);
                let orientation = entity.orientation();
                let mut given = 0;
                for hull in hulls {
                    let Some(placed) = hull.hull.placed(scale, &orientation, entity.position)
                    else {
                        continue;
                    };
                    visit(ModelPart::Hull(placed), hull.material.as_deref());
                    given += 1;
                }
                if given == 0 {
                    return self.give_the_box(entity, visit);
                }
                given
            }
            ModelCollider::Decomposed(settings) => {
                // One hull per convex part of the asset's meshes, as `convex` gives one per
                // mesh; the bounding box until the parts are made or when there are none.
                let Some(parts) = self
                    .model_decomposition(&model.asset, *settings)
                    .map(|decomposition| &decomposition.parts.hulls)
                    .filter(|parts| !parts.is_empty())
                else {
                    return self.give_the_box(entity, visit);
                };
                let scale = entity.scale.times([model.scale; 3]);
                let orientation = entity.orientation();
                let mut given = 0;
                for hull in parts {
                    let Some(placed) = hull.hull.placed(scale, &orientation, entity.position)
                    else {
                        continue;
                    };
                    visit(ModelPart::Hull(placed), hull.material.as_deref());
                    given += 1;
                }
                if given == 0 {
                    return self.give_the_box(entity, visit);
                }
                given
            }
            ModelCollider::Trimesh => {
                let meshes = self.model_meshes_of(&model.asset);
                if meshes.is_empty() {
                    return self.give_the_box(entity, visit);
                }
                let scale = entity.scale.times([model.scale; 3]);
                let orientation = entity.orientation();
                let mut given = 0;
                for mesh in meshes {
                    let Some(placed) = mesh.mesh.placed(scale, &orientation, entity.position)
                    else {
                        continue;
                    };
                    visit(ModelPart::Mesh(placed), mesh.material.as_deref());
                    given += 1;
                }
                if given == 0 {
                    return self.give_the_box(entity, visit);
                }
                given
            }
            _ => self.give_the_box(entity, visit),
        }
    }

    /// The bounding box of `entity`'s model to `visit`, with no material; how many (0 or 1).
    fn give_the_box<'m>(
        &self,
        entity: &Entity,
        visit: &mut impl FnMut(ModelPart, Option<&'m str>),
    ) -> usize {
        match self.model_box(entity) {
            Some(b) => {
                visit(ModelPart::Box(b), None);
                1
            }
            None => 0,
        }
    }

    /// The hulls of the asset `asset` that a `convex` collider with `from` takes: those named
    /// `from`, or every one when it names none; none until the host hands them over
    /// ([`World::set_model_hulls`]).
    pub fn model_hulls_of<'m>(&'m self, asset: &str, from: Option<&str>) -> Vec<&'m ModelHull> {
        let Some(measured) = self.measured.hulls.get(asset) else {
            return Vec::new();
        };
        measured
            .hulls
            .iter()
            .filter(|hull| from.is_none_or(|name| hull.name == name))
            .collect()
    }

    /// Why the `convex` collider of `entity`'s model meets as the bounding box, when it does:
    /// a sentence naming the entity and the mesh. `None` for anything else.
    pub fn model_hull_trouble(&self, entity: &Entity) -> Option<String> {
        let model = entity.model()?;
        let ModelCollider::Convex { from } = self.model_collider(entity)? else {
            return None;
        };
        if !self
            .model_hulls_of(&model.asset, from.as_deref())
            .is_empty()
        {
            return None;
        }
        let why = match self.measured.hulls.get(&model.asset) {
            None => "the host has not handed over the hulls of its asset".to_string(),
            Some(measured) => match from.as_deref() {
                Some(name) if measured.hulls.iter().any(|hull| hull.name == name) => {
                    return None;
                }
                Some(name) => {
                    let names: Vec<String> = measured
                        .hulls
                        .iter()
                        .map(|hull| format!("`{}`", hull.name))
                        .collect();
                    if names.is_empty() {
                        format!(
                            "no mesh of its asset is named \"{name}\", and the asset has no \
                             hull at all: {}",
                            measured.notes.join("; ")
                        )
                    } else {
                        format!(
                            "no mesh of its asset is named \"{name}\"; its hulls are those of {}",
                            names.join(", ")
                        )
                    }
                }
                None => measured.notes.join("; "),
            },
        };
        Some(format!(
            "entity {} (\"{}\") has the `convex` collider, but {why}; it collides as its \
             bounding box",
            entity.id, entity.name
        ))
    }

    /// The triangles of the collision meshes of the asset `asset` that the `trimesh` collider
    /// takes; none until the host hands them over ([`World::set_model_meshes`]).
    pub fn model_meshes_of(&self, asset: &str) -> &[ModelMesh] {
        self.measured
            .meshes
            .get(asset)
            .map(|measured| measured.meshes.as_slice())
            .unwrap_or(&[])
    }

    /// Why the `trimesh` collider of `entity`'s model meets as the bounding box, when it does:
    /// a sentence naming the entity and the mesh. `None` for anything else.
    pub fn model_mesh_trouble(&self, entity: &Entity) -> Option<String> {
        let model = entity.model()?;
        if self.model_collider(entity) != Some(&ModelCollider::Trimesh) {
            return None;
        }
        if !self.model_meshes_of(&model.asset).is_empty() {
            return None;
        }
        let why = match self.measured.meshes.get(&model.asset) {
            None => "the host has not handed over the meshes of its asset".to_string(),
            Some(measured) => measured.notes.join("; "),
        };
        Some(format!(
            "entity {} (\"{}\") has the `trimesh` collider, but {why}; it collides as its \
             bounding box",
            entity.id, entity.name
        ))
    }

    /// The triangles of the collision meshes of the model asset `asset`, as the host derived
    /// them for the `trimesh` collider; `None` when the host gave none.
    pub fn model_meshes(&self, asset: &str) -> Option<&ModelMeshes> {
        self.measured.meshes.get(asset)
    }

    /// Every asset's meshes the host gave, by path.
    pub fn all_model_meshes(&self) -> &BTreeMap<String, ModelMeshes> {
        &self.measured.meshes
    }

    /// Hands over the triangles of the collision meshes of the model assets (by asset path),
    /// with what each is made of and why a mesh is left out
    /// ([`gamecraft_project::inspect`]). Derived data: none of it is written to the file
    /// and none of it changes the document's text. A mesh that is not valid (a vertex that is
    /// not finite, a triangle naming a vertex that does not exist, more triangles than
    /// [`crate::trimesh::MAX_MESH_TRIANGLES`]) or named too long is left out (the model then
    /// collides as the meshes it has, or as its bounding box), and at most
    /// [`MAX_MODEL_PARTS`] are kept per asset. The meshes replace those the world had.
    pub fn set_model_meshes(&mut self, meshes: BTreeMap<String, ModelMeshes>) {
        self.measured.meshes = meshes
            .into_iter()
            .map(|(asset, mut measured)| {
                measured.meshes.retain(ModelMesh::is_valid);
                measured.meshes.truncate(MAX_MODEL_PARTS);
                measured.notes.truncate(MAX_MODEL_PARTS);
                (asset, measured)
            })
            .filter(|(_, measured)| !measured.meshes.is_empty() || !measured.notes.is_empty())
            .collect();
    }

    /// The convex hulls of the collision meshes of the model asset `asset`, as the host
    /// derived them for the `convex` collider; `None` when the host gave none.
    pub fn model_hulls(&self, asset: &str) -> Option<&ModelHulls> {
        self.measured.hulls.get(asset)
    }

    /// Every asset's hulls the host gave, by path.
    pub fn all_model_hulls(&self) -> &BTreeMap<String, ModelHulls> {
        &self.measured.hulls
    }

    /// Hands over the convex hulls of the collision meshes of the model assets (by asset
    /// path), with what each is made of and why a mesh has none
    /// ([`gamecraft_project::inspect`]). Derived data: none of it is written to the file
    /// and none of it changes the document's text. A hull that is not valid, or named too
    /// long, is left out (the model then collides as the hulls it has, or as its bounding
    /// box), and at most [`MAX_MODEL_PARTS`] are kept per asset. The hulls replace those the
    /// world had.
    pub fn set_model_hulls(&mut self, hulls: BTreeMap<String, ModelHulls>) {
        self.measured.hulls = hulls
            .into_iter()
            .map(|(asset, mut measured)| {
                measured.hulls.retain(ModelHull::is_valid);
                measured.hulls.truncate(MAX_MODEL_PARTS);
                measured.notes.truncate(MAX_MODEL_PARTS);
                (asset, measured)
            })
            .filter(|(_, measured)| !measured.hulls.is_empty() || !measured.notes.is_empty())
            .collect();
    }

    /// The decomposition of the collision meshes of the model asset `asset` a `decomposed`
    /// collider with these `settings` takes: `None` when none was made with them.
    pub fn model_decomposition(
        &self,
        asset: &str,
        settings: Decompose,
    ) -> Option<&ModelDecomposition> {
        let (resolution, max_parts) = settings.resolved();
        self.measured
            .decompositions
            .get(asset)?
            .iter()
            .find(|decomposition| {
                decomposition.resolution == resolution && decomposition.max_parts == max_parts
            })
    }

    /// Every decomposition made for the collision meshes of the model asset `asset`, each with
    /// its own settings; empty when there is none.
    pub fn model_decompositions(&self, asset: &str) -> &[ModelDecomposition] {
        self.measured
            .decompositions
            .get(asset)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Every asset's decompositions, by path.
    pub fn all_model_decompositions(&self) -> &BTreeMap<String, Vec<ModelDecomposition>> {
        &self.measured.decompositions
    }

    /// Why the `decomposed` collider of `entity`'s model meets as the bounding box, or with
    /// fewer parts than its meshes: a sentence naming the entity and the mesh. `None` when
    /// every mesh of the asset has its parts, and for any other model.
    pub fn model_decomposition_trouble(&self, entity: &Entity) -> Option<String> {
        let model = entity.model()?;
        let ModelCollider::Decomposed(settings) = self.model_collider(entity)? else {
            return None;
        };
        let lead = format!(
            "entity {} (\"{}\") has the `decomposed` collider, but",
            entity.id, entity.name
        );
        let Some(decomposition) = self.model_decomposition(&model.asset, *settings) else {
            let why = if self.model_meshes_of(&model.asset).is_empty() {
                "the host has not handed over the meshes of its asset to make its parts from"
            } else {
                "the simulation has not made its parts yet"
            };
            return Some(format!("{lead} {why}; it collides as its bounding box"));
        };
        if decomposition.parts.notes.is_empty() {
            return None;
        }
        let why = decomposition.parts.notes.join("; ");
        Some(if decomposition.parts.hulls.is_empty() {
            format!("{lead} {why}; it collides as its bounding box")
        } else {
            format!("{lead} {why}; it collides as the parts its other meshes have")
        })
    }

    /// Hands over the convex parts of the collision meshes of the model assets (by asset
    /// path), each decomposition with the settings it was made with and the meshes it was made
    /// from ([`ModelDecomposition`]). Derived data: none of it is written to the file and none
    /// of it changes the document's text. The simulation makes them itself (the `Sim` of
    /// `gamecraft-sim`) from the triangles handed over for the `trimesh` collider as a model
    /// first takes the `decomposed` collider, so a host hands them over only when it has
    /// them ready-made. A decomposition that is not valid (a setting outside its range,
    /// no mesh it was made from, a part that is not a valid hull or is named too long) is
    /// left out, and at most [`MAX_MODEL_PARTS`] parts and as many notes are kept per
    /// decomposition. They replace those the world had.
    pub fn set_model_decompositions(
        &mut self,
        decompositions: BTreeMap<String, Vec<ModelDecomposition>>,
    ) {
        self.measured.decompositions = decompositions
            .into_iter()
            .map(|(asset, mut list)| {
                list.retain_mut(|decomposition| {
                    if !decomposition.is_valid() {
                        return false;
                    }
                    decomposition.parts.hulls.truncate(MAX_MODEL_PARTS);
                    decomposition.parts.notes.truncate(MAX_MODEL_PARTS);
                    true
                });
                (asset, list)
            })
            .filter(|(_, list)| !list.is_empty())
            .collect();
    }

    /// The collider the file of the model asset `asset` says is its default; `None` when the
    /// host gave none (the file says nothing, or says it wrongly).
    pub fn model_default(&self, asset: &str) -> Option<&ModelCollider> {
        self.measured.defaults.get(asset)
    }

    /// Every asset's default collider the host gave, by path.
    pub fn all_model_defaults(&self) -> &BTreeMap<String, ModelCollider> {
        &self.measured.defaults
    }

    /// Hands over what the files of the model assets declare as their default collider (by
    /// asset path): `asset.extras.gamecraft.collider`, as a model written with `auto` takes
    /// it. Derived data: it is not written to the file and does not change the document's
    /// text. A default of `auto` (which says nothing), a `from` that is empty or too long,
    /// or a `decomposed` setting outside its range is left out: the model then takes `box`.
    pub fn set_model_defaults(&mut self, defaults: BTreeMap<String, ModelCollider>) {
        self.measured.defaults = defaults
            .into_iter()
            .filter(|(_, collider)| {
                !matches!(collider, ModelCollider::Auto)
                    && collider.convex_from().is_none_or(|name| {
                        !name.trim().is_empty() && name.chars().count() <= MAX_COLLIDER_NAME_CHARS
                    })
                    && collider.decompose().is_none_or(Decompose::is_valid)
            })
            .collect();
    }

    /// The name of the material the ground is made of, as the terrain names it; `None` without
    /// a terrain or without a material. Whether the world has that material is
    /// [`World::material`]'s to say.
    pub fn ground_material_name(&self) -> Option<&str> {
        self.terrain.as_ref().and_then(|t| t.material.as_deref())
    }

    /// What the ground is made of at world `x`, `z`, since 2026-12-07: the `made_of` of the
    /// terrain layer that covers the point most ([`HeightField::top_layer_at`]), else the
    /// terrain's own `material`; `None` without a terrain, outside it, or where neither names
    /// one. What a wheel, a foot, a round and the ground queries find on the ground there.
    pub fn ground_material_at(&self, field: &HeightField, x: f64, z: f64) -> Option<&str> {
        let terrain = self.terrain.as_ref()?;
        // A field without a painted layer anywhere gives no top layer: the terrain's own then.
        terrain
            .layers
            .get(field.top_layer_at(x, z).unwrap_or(usize::MAX))
            .and_then(|layer| layer.made_of.as_deref())
            .or(terrain.material.as_deref())
    }

    /// The material with this name: the world's own (`materials`), else the packs'
    /// ([`Self::set_material_catalog`]).
    pub fn material(&self, name: &str) -> Option<&Material> {
        self.materials
            .get(name)
            .or_else(|| self.measured.materials.get(name))
    }

    /// The materials the packs gave, by name ([`Self::set_material_catalog`]).
    pub fn pack_materials(&self) -> &BTreeMap<String, Material> {
        &self.measured.materials
    }

    /// Every name [`Self::material`] answers to, each once, in order.
    pub fn material_names(&self) -> impl Iterator<Item = &str> {
        let names: BTreeSet<&str> = self
            .materials
            .keys()
            .chain(self.measured.materials.keys())
            .map(String::as_str)
            .collect();
        names.into_iter()
    }

    /// Hands over the materials the packs give (their `materials.json`, layered by name;
    /// `docs/design/ballistics.md`, *Materials of a pack*), after the effect presets one of
    /// them may name ([`Self::set_effect_presets`]). The world's own entry of a name stands
    /// over them. Data of the packs, not of the document: it is not written to the file, does
    /// not change the document's text and is not in the state hash. A material that is not
    /// valid is left out; over [`MAX_MATERIALS`] the first of them stand.
    pub fn set_material_catalog(&mut self, materials: BTreeMap<String, Material>) {
        let kept = materials
            .into_iter()
            .filter(|(name, material)| self.check_material(name, material).is_ok())
            .take(MAX_MATERIALS)
            .collect();
        self.measured.materials = Kept::new(kept);
    }

    /// What the parts of the models of `entities`, and the pieces they break into, are said to
    /// be made of that [`Self::material`] does not know, by asset and name: they stop every
    /// round. A model whose parts nobody measured yet says nothing. (Every other surface that
    /// names a material is refused when the world is checked.)
    pub fn unknown_materials<'a>(
        &self,
        entities: impl IntoIterator<Item = &'a Entity>,
    ) -> Vec<UnknownMaterial> {
        let mut found: BTreeMap<(Option<&str>, &str), (&Entity, usize)> = BTreeMap::new();
        for entity in entities {
            let parts = entity.model().into_iter().flat_map(|model| {
                let named = self.part_materials(entity, model).into_iter();
                named.map(move |name| (Some(model.asset.as_str()), name))
            });
            let pieces = entity.breakable().and_then(|b| b.material.as_deref());
            let unknown: BTreeSet<(Option<&str>, &str)> = parts
                .chain(pieces.map(|name| (None, name)))
                .filter(|(_, name)| self.material(name).is_none())
                .collect();
            for named in unknown {
                found.entry(named).or_insert((entity, 0)).1 += 1;
            }
        }
        let known: Vec<&str> = self.material_names().collect();
        found
            .into_iter()
            .map(|((asset, name), (entity, entities))| UnknownMaterial {
                material: name.to_owned(),
                asset: asset.map(str::to_owned),
                entity: entity.id,
                name: entity.name.clone(),
                entities,
                nearest: crate::statemachine::nearest(name, &known).map(str::to_owned),
            })
            .collect()
    }

    /// What the parts of `entity`'s own model that a round can meet say they are made of, as
    /// the model collides ([`Self::model_parts_own`]).
    fn part_materials<'m>(&'m self, entity: &Entity, model: &Model) -> Vec<&'m str> {
        let named: Vec<&Option<String>> = match self.model_collider(entity) {
            Some(ModelCollider::Mesh) => {
                let parts = self.measured.parts.get(&model.asset).map_or(0, Vec::len);
                let materials = self.measured.part_materials.get(&model.asset);
                materials.into_iter().flatten().take(parts).collect()
            }
            Some(ModelCollider::Convex { from }) => self
                .model_hulls_of(&model.asset, from.as_deref())
                .into_iter()
                .map(|hull| &hull.material)
                .collect(),
            Some(ModelCollider::Decomposed(settings)) => self
                .model_decomposition(&model.asset, *settings)
                .into_iter()
                .flat_map(|made| &made.parts.hulls)
                .map(|hull| &hull.material)
                .collect(),
            Some(ModelCollider::Trimesh) => self
                .model_meshes_of(&model.asset)
                .iter()
                .map(|mesh| &mesh.material)
                .collect(),
            _ => Vec::new(),
        };
        named.into_iter().filter_map(|m| m.as_deref()).collect()
    }

    /// What still names the material `name` ([`MaterialUsers`]): the ground, every terrain
    /// layer whose `made_of` is it, every entity with
    /// a `material` component of it, every character that wears a plate of it, and every entity
    /// whose model collides with a part the asset says is made of it. One
    /// walk over the entities, in id order. A name the world's `materials` does not have is
    /// looked for as it is: this says who would be left naming it.
    pub fn material_users(&self, name: &str) -> MaterialUsers {
        let mut users = MaterialUsers {
            ground: self.ground_material_name() == Some(name),
            ..MaterialUsers::default()
        };
        if let Some(terrain) = &self.terrain {
            for (index, layer) in terrain.layers.iter().enumerate() {
                if layer.made_of.as_deref() == Some(name) {
                    users.layers.push((index, layer.name.clone()));
                }
            }
        }
        for entity in self.entities() {
            if entity.made_of().is_some_and(|m| m.material == name) {
                users.made_of.push(entity.id);
            }
            if let Some(plates) = entity.plates() {
                let zones: Vec<String> = plates
                    .plates
                    .iter()
                    .filter(|plate| plate.material == name)
                    .map(|plate| plate.zone.clone())
                    .collect();
                if !zones.is_empty() {
                    users.plates.push((entity.id, zones));
                }
            }
            if let Some(model) = entity.model()
                && self.part_materials(entity, model).contains(&name)
            {
                users.model_parts.push((entity.id, model.asset.clone()));
            }
        }
        users
    }

    /// The sheet `name` of the world's `sheets` ([`crate::sprite`]); `None` when there is none.
    pub fn sheet(&self, name: &str) -> Option<&Sheet> {
        self.sheets.get(name)
    }

    /// The sheet a component of the entity `ctx` names, or the error for one the world does
    /// not have: the field, the name and the sheets there are.
    fn sheet_of(&self, ctx: Ctx, field: &str, name: &str) -> Result<&Sheet, WorldError> {
        self.sheets
            .get(name)
            .ok_or_else(|| unknown_sheet(ctx, field, name, self.sheets.keys().cloned()))
    }

    /// The entities that show the sheet `sheet` with a `sprite` or a `tilemap` component, in
    /// id order: those a removal of the sheet leaves dangling. A sheet nobody shows gives an
    /// empty list.
    pub fn sheet_users(&self, sheet: &str) -> Vec<EntityId> {
        self.entities
            .values()
            .filter(|e| {
                e.sprite().is_some_and(|s| s.sheet == sheet)
                    || e.tile_map().is_some_and(|t| t.sheet == sheet)
            })
            .map(|e| e.id)
            .collect()
    }

    /// The sockets of the model asset `asset`, as the host measured them; `None` when the host
    /// gave none (a world opened alone, without its pack).
    pub fn model_sockets(&self, asset: &str) -> Option<&BTreeMap<String, Socket>> {
        self.measured.sockets.get(asset)
    }

    /// Every socket of every model asset the host measured, by asset path, then by name.
    pub fn all_model_sockets(&self) -> &Sockets {
        &self.measured.sockets
    }

    /// What the host measured for the first person of the model asset `asset` (a declared
    /// hold, a lens); `None` when it declares neither or the host gave none.
    pub fn model_held(&self, asset: &str) -> Option<&HeldModel> {
        self.measured.holds.get(asset)
    }

    /// What the host measured for the first person of every model asset that declares a hold
    /// or a lens, by asset path.
    pub fn all_model_held(&self) -> &HeldModels {
        &self.measured.holds
    }

    /// Hands over what the host measured for the first person of the model assets (by asset
    /// path): the hold a model's file declares and the centre of an optic's lens
    /// ([`crate::held`]). Derived data: it is not written to the file and does not change the
    /// document's text. A model with a number that is not finite, or out of range, is left
    /// out: it is then held by the defaults.
    pub fn set_model_holds(&mut self, held: HeldModels) {
        self.measured.holds = held.into_iter().filter(|(_, m)| m.is_valid()).collect();
    }

    /// The named nodes of the model asset `asset` as the host measured them, by base name
    /// ([`NodePart`]); `None` when the host gave none.
    pub fn model_nodes(&self, asset: &str) -> Option<&BTreeMap<String, NodePart>> {
        self.measured.nodes.get(asset)
    }

    /// Every named node of every model asset the host measured, by asset path, then by name.
    pub fn all_model_nodes(&self) -> &Nodes {
        &self.measured.nodes
    }

    /// Hands over the named nodes of the model assets (by asset path, then by base name),
    /// which the host measured in each asset's own axes. Derived data: it is not written to
    /// the file and does not change the document's text. A node whose frame is not finite, or
    /// whose box is not valid, is left out, and so is an asset with more than
    /// [`MAX_MODEL_NODES`] nodes.
    pub fn set_model_nodes(&mut self, nodes: Nodes) {
        self.measured.nodes = nodes
            .into_iter()
            .filter(|(_, map)| map.len() <= MAX_MODEL_NODES)
            .map(|(asset, map)| {
                let map: BTreeMap<String, NodePart> =
                    map.into_iter().filter(|(_, n)| n.is_valid()).collect();
                (asset, map)
            })
            .filter(|(_, map)| !map.is_empty())
            .collect();
    }

    /// The clips of the model asset `asset` as the host read them, in the file's order;
    /// `None` when the host gave none or the file has none.
    pub fn model_clips(&self, asset: &str) -> Option<&[ModelClip]> {
        self.measured.clips.get(asset).map(Vec::as_slice)
    }

    /// Every clip of every model asset the host read, by asset path.
    pub fn all_model_clips(&self) -> &ModelClips {
        &self.measured.clips
    }

    /// Hands over the clips of the model assets (by asset path), which the host read from
    /// their files: each animation's name and length, and whether it loops. Derived data: it
    /// is not written to the file and does not change the document's text. A clip without a
    /// name or with a length that is not finite is left out, and so is an asset with more
    /// than [`MAX_MODEL_CLIPS`] clips.
    pub fn set_model_clips(&mut self, clips: ModelClips) {
        self.measured.clips = clips
            .into_iter()
            .filter(|(_, list)| list.len() <= MAX_MODEL_CLIPS)
            .map(|(asset, list)| {
                let list: Vec<ModelClip> = list.into_iter().filter(|c| c.is_valid()).collect();
                (asset, list)
            })
            .collect();
    }

    /// Hands over the sockets of the model assets (by asset path), which the host derived from
    /// the assets' glTF nodes `socket_<name>`. Derived data: it is not written to the file and
    /// does not change the document's text. A socket whose position or rotation is not finite
    /// is left out.
    pub fn set_model_sockets(&mut self, sockets: Sockets) {
        self.measured.sockets = sockets
            .into_iter()
            .map(|(asset, map)| {
                let map = map
                    .into_iter()
                    .filter(|(_, s)| s.position.iter().chain(&s.rotation).all(|v| v.is_finite()))
                    .collect();
                (asset, map)
            })
            .collect();
    }

    /// The round of the ammunition catalog with this id, as the host handed the catalog
    /// over ([`Self::set_ammo_catalog`]); `None` without one (a world opened alone, without
    /// its pack) or for an id it does not have.
    pub fn ammo(&self, id: &str) -> Option<&Ammo> {
        self.measured.ammo.get(id)
    }

    /// Every round of the ammunition catalog the host handed over, by id.
    pub fn ammo_catalog(&self) -> &BTreeMap<String, Ammo> {
        &self.measured.ammo
    }

    /// Hands over the ammunition catalog a launcher's `ammo`, `loadout` and `pattern` name
    /// (a pack's `ammo.json`, `docs/design/projects.md`). Data of the pack, not of the
    /// document: it is not written to the file and does not change the document's text. A
    /// round that is not valid is left out, and so is one that repeats an id (the first
    /// stands).
    pub fn set_ammo_catalog(&mut self, catalog: Vec<Ammo>) {
        let mut kept = BTreeMap::new();
        for ammo in catalog {
            if ammo.validate().is_ok() && !kept.contains_key(&ammo.id) {
                kept.insert(ammo.id.clone(), ammo);
            }
        }
        self.measured.ammo = Kept::new(kept);
    }

    /// The marking kind with this id: one of the packs' as the host handed them over
    /// ([`Self::set_marking_catalog`]), else one of the engine's own that no pack replaced;
    /// `None` for an id there is no kind of.
    pub fn marking_kind(&self, id: &str) -> Option<&MarkingKind> {
        self.measured.markings.get(id).or_else(|| {
            crate::marking::default_marking_kinds()
                .iter()
                .find(|k| k.id == id)
        })
    }

    /// Every marking kind there is: the packs' by id, then the engine's own that no pack
    /// replaced ([`crate::marking::default_marking_kinds`]).
    pub fn marking_kinds(&self) -> impl Iterator<Item = &MarkingKind> {
        self.measured.markings.values().chain(
            crate::marking::default_marking_kinds()
                .iter()
                .filter(|k| !self.measured.markings.contains_key(&k.id)),
        )
    }

    /// The ids of the marking kinds the packs gave or replaced ([`Self::set_marking_catalog`]),
    /// in order of id.
    pub fn pack_marking_ids(&self) -> Vec<String> {
        self.measured.markings.keys().cloned().collect()
    }

    /// Hands over the marking kinds a road's `markings` name (the packs' `markings.json`,
    /// layered by id; `docs/design/projects.md`). Data of the pack, not of the document: it is
    /// not written to the file and does not change the document's text. A kind that is not
    /// valid is left out, and so is one that repeats an id (the first stands). A kind with the
    /// id of one of the engine's own stands in its place.
    pub fn set_marking_catalog(&mut self, catalog: Vec<MarkingKind>) {
        let mut kept = BTreeMap::new();
        for kind in catalog {
            if kind.validate().is_ok() && !kept.contains_key(&kind.id) {
                kept.insert(kind.id.clone(), kind);
            }
        }
        self.measured.markings = Kept::new(kept);
    }

    /// Whether the rounds and the marking kinds the host handed over are `other`'s: what a
    /// component names a file through without holding its path.
    pub(crate) fn same_catalogs(&self, other: &World) -> bool {
        self.measured.same(Measure::Ammo, &other.measured)
            && self.measured.same(Measure::Markings, &other.measured)
    }

    /// The effect preset with this id: a pack's as the host handed them over
    /// ([`Self::set_effect_presets`]), else one of the engine's own
    /// ([`crate::effect::PRESETS`]); `None` for an id there is no preset of (the name that
    /// turns an effect off included).
    pub fn effect_preset(&self, id: &str) -> Option<crate::effect::EffectPreset> {
        if let Some(preset) = self.measured.presets.get(id) {
            return Some(preset.clone());
        }
        crate::effect::preset(id).map(|emitter| {
            crate::effect::EffectPreset::new(id, crate::effect::EFFECT_PRESET_ENGINE, emitter)
        })
    }

    /// The presets the packs gave or replaced, in order of id ([`Self::set_effect_presets`]).
    pub fn pack_effect_presets(&self) -> Vec<crate::effect::EffectPreset> {
        self.measured.presets.values().cloned().collect()
    }

    /// Every effect preset there are: the engine's four in their order, each replaced in its
    /// place by a pack's of the same id, then the packs' own in order of id.
    pub fn effect_presets(&self) -> Vec<crate::effect::EffectPreset> {
        let mut out: Vec<crate::effect::EffectPreset> = crate::effect::preset_names()
            .iter()
            .filter_map(|name| self.effect_preset(name))
            .collect();
        for (id, preset) in self.measured.presets.iter() {
            if crate::effect::preset(id).is_none() {
                out.push(preset.clone());
            }
        }
        out
    }

    /// Hands over the effect presets the packs give (their `effects.json`, layered by id, a
    /// later pack's standing in for an earlier one's and for one of the engine's;
    /// `docs/design/projects.md`). Data of the packs, not of the document: it is not written
    /// to the file and does not change the document's text. A preset that is not valid is left
    /// out, and so is one that repeats an id (the first stands); over
    /// [`crate::limits::EFFECT_PRESETS_MAX`] the first of them stand.
    pub fn set_effect_presets(&mut self, presets: Vec<crate::effect::EffectPreset>) {
        let mut kept = BTreeMap::new();
        for preset in presets {
            if kept.len() >= crate::limits::EFFECT_PRESETS_MAX {
                break;
            }
            if preset.is_valid() && !kept.contains_key(&preset.id) {
                kept.insert(preset.id.clone(), preset);
            }
        }
        self.measured.presets = Kept::new(kept);
    }

    /// The emitter an effect names with the presets there are ([`Self::effect_preset`]):
    /// `Ok(None)` for one turned off; the error names a preset there is none of, among them
    /// all.
    pub fn resolve_effect(
        &self,
        effect: &crate::Effect,
    ) -> Result<Option<crate::Emitter>, WorldError> {
        if !effect.is_none() && self.effect_preset(&effect.preset).is_none() {
            return Err(self.unknown_effect_preset(Ctx::WORLD, "effect.preset", &effect.preset));
        }
        effect
            .resolve_with(|name| self.effect_preset(name).map(|p| p.emitter))
            .map_err(|(field, expected)| WorldError::Invalid {
                entity: None,
                field: format!("effect.{field}"),
                value: format!("{:?}", effect.preset),
                expected,
            })
    }

    /// [`crate::Effect::check`] with the presets there are: every range a command checks,
    /// and a preset that is none of them refused, naming them.
    pub fn check_effect(&self, effect: &crate::Effect, prefix: &str) -> Result<(), WorldError> {
        self.check_effect_as(Ctx::WORLD, prefix, crate::effect::Place::Bare, effect)
    }

    /// [`Self::check_effect`] of an effect in a document, under its own `ctx` and name
    /// (`effect`, `materials.sand.effect`), which says what it may hold: a pack's preset is
    /// found here, where the world knows it, and a standing emitter's rule is checked over
    /// the preset it names.
    pub(crate) fn check_effect_as(
        &self,
        ctx: Ctx,
        prefix: &str,
        place: crate::effect::Place,
        effect: &crate::Effect,
    ) -> Result<(), WorldError> {
        effect.validate_as(ctx, prefix, place)?;
        let field = |name: &str| format!("{prefix}.{name}");
        if !effect.is_none() {
            let Some(preset) = self.effect_preset(&effect.preset) else {
                return Err(self.unknown_effect_preset(ctx, &field("preset"), &effect.preset));
            };
            if place == crate::effect::Place::Component {
                effect.check_standing_over(ctx, &field, &preset.emitter)?;
            }
        }
        Ok(())
    }

    /// The error for a preset that names none of the engine's and none of the packs'.
    fn unknown_effect_preset(&self, ctx: Ctx, field: &str, value: &str) -> WorldError {
        let packs: Vec<String> = self.measured.presets.keys().cloned().collect();
        ctx.invalid(
            field,
            format!("{value:?}"),
            crate::effect::unknown_preset_expected(&packs),
        )
    }

    /// The samples of the terrain's heightmap when its source is one; `None` otherwise.
    pub fn heightmap(&self) -> Option<&Heightmap> {
        self.terrain.as_ref().and_then(Terrain::heightmap)
    }

    /// Hands over the samples of the terrain's heightmap (the host reads them from the
    /// project's `terrain/heightmap/` folder). The document's text does not change (the
    /// source names them by a hash of their content), and only what the document names is
    /// taken ([`Terrain::set_heightmap`]). An error without a terrain.
    pub fn set_heightmap(&mut self, tiles: Heightmap) -> Result<(), WorldError> {
        match self.terrain.as_mut() {
            Some(terrain) => terrain.set_heightmap(tiles),
            None => Err(WorldError::Invalid {
                entity: None,
                field: "terrain".into(),
                value: "none".into(),
                expected: "a terrain whose source is a heightmap, to hand its samples over; \
                          terrain.set with kind \"heightmap\" makes one"
                    .into(),
            }),
        }
    }

    /// The collider box of `entity`'s model in this world: `None` without a model, with the
    /// collider `none`, or when the asset has no bounds.
    pub fn model_box(&self, entity: &Entity) -> Option<ModelBox> {
        let model = entity.model()?;
        ModelBox::of(entity, self.measured.bounds.get(&model.asset)?)
    }

    /// The id the next [`World::add_entity`] will hand out.
    pub fn next_entity_id(&self) -> EntityId {
        self.next_entity_id
    }

    /// All entities, in id order. Every call counts as one walk of the world
    /// ([`crate::entity_walks`]), told by the place that called
    /// ([`crate::entity_walk_places`]).
    #[track_caller]
    pub fn entities(&self) -> impl Iterator<Item = &Entity> {
        self.entities.values()
    }

    /// How many entities the world holds.
    pub fn entity_count(&self) -> usize {
        self.entities.len()
    }

    /// The entity with this id.
    pub fn entity(&self, id: EntityId) -> Option<&Entity> {
        self.entities.get(id)
    }

    /// The entity with this id, to edit. Changing its `id` makes the world invalid. Whoever
    /// changes the `item`, `magazine` or `container` of an entity this way calls
    /// [`World::resync_placement`] before the world is read again; the session does after
    /// every command.
    pub fn entity_mut(&mut self, id: EntityId) -> Option<&mut Entity> {
        self.entities.get_mut(id)
    }

    /// Adds an entity under the next free id and returns that id.
    ///
    /// The draft is validated first; an invalid draft is an error and uses up no id. Fails
    /// when the world already holds [`MAX_ENTITIES`] entities or the id counter is exhausted.
    pub fn add_entity(&mut self, draft: EntityDraft) -> Result<EntityId, WorldError> {
        if self.entities.len() >= MAX_ENTITIES {
            return Err(WorldError::TooManyEntities {
                count: self.entities.len().saturating_add(1),
                max: MAX_ENTITIES,
            });
        }
        let id = self.next_entity_id;
        let next = id.0.checked_add(1).ok_or(WorldError::IdsExhausted)?;
        let mut entity = draft.into_entity(id);
        entity.validate()?;
        entity.wind_prisms();
        self.entities.insert(id, entity);
        self.next_entity_id = EntityId(next);
        Ok(id)
    }

    /// Raises the id the world hands out next to `next` when it is below it; never lowers
    /// it. A copy of a world that another keeps (a network client's copy of the server's
    /// document, `docs/design/networking.md`) can then take an entity under the id it has
    /// there ([`World::restore_entity`]).
    pub fn reserve_entity_ids(&mut self, next: EntityId) {
        if next > self.next_entity_id {
            self.next_entity_id = next;
        }
    }

    /// Puts back an entity taken out by [`World::remove_entity`] under the id it had (a
    /// dropped magazine that was in flight): refused when the id is 0
    /// ([`EntityId::NOBODY`]), is in use or is not below `next_entity_id`, or the entity is
    /// not valid, and nothing changes.
    pub fn restore_entity(&mut self, entity: Entity) -> Result<EntityId, WorldError> {
        let mut entity = entity;
        let id = entity.id;
        if id == EntityId::NOBODY {
            return Err(Ctx::entity(id).invalid("id", id, "entity ids start at 1"));
        }
        if self.entities.contains_key(id) {
            return Err(WorldError::Invalid {
                entity: Some(id),
                field: "id".to_owned(),
                value: id.to_string(),
                expected: "an id no entity has now".to_owned(),
            });
        }
        if id >= self.next_entity_id {
            return Err(WorldError::EntityIdNotBelowNext {
                id,
                next: self.next_entity_id,
            });
        }
        if self.entities.len() >= MAX_ENTITIES {
            return Err(WorldError::TooManyEntities {
                count: self.entities.len().saturating_add(1),
                max: MAX_ENTITIES,
            });
        }
        entity.validate()?;
        entity.wind_prisms();
        self.entities.insert(id, entity);
        Ok(id)
    }

    /// Removes an entity, and the entities that belong to it (its children, theirs, ...),
    /// and returns it. Its id is not handed out again.
    pub fn remove_entity(&mut self, id: EntityId) -> Option<Entity> {
        if !self.entities.contains_key(id) {
            return None;
        }
        // What a container holds goes with it, and an item leaves the slot it was in.
        let mut gone: BTreeSet<EntityId> = BTreeSet::from([id]);
        gone.extend(self.contents(id));
        let children = self.descendants(id);
        // The joints of the entities that stay go with the bodies that leave.
        let mut doomed = gone.clone();
        doomed.extend(children.iter().copied());
        self.unjoint(&doomed);
        self.untrunk(&doomed);
        self.unkey(&doomed);
        self.unlist_all(&gone);
        let removed = self.entities.remove(id)?;
        for child in children {
            self.entities.remove(child);
        }
        for item in gone {
            self.entities.remove(item);
        }
        Some(removed)
    }

    /// Removes every entity of `ids` and the entities that belong to them (their children,
    /// theirs, ...), and says how many went. An id that does not exist is skipped; the ids
    /// are never handed out again. One pass over the entities per level of the deepest chain,
    /// whatever the number of `ids`: for removing many at once (a layer, a selection), where
    /// [`World::remove_entity`] one by one would walk the world once per entity.
    pub fn remove_entities(&mut self, ids: &[EntityId]) -> usize {
        let mut doomed: BTreeSet<EntityId> = ids
            .iter()
            .copied()
            .filter(|id| self.entities.contains_key(*id))
            .collect();
        for _ in 0..MAX_HIERARCHY_DEPTH {
            let next: Vec<EntityId> = self
                .entities
                .values()
                .filter(|e| e.parent.is_some_and(|p| doomed.contains(&p)))
                .map(|e| e.id)
                .filter(|c| !doomed.contains(c))
                .collect();
            if next.is_empty() {
                break;
            }
            doomed.extend(next);
        }
        // What a container holds goes with it, and an item leaves the slot it was in.
        let held: Vec<EntityId> = doomed.iter().flat_map(|id| self.contents(*id)).collect();
        doomed.extend(held);
        self.unjoint(&doomed);
        self.untrunk(&doomed);
        self.unkey(&doomed);
        self.unlist_all(&doomed);
        let count = doomed.len();
        for id in doomed {
            self.entities.remove(id);
        }
        count
    }

    /// Takes the `joint` component off every entity that stays and is jointed to one of
    /// `gone`: a joint joins two bodies, and one of them is leaving. The entity's own joint
    /// goes with the entity, and with a joint goes the sound of its actuator
    /// (`actuator_sound`).
    fn unjoint(&mut self, gone: &BTreeSet<EntityId>) {
        let gone: Vec<EntityId> = gone.iter().copied().collect();
        for id in self.jointed_to(&gone) {
            if let Some(entity) = self.entities.get_mut(id) {
                entity.remove_component("joint");
                entity.remove_component("actuator_sound");
            }
        }
    }

    /// Takes the `key` off every door that stays and names one of `gone`: the item that
    /// unlocked it is leaving, and a door does not keep a key to nothing. The door stays
    /// as it is, locked or not; `door.unlock` still moves it.
    fn unkey(&mut self, gone: &BTreeSet<EntityId>) {
        let gone: Vec<EntityId> = gone.iter().copied().collect();
        for id in self.keyed_to(&gone) {
            if let Some(door) = self.entities.get_mut(id).and_then(Entity::door_mut) {
                door.key = None;
            }
        }
    }

    /// The entities whose door names one of `gone` as its key, in id order: the entities a
    /// removal can leave with a key to nothing, checked as by [`World::validate_change`].
    pub fn keyed_to(&self, gone: &[EntityId]) -> Vec<EntityId> {
        self.entities
            .values()
            .filter(|e| {
                e.door()
                    .is_some_and(|door| door.key.is_some_and(|k| gone.contains(&k)))
            })
            .map(|e| e.id)
            .collect()
    }

    /// The entities whose joint names one of `gone`, in id order: the entities a removal (of
    /// an entity or of its body) can leave with a joint to nothing, checked as by
    /// [`World::validate_change`].
    pub fn jointed_to(&self, gone: &[EntityId]) -> Vec<EntityId> {
        self.entities
            .values()
            .filter(|e| {
                e.joint()
                    .is_some_and(|joint| joint.other.is_some_and(|o| gone.contains(&o)))
            })
            .map(|e| e.id)
            .collect()
    }

    /// The characters a kept world has seated in one of `vehicles`, in id order
    /// (`Character::seated`): the entities a change to those vehicles (a seat renamed or taken
    /// out, a `vehicle` component taken off) or their removal can leave without a seat,
    /// checked as by [`World::validate_change`].
    pub fn seated_in(&self, vehicles: &[EntityId]) -> Vec<EntityId> {
        if vehicles.is_empty() {
            return Vec::new();
        }
        self.entities
            .values()
            .filter(|e| {
                e.character()
                    .and_then(|c| c.seated.as_ref())
                    .is_some_and(|seated| vehicles.binary_search(&seated.vehicle).is_ok())
            })
            .map(|e| e.id)
            .collect()
    }

    /// The characters a kept world has dragging one of `bodies`, in id order
    /// (`Character::dragging`): the entities a change to those bodies (a `character` component
    /// taken off) or their removal can leave dragging what is no longer a body, checked as by
    /// [`World::validate_change`].
    pub fn dragging_in(&self, bodies: &[EntityId]) -> Vec<EntityId> {
        if bodies.is_empty() {
            return Vec::new();
        }
        self.entities
            .values()
            .filter(|e| {
                e.character()
                    .and_then(|c| c.dragging)
                    .is_some_and(|body| bodies.binary_search(&body).is_ok())
            })
            .map(|e| e.id)
            .collect()
    }

    /// The vehicles whose seats' `controls` name one of `ids`, in id order: a change to the
    /// entity an actuator is can leave a control naming what is no longer an actuator of that
    /// vehicle, checked again as by [`World::validate_change`].
    pub fn seats_controlling(&self, ids: &[EntityId]) -> Vec<EntityId> {
        self.entities
            .values()
            .filter(|e| {
                e.vehicle().is_some_and(|vehicle| {
                    vehicle
                        .seats
                        .iter()
                        .any(|seat| seat.controls.iter().any(|c| ids.contains(&c.actuator)))
                })
            })
            .map(|e| e.id)
            .collect()
    }

    /// Clears the trunk of every felled plant that stays and names one of `gone`: the trunk
    /// was hauled away or removed, the stump stays felled (`Plant::felled`, `felling.rs`).
    fn untrunk(&mut self, gone: &BTreeSet<EntityId>) {
        let gone: Vec<EntityId> = gone.iter().copied().collect();
        for id in self.felled_to(&gone) {
            if let Some(felled) = self
                .entities
                .get_mut(id)
                .and_then(Entity::plant_mut)
                .and_then(|plant| plant.felled.as_mut())
            {
                felled.trunk = None;
            }
        }
    }

    /// The felled plants whose trunk is one of `gone`, in id order.
    pub fn felled_to(&self, gone: &[EntityId]) -> Vec<EntityId> {
        self.entities
            .values()
            .filter(|e| {
                e.plant()
                    .and_then(|plant| plant.felled.as_ref())
                    .is_some_and(|felled| felled.trunk.is_some_and(|t| gone.contains(&t)))
            })
            .map(|e| e.id)
            .collect()
    }

    /// The body an actuator hangs from (`docs/design/physics.md`, *Actuators*): the entity at
    /// the top of the chain of joints that hold it. The actuator is the entity `actuator`,
    /// whose `joint` has an `actuator`; while the entity its joint's `other` names has a joint
    /// of its own the chain goes on to that joint's `other`, and the first `other` without a
    /// joint is the head: the vehicle, or any body. A joint to the world hangs from nobody but
    /// itself: the actuator is its own head, and takes input by its own id. `None` when
    /// `actuator` is not in the world, has no joint or no actuator, or when the chain is a
    /// loop or longer than [`ACTUATOR_CHAIN_MAX`].
    pub fn actuator_head(&self, actuator: EntityId) -> Option<EntityId> {
        self.entities.get(actuator)?.joint()?.actuator()?;
        self.joint_head(actuator)
    }

    /// The body a jointed entity hangs from: the entity at the top of the chain of joints
    /// that hold it, as [`World::actuator_head`] follows it for any joint, an actuator's or
    /// another's. A joint to the world hangs from nobody but itself. `None` when `entity` is
    /// not in the world, has no joint, or when the chain is a loop or longer than
    /// [`ACTUATOR_CHAIN_MAX`].
    pub fn joint_head(&self, entity: EntityId) -> Option<EntityId> {
        let mut id = entity;
        for _ in 0..ACTUATOR_CHAIN_MAX {
            let joint = self.entities.get(id)?.joint()?;
            match joint.other {
                Some(other)
                    if self
                        .entities
                        .get(other)
                        .is_some_and(|holder| holder.joint().is_some()) =>
                {
                    id = other;
                }
                Some(other) => return Some(other),
                None => return Some(id),
            }
        }
        None
    }

    /// The entities whose parent is `id`, in id order.
    pub fn children(&self, id: EntityId) -> Vec<EntityId> {
        self.entities
            .values()
            .filter(|e| e.parent == Some(id))
            .map(|e| e.id)
            .collect()
    }

    /// Everything below `id`: its children, their children, ..., at most
    /// [`MAX_HIERARCHY_DEPTH`] levels deep, level by level in id order.
    pub fn descendants(&self, id: EntityId) -> Vec<EntityId> {
        let mut out = Vec::new();
        let mut level = vec![id];
        for _ in 0..MAX_HIERARCHY_DEPTH {
            let next: Vec<EntityId> = self
                .entities
                .values()
                .filter(|e| e.parent.is_some_and(|p| level.contains(&p)))
                .map(|e| e.id)
                .filter(|c| *c != id && !out.contains(c))
                .collect();
            if next.is_empty() {
                break;
            }
            out.extend(next.iter().copied());
            level = next;
        }
        out
    }

    /// Moves and turns entity `id` upright (no pitch, no roll), and carries everything below
    /// it along rigidly: [`World::place_entity_oriented`] with a yaw only.
    pub fn place_entity(
        &mut self,
        id: EntityId,
        position: [f64; 3],
        rotation_y_deg: f64,
    ) -> Result<(), WorldError> {
        self.place_entity_oriented(id, position, Orientation::yaw(rotation_y_deg))
    }

    /// Moves and turns entity `id` by `orientation` (yaw, pitch and roll), and carries
    /// everything below it along rigidly (children keep their place and their turn relative
    /// to it, at their scale). A prefab's child that stands where its prefab puts it is
    /// placed where the prefab puts it again, to the bit, so it stays derived data
    /// (`instance.rs`); a child that stands anywhere else keeps its offset and its turn
    /// relative to `id`, in metres and degrees of its frame. Nothing changes when a moved
    /// entity would be invalid (a coordinate beyond 1e6 m, a non-finite number, a pitch or a
    /// roll beyond -180 to 180 degrees); the error names it.
    pub fn place_entity_oriented(
        &mut self,
        id: EntityId,
        position: [f64; 3],
        orientation: Orientation,
    ) -> Result<(), WorldError> {
        let below = self.descendants(id);
        let scale = self.placement_of(id)?.2;
        self.place_tree(id, position, orientation, scale, &below)
    }

    /// Sets the scale of entity `id` (0.001 to 1000 on every axis), where it stands:
    /// everything below it scales with it. A prefab's child that is as its prefab places it
    /// stands at its offset times the new scale, in the instance's frame, to the bit; any other
    /// entity below keeps its place relative to `id` in world metres, grown by the ratio of the
    /// scales axis by axis. A child at the scale the entity had (a prefab's, unedited) takes the
    /// new scale; one with a scale of its own keeps it, multiplied by the ratio in its own
    /// frame. Nothing changes when the result would be invalid; the error names it.
    pub fn set_scale(&mut self, id: EntityId, scale: Scale) -> Result<(), WorldError> {
        let below = self.descendants(id);
        let (position, orientation, _) = self.placement_of(id)?;
        self.place_tree(id, position, orientation, scale, &below)
    }

    /// Adds an entity below `parent` under the next free id and returns that id: as
    /// [`World::add_entity`], with the draft's `position` and turn read where the entity
    /// stands in the parent's frame, as a prefab child's `offset` and `rotation_y_deg` are
    /// (scaled by the parent's scale, turned by its turn, at its base: -Z the parent's
    /// forward, +X its right, degrees), and with `parent` for its parent. Its scale is its
    /// own. The entity, its place below the parent and the chain of parents above are checked
    /// first ([`World::validate`]); an error uses up no id.
    pub fn add_entity_under(
        &mut self,
        draft: EntityDraft,
        parent: EntityId,
    ) -> Result<EntityId, WorldError> {
        if self.entities.len() >= MAX_ENTITIES {
            return Err(WorldError::TooManyEntities {
                count: self.entities.len().saturating_add(1),
                max: MAX_ENTITIES,
            });
        }
        let Some(above) = self.entities.get(parent) else {
            return Err(Ctx::WORLD.invalid(
                "parent",
                parent,
                "no entity has that id; a parent must exist (entity.find, world.inspect list \
                 the entities)",
            ));
        };
        let (at, turn, scale) = (above.position, above.orientation(), above.scale);
        let id = self.next_entity_id;
        let next = id.0.checked_add(1).ok_or(WorldError::IdsExhausted)?;
        let local = Orientation {
            yaw_deg: draft.rotation_y_deg,
            pitch_deg: draft.pitch_deg,
            roll_deg: draft.roll_deg,
        };
        let (position, orientation) = place_child(at, turn, scale, draft.position, local);
        let mut entity = draft.into_entity(id);
        entity.position = position;
        entity.set_orientation(orientation);
        entity.parent = Some(parent);
        entity.validate()?;
        self.check_parent(&entity)?;
        self.check_child(&entity)?;
        entity.wind_prisms();
        self.entities.insert(id, entity);
        self.next_entity_id = EntityId(next);
        Ok(id)
    }

    /// Makes entity `id` belong to entity `parent`: from then on it moves with it
    /// ([`World::place_entity_oriented`], and the tick of a simulation that moves the
    /// parent), and it is removed with it. Where it stands in the world stays as it is (its
    /// place in the parent's frame follows from where both stand), unless `keep_world` is
    /// false: then its `position` and turn are read as its place in the parent's frame, as a
    /// prefab child's `offset` and `rotation_y_deg` are, and it moves to where the parent
    /// puts it. Its scale stays its own, and a child of a prefab attached elsewhere is an
    /// entity of its own from then on. Nothing changes on an error: an entity or a parent
    /// that does not exist, a parent that is the entity itself or below it at any depth, a
    /// chain of parents deeper than [`MAX_HIERARCHY_DEPTH`], an entity that sits in a slot,
    /// or what the document refuses a child ([`World::validate`]: a rigid body, and below a
    /// mover a collider or a character).
    pub fn attach(
        &mut self,
        id: EntityId,
        parent: EntityId,
        keep_world: bool,
    ) -> Result<(), WorldError> {
        let Some(entity) = self.entities.get(id) else {
            return Err(Ctx::WORLD.invalid(
                "id",
                id,
                "no entity has that id; refer to an entity of this world (entity.find)",
            ));
        };
        let Some(above) = self.entities.get(parent) else {
            return Err(Ctx::WORLD.invalid(
                "parent",
                parent,
                "no entity has that id; a parent must exist (entity.find, world.inspect list \
                 the entities)",
            ));
        };
        let ctx = Ctx::entity(id);
        if self.inside(id).is_some() {
            return Err(ctx.invalid(
                "parent",
                parent,
                "the entity sits in a slot and has no place of its own in the world; take it \
                 out of the container first (inventory.move, inventory.drop)",
            ));
        }
        // The cycle: `parent` is `id`, or stands below it.
        let mut at = Some(parent);
        for _ in 0..=MAX_HIERARCHY_DEPTH {
            let Some(there) = at else {
                break;
            };
            if there == id {
                return Err(ctx.invalid(
                    "parent",
                    parent,
                    format!(
                        "entity {parent} is below entity {id} already: an entity cannot be its \
                         own parent, nor below itself at any depth; attach it to another entity, \
                         or detach what is below entity {id} first (entity.detach)"
                    ),
                ));
            }
            at = self.entities.get(there).and_then(|e| e.parent);
        }
        let mut moved = entity.clone();
        moved.parent = Some(parent);
        moved.prefab_child = None;
        if !keep_world {
            let (position, orientation) = place_child(
                above.position,
                above.orientation(),
                above.scale,
                moved.position,
                moved.orientation(),
            );
            moved.position = position;
            moved.set_orientation(orientation);
        }
        moved.validate()?;
        self.check_parent(&moved)?;
        self.check_child(&moved)?;
        // What is below it comes along: each of it is checked as a child below the parent it
        // is about to have, and the error is the attached entity's.
        for below in self.descendants(id) {
            let Some(child) = self.entities.get(below) else {
                continue;
            };
            if let Some((mover, body, levels, collider)) =
                self.child_foul(child, Some((id, parent)))
            {
                let mover_kind = if body { "a rigid body" } else { "a character" };
                let up = if levels == 1 {
                    String::new()
                } else {
                    format!(", {levels} levels below it")
                };
                let comes = format!(
                    "it comes to entity {parent} with what is below it, and entity {} would \
                     stand below {mover_kind} (entity {mover}){up}, where a child ",
                    child.id
                );
                return Err(ctx.invalid(
                    "parent",
                    parent,
                    match collider {
                        Some(part) => format!(
                            "{comes}holds no collider: take `solid` off entity {}'s `{part}`, or \
                             attach entity {id} elsewhere",
                            child.id
                        ),
                        None => format!(
                            "{comes}is no character: take the `character` off entity {}, or \
                             attach entity {id} elsewhere",
                            child.id
                        ),
                    },
                ));
            }
        }
        self.entities.insert(id, moved);
        Ok(())
    }

    /// Makes entity `id` stand on its own: it loses its parent and stays where it is, turned
    /// as it is, and is no longer removed with it. It was the child of a prefab: from then on
    /// it is an entity of its own (a child that places a prefab stays an instance of it). An
    /// error, changing nothing, when it has no parent or does not exist.
    pub fn detach(&mut self, id: EntityId) -> Result<(), WorldError> {
        let Some(entity) = self.entities.get_mut(id) else {
            return Err(Ctx::WORLD.invalid(
                "id",
                id,
                "no entity has that id; refer to an entity of this world (entity.find)",
            ));
        };
        if entity.parent.is_none() {
            return Err(Ctx::entity(id).invalid(
                "parent",
                "null",
                "the entity has no parent: it stands on its own already",
            ));
        }
        entity.parent = None;
        entity.prefab_child = None;
        Ok(())
    }

    /// Where entity `id` stands, how it is turned and how large it is ([`WorldError::NotFound`]
    /// without it).
    fn placement_of(&self, id: EntityId) -> Result<Pose, WorldError> {
        let entity = self.entities.get(id).ok_or_else(|| WorldError::NotFound {
            reference: id.to_string(),
            candidates: Vec::new(),
        })?;
        Ok((entity.position, entity.orientation(), entity.scale))
    }

    /// [`World::place_entity_oriented`] and [`World::set_scale`] in one pass: entity `id` at
    /// `position`, turned by `orientation` and of `scale`, with the entities below `id` given,
    /// level by level.
    pub(crate) fn place_tree(
        &mut self,
        id: EntityId,
        position: [f64; 3],
        orientation: Orientation,
        scale: Scale,
        below: &[EntityId],
    ) -> Result<(), WorldError> {
        let entity = self.entities.get(id).ok_or_else(|| WorldError::NotFound {
            reference: id.to_string(),
            candidates: Vec::new(),
        })?;
        let lookup = Lookup::new(&self.prefabs)?;
        let from = (entity.position, entity.orientation(), entity.scale);
        let (from_pos, from_turn, from_scale) = from;
        // How much everything below grows, axis by axis: 1 (exact) when the scale stays.
        let ratio = scale.over(from_scale);
        let mut moved = Vec::new();
        // Old and new placement of every moved entity, for the children below it.
        let mut placements: BTreeMap<EntityId, Moved> = BTreeMap::new();
        let mut root = entity.clone();
        root.position = position;
        root.set_orientation(orientation);
        root.scale = scale;
        root.validate()?;
        placements.insert(
            id,
            Moved {
                from,
                to: (position, orientation, scale),
            },
        );
        moved.push(root);
        for &child in below {
            let Some(e) = self.entities.get(child) else {
                continue;
            };
            let exact = e.prefab_child.zip(e.parent).and_then(|(slot, parent)| {
                let moved = placements.get(&parent).copied()?;
                let (p0, t0, s0) = moved.from;
                let (p1, t1, s1) = moved.to;
                let def = lookup
                    .of(self.entities.get(parent)?)?
                    .children
                    .get(slot as usize)?;
                // What the prefab gives this child, at the old and at the new placement.
                let relative = Orientation::yaw(def.rotation_y_deg);
                let (was, was_turn) = place_child(p0, t0, s0, def.offset, relative);
                let untouched = was
                    .iter()
                    .zip(&e.position)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
                    && same_turn(was_turn, e.orientation())
                    && e.scale == s0.in_turned_frame(def.rotation_y_deg);
                untouched.then(|| {
                    (
                        place_child(p1, t1, s1, def.offset, relative),
                        s1.in_turned_frame(def.rotation_y_deg),
                    )
                })
            });
            let ((p, turn), child_scale) = exact.unwrap_or_else(|| {
                // Relative to `id` as it stood, in metres of its frame: the offset grows by the
                // ratio as it is. The entity's own scale is in its own frame, turned by `turn`
                // (its yaw; a tilt of its own has no frame for a scale per axis), so there the
                // ratio is turned too.
                let (offset, turn) = relative(from_pos, from_turn, e.position, e.orientation());
                let own = if e.scale == from_scale {
                    scale
                } else {
                    e.scale.by(ratio.in_turned_frame(turn.yaw_deg))
                };
                (place_child(position, orientation, ratio, offset, turn), own)
            });
            placements.insert(
                child,
                Moved {
                    from: (e.position, e.orientation(), e.scale),
                    to: (p, turn, child_scale),
                },
            );
            let mut e = e.clone();
            e.position = p;
            e.set_orientation(turn);
            e.scale = child_scale;
            e.validate()?;
            moved.push(e);
        }
        for e in moved {
            self.entities.insert(e.id, e);
        }
        Ok(())
    }

    /// The prefab with this id.
    pub fn prefab(&self, id: &str) -> Option<&Prefab> {
        self.prefabs.iter().find(|p| p.id == id)
    }

    fn prefab_not_found(&self, id: &str) -> WorldError {
        WorldError::PrefabNotFound {
            prefab: id.to_string(),
            known: self
                .prefabs
                .iter()
                .take(MAX_CANDIDATES)
                .map(|p| p.id.clone())
                .collect(),
        }
    }

    /// The entities placed from prefab `id`, in id order.
    pub fn prefab_instances(&self, id: &str) -> Vec<EntityId> {
        self.entities
            .values()
            .filter(|e| e.prefab.as_deref() == Some(id))
            .map(|e| e.id)
            .collect()
    }

    /// The overrides of entity `id`: its components that differ from its prefab's (none for
    /// an entity without a prefab, or one that does not exist).
    pub fn overrides_of(&self, id: EntityId) -> Vec<Component> {
        let Some(e) = self.entities.get(id) else {
            return Vec::new();
        };
        match e.prefab.as_deref().and_then(|p| self.prefab(p)) {
            Some(prefab) => prefab.overrides_of(&e.components),
            None => Vec::new(),
        }
    }

    /// The component types entity `id` lacks though its prefab has them (since 2026-12-26):
    /// what was taken off the instance, in the prefab's order (none for an entity without a
    /// prefab, or one that does not exist).
    pub fn removed_components_of(&self, id: EntityId) -> Vec<String> {
        let Some(e) = self.entities.get(id) else {
            return Vec::new();
        };
        match e.prefab.as_deref().and_then(|p| self.prefab(p)) {
            Some(prefab) => prefab.removed_of(&e.components),
            None => Vec::new(),
        }
    }

    /// Adds `prefab`, or replaces the prefab with its id. Replacing one changes its
    /// instances, wherever they are (prefabs inside prefabs too): each keeps its overrides
    /// (its components that differed from the old prefab) and takes the rest from the new
    /// one, and its children follow the same rule, child by child in the prefab's order
    /// (`instance.rs`, [`World::follow_prefab`]). The prefab is validated first, and the
    /// prefabs as a whole (every prefab a child names exists, no loops, nesting and instance
    /// size within their limits); an invalid one, or a world too full for the children it
    /// adds, changes nothing.
    pub fn put_prefab(&mut self, prefab: Prefab) -> Result<(), WorldError> {
        prefab.validate()?;
        let mut prefabs = self.prefabs.clone();
        let old = match prefabs.iter().position(|p| p.id == prefab.id) {
            Some(index) => {
                let Some(slot) = prefabs.get_mut(index) else {
                    return Err(self.prefab_not_found(&prefab.id));
                };
                Some(std::mem::replace(slot, prefab.clone()))
            }
            None => {
                if prefabs.len() >= MAX_PREFABS {
                    return Err(Ctx::WORLD.invalid(
                        "prefabs",
                        format!("a list of {}", prefabs.len()),
                        format!("a world holds at most {MAX_PREFABS} prefabs"),
                    ));
                }
                prefabs.push(prefab.clone());
                None
            }
        };
        Lookup::new(&prefabs)?;
        let mut next = self.clone();
        let before = std::mem::replace(&mut next.prefabs, prefabs);
        if let Some(old) = old {
            next.follow_prefab(&before, &old, &prefab)?;
            // The instances took components from the prefab without telling the index of the
            // inventory.
            let bears = |p: &Prefab| {
                p.components.iter().any(|c| {
                    matches!(
                        c,
                        Component::Item(_) | Component::Magazine(_) | Component::Container(_)
                    )
                })
            };
            if bears(&old) || bears(&prefab) {
                next.entities.rebuild_placement();
            }
        }
        *self = next;
        Ok(())
    }

    /// Removes prefab `id` and returns it; refused while entities are placed from it (the
    /// error names them).
    pub fn remove_prefab(&mut self, id: &str) -> Result<Prefab, WorldError> {
        let index = self
            .prefabs
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| self.prefab_not_found(id))?;
        if let Some((user, i)) = self.prefabs.iter().find_map(|p| {
            p.children
                .iter()
                .position(|c| c.prefab.as_deref() == Some(id))
                .map(|i| (p, i))
        }) {
            return Err(WorldError::Prefab {
                prefab: id.to_string(),
                message: format!(
                    "prefab \"{}\" places it as its child {i}; remove that child (prefab.set) \
                     or that prefab first",
                    user.id
                ),
            });
        }
        let placed = self.prefab_instances(id);
        if !placed.is_empty() {
            return Err(WorldError::PrefabInUse {
                prefab: id.to_string(),
                count: placed.len(),
                entities: placed
                    .iter()
                    .take(MAX_CANDIDATES)
                    .filter_map(|i| self.entities.get(*i))
                    .map(describe)
                    .collect(),
            });
        }
        Ok(self.prefabs.remove(index))
    }

    /// Places prefab `prefab`: an entity that refers to it, with its components and the
    /// overrides of `spawn`, and one entity per child of the prefab, placed relative to it
    /// and linked to it as their parent (a child that places a prefab places that prefab's
    /// children in turn). The ids are consecutive: the instance's, then its children's depth
    /// first in the prefab's order, which is what lets the file leave them out. All or
    /// nothing: an invalid placement, override or child, or a world too full for them all,
    /// changes nothing.
    pub fn spawn_prefab(&mut self, prefab: &str, spawn: Spawn) -> Result<Spawned, WorldError> {
        let lookup = Lookup::new(&self.prefabs)?;
        let p = lookup
            .get(prefab)
            .ok_or_else(|| self.prefab_not_found(prefab))?;
        check_components(&spawn.overrides, "overrides")?;
        let total = lookup.size(&p.id);
        if self.entities.len().saturating_add(total) > MAX_ENTITIES {
            return Err(WorldError::TooManyEntities {
                count: self.entities.len().saturating_add(total),
                max: MAX_ENTITIES,
            });
        }
        let first = self.next_entity_id.0;
        first
            .checked_add(total as u64)
            .ok_or(WorldError::IdsExhausted)?;
        let root_id = EntityId(first);
        let root = Entity {
            id: root_id,
            name: spawn.name.unwrap_or_else(|| p.name.clone()),
            position: spawn.position,
            rotation_y_deg: spawn.rotation_y_deg,
            pitch_deg: spawn.pitch_deg,
            roll_deg: spawn.roll_deg,
            scale: spawn.scale,
            prefab: Some(p.id.clone()),
            parent: None,
            layer: spawn.layer.clone(),
            prefab_child: None,
            components: p.effective(&spawn.overrides),
        };
        root.validate()?;
        let mut next = first.saturating_add(1);
        let mut placed = vec![root.clone()];
        crate::instance::spawn_children(&lookup, &root, &mut next, &mut placed, 1)?;
        // The instance is a rigid body: what the prefab places below it is checked as a
        // child below a mover ([`World::check_child`]), here where it is placed under the
        // instance, so that nothing is placed when one of them is refused.
        if root.body().is_some() {
            for entity in placed.iter().skip(1) {
                let collider = holds_collider(entity);
                if collider.is_none() && entity.character().is_none() {
                    continue;
                }
                if let Some(levels) = levels_below(&placed, entity, root_id) {
                    return Err(below_mover(entity, root_id, true, levels, collider, true));
                }
            }
        }
        let children = placed
            .iter()
            .filter(|e| e.parent == Some(root_id))
            .map(|e| e.id)
            .collect();
        for e in placed {
            self.entities.insert(e.id, e);
        }
        self.next_entity_id = EntityId(next);
        Ok(Spawned {
            id: root_id,
            children,
        })
    }

    /// Resolves a reference to an entity: an id (`"12"`) or a name, matched without regard to
    /// case and surrounding spaces. An id wins over a name.
    ///
    /// No match is [`WorldError::NotFound`], listing entities whose names contain the
    /// reference (or the first entities); several name matches are [`WorldError::Ambiguous`],
    /// listing them. At most 10 candidates are listed, as `id "name"`.
    #[track_caller]
    pub fn find(&self, reference: &str) -> Result<EntityId, WorldError> {
        let wanted = reference.trim();
        if let Ok(n) = wanted.parse::<u64>()
            && self.entities.contains_key(EntityId(n))
        {
            return Ok(EntityId(n));
        }
        let lower = wanted.to_lowercase();
        // By the names the store keeps; a blank reference, which names every entity without
        // a name, walks as it did.
        let named = if lower.is_empty() {
            None
        } else {
            self.entities.named(&lower)
        };
        let matches: Vec<&Entity> = match named {
            Some(ids) => ids
                .into_iter()
                .filter_map(|id| self.entities.get(id))
                .collect(),
            None => self
                .entities
                .values()
                .filter(|e| e.name.trim().to_lowercase() == lower)
                .collect(),
        };
        match matches.as_slice() {
            [one] => Ok(one.id),
            [] => {
                let close: Vec<String> = self
                    .entities
                    .values()
                    .filter(|e| !lower.is_empty() && e.name.to_lowercase().contains(&lower))
                    .take(MAX_CANDIDATES)
                    .map(describe)
                    .collect();
                let candidates = if close.is_empty() {
                    self.entities
                        .values()
                        .take(MAX_CANDIDATES)
                        .map(describe)
                        .collect()
                } else {
                    close
                };
                Err(WorldError::NotFound {
                    reference: reference.to_string(),
                    candidates,
                })
            }
            many => Err(WorldError::Ambiguous {
                reference: reference.to_string(),
                candidates: many
                    .iter()
                    .take(MAX_CANDIDATES)
                    .map(|e| describe(e))
                    .collect(),
            }),
        }
    }

    /// Checks every invariant of the document and reports the first violation, naming the
    /// entity (if any), the field, the value and what is allowed: the world name, the
    /// terrain, the environment, the view, the sound, the collision layers (`physics.layers`)
    /// and that the `layer` and `collides_with` of every body, solid shape and character name
    /// layers the world has, the entity count, `next_entity_id`, every entity (in id order)
    /// with its components, the scenario: variables, objectives, timers and triggers, and the
    /// materials: each one's fields, and that every surface that names one (a `material`
    /// component, the terrain) names one that exists.
    pub fn validate(&self) -> Result<(), WorldError> {
        self.check(None).map(drop)
    }

    /// [`World::validate`] of a world changed from `before`, which must be valid: the same
    /// result and the same first error, found with less work. The entities are checked only
    /// where they are not the very ones of `before` (in id order), the terrain only when it
    /// differs, and, when entities were removed, the entities that refer to one of them (the
    /// chain of parents above them passes through it), found with a walk over the entities per
    /// level of the deepest chain. Every entity is checked as by `validate` when the change
    /// could make an entity it did not touch invalid in any other way: a prefab changed, a
    /// material went (one that came or changed its numbers leaves every name where it was), a
    /// sheet went or was cut into fewer frames, an entity got another parent,
    /// `next_entity_id` went down, or the terrain's grid changed and a road that flattens the
    /// ground may now take more work than is allowed. Returns how many entities it checked, a
    /// measure of the work (AGENTS.md rule 18).
    ///
    /// When `before` is not valid, an error of `validate` may go unreported; the session
    /// calls this only with a world that passed.
    pub fn validate_change(&self, before: &World) -> Result<usize, WorldError> {
        self.check(Some(before))
    }

    /// What differs between this world and `before`, when their entities can be compared one
    /// by one: [`Changes::changed`] and [`Changes::removed`], in id order. `None` when every
    /// entity must be looked at (the prefabs differ, an entity got another parent,
    /// `next_entity_id` went down, or the two maps cannot be matched node by node). For what
    /// is derived from the entities and kept up to date in place, as a simulation's lists,
    /// solids and spatial index are.
    pub fn changes_since(&self, before: &World) -> Option<Changes> {
        self.changed_entities(before)
    }

    /// The entities of this world that are not the very ones of `before`: new or changed, in
    /// id order ([`Changes::changed`]), when they can be listed and nothing of `before` is
    /// gone; `None` when every entity must be looked at (one of `before` is gone, the
    /// prefabs differ, an entity got another parent). For what is derived from the entities
    /// and made again when it cannot be brought up to date in place, as a renderer's scene
    /// is; what is updated in place for the removed entities too takes
    /// [`World::changes_since`], which lists them.
    pub fn changed_entities_since(&self, before: &World) -> Option<Vec<EntityId>> {
        let changes = self.changes_since(before)?;
        if changes.removed.is_empty() {
            Some(changes.changed)
        } else {
            None
        }
    }

    /// The keys of the entities that differ from `before`'s, when they are all that needs
    /// checking (see [`World::validate_change`]); `None` when every entity must be.
    fn changed_entities(&self, before: &World) -> Option<Changes> {
        // A material that went can leave any entity's reference dangling; one that came or
        // changed its numbers cannot (every name is still there, and nothing an entity is
        // checked against reads a material's fields), so `material.set` on a running world
        // costs what it changed (2026-12-07). The layers too: another table gives every named
        // layer another bit. And a sheet that went or was cut into fewer frames
        // ([`World::sheet_frames_shrank`]).
        if self.prefabs != before.prefabs
            || before
                .materials
                .keys()
                .any(|name| self.material(name).is_none())
            || (self.measured.materials != before.measured.materials
                && before
                    .pack_materials()
                    .keys()
                    .any(|name| self.material(name).is_none()))
            || self.sheet_frames_shrank(before)
            || self.physics != before.physics
            || self.next_entity_id < before.next_entity_id
        {
            return None;
        }
        let mut changes = self.entities.changes(&before.entities)?;
        self.add_stowage_changes(before, &mut changes);
        let reparented = changes.changed.iter().any(|&key| {
            match (self.entities.get(key), before.entities.get(key)) {
                (Some(now), Some(then)) => now.parent != then.parent,
                _ => false,
            }
        });
        (!reparented).then_some(changes)
    }

    /// Whether a sheet went, or was cut into fewer frames than it had, since `before`: the two
    /// changes of the sheet table that can leave an entity's reference bad, a sprite's frame
    /// or a tile map's tile past the sheet's last, or a name nothing answers to. A sheet that
    /// came, one cut into as many frames or more and one whose image changed leave every
    /// reference good, so no entity is checked again for them.
    fn sheet_frames_shrank(&self, before: &World) -> bool {
        before.sheets.iter().any(|(name, was)| {
            self.sheets
                .get(name)
                .is_none_or(|now| now.frames() < was.frames())
        })
    }

    /// An item that moved from a slot to another, or into or out of one, is not itself changed
    /// (its container is), but what is derived from it is out of date: it was drawn or hit
    /// and is not, or the other way round. Adds the items the changed and removed containers
    /// list, before and after, to the changes.
    fn add_stowage_changes(&self, before: &World, changes: &mut Changes) {
        let (now, then) = (&self.entities.placement, &before.entities.placement);
        if now.inventory.is_empty() && then.inventory.is_empty() {
            return;
        }
        let mut extra: BTreeSet<EntityId> = BTreeSet::new();
        for id in changes.changed.iter().chain(&changes.removed) {
            for placement in [now, then] {
                if let Some(items) = placement.listed.get(id) {
                    extra.extend(items.iter().copied());
                }
            }
        }
        for id in extra {
            if self.entities.contains_key(id) {
                changes.changed.push(id);
            } else if before.entities.contains_key(id) {
                changes.removed.push(id);
            }
        }
        changes.changed.sort_unstable();
        changes.changed.dedup();
        changes.removed.sort_unstable();
        changes.removed.dedup();
    }

    /// Checks the document (see [`World::validate`]), or the change from a valid `before`
    /// (see [`World::validate_change`]); the number of entities checked.
    fn check(&self, before: Option<&World>) -> Result<usize, WorldError> {
        let ctx = Ctx::WORLD;
        ctx.name("name", &self.name)?;
        if let Some(terrain) = &self.terrain
            && before.is_none_or(|b| b.terrain.as_ref() != Some(terrain))
        {
            terrain.validate()?;
        }
        self.check_materials()?;
        self.check_surfaces()?;
        self.check_soils()?;
        self.check_soil()?;
        if let Some(deformation) = &self.deformation {
            deformation.validate("deformation")?;
        }
        if let Some(runoff) = &self.runoff {
            runoff.validate("runoff")?;
            if !runoff.cells.is_empty() {
                let Some(terrain) = &self.terrain else {
                    return Err(Ctx::WORLD.invalid(
                        "runoff.cells",
                        format!("{} cells", runoff.cells.len()),
                        "a world with no terrain keeps no water on its ground",
                    ));
                };
                let (half, cell) = (terrain.size_m * 0.5, runoff.cell_size());
                for (i, kept) in runoff.cells.iter().enumerate() {
                    let centre = Runoff::centre_of(kept.cell, cell);
                    if centre[0] < -half
                        || centre[0] >= half
                        || centre[1] < -half
                        || centre[1] >= half
                    {
                        return Err(Ctx::WORLD.invalid(
                            format!("runoff.cells[{i}].cell"),
                            format!("{:?}", kept.cell),
                            format!(
                                "a cell of the terrain's square, {cell} m cells over \
                                 {:.1} m about the origin",
                                terrain.size_m
                            ),
                        ));
                    }
                }
            }
        }
        self.check_sheets()?;
        if before.is_none_or(|b| b.sides != self.sides) {
            self.sides.validate()?;
        }
        self.environment.validate()?;
        self.view.validate()?;
        if let Some(sound) = &self.sound {
            sound.validate()?;
        }
        if let Some(network) = &self.network {
            network.validate()?;
        }
        if let Some(audio) = &self.audio_environment {
            audio.validate(Ctx::WORLD)?;
        }
        if let Some(mixer) = &self.audio {
            mixer.validate()?;
        }
        if let Some(layers) = &self.physics
            && before.is_none_or(|b| b.physics.as_ref() != Some(layers))
        {
            layers.validate(Ctx::WORLD)?;
        }
        if self.entities.len() > MAX_ENTITIES {
            return Err(WorldError::TooManyEntities {
                count: self.entities.len(),
                max: MAX_ENTITIES,
            });
        }
        if self.next_entity_id.0 == 0 {
            return Err(ctx.invalid(
                "next_entity_id",
                0,
                "it must be at least 1, and above every entity id",
            ));
        }
        if self.prefabs.len() > MAX_PREFABS {
            return Err(ctx.invalid(
                "prefabs",
                format!("a list of {}", self.prefabs.len()),
                format!("a world holds at most {MAX_PREFABS} prefabs"),
            ));
        }
        // The prefabs of `before` passed: the same list (a world and its copies share it
        // until one changes a prefab) is not read again, prefab by prefab and part by part.
        let same_prefabs = before.is_some_and(|b| b.prefabs == self.prefabs);
        let mut prefabs: BTreeMap<&str, &Prefab> = BTreeMap::new();
        for prefab in &self.prefabs {
            if !same_prefabs {
                prefab.validate()?;
            }
            if prefabs.insert(prefab.id.as_str(), prefab).is_some() {
                return Err(WorldError::Prefab {
                    prefab: prefab.id.clone(),
                    message: "the id is used by more than one prefab; every prefab needs its \
                              own id"
                        .to_string(),
                });
            }
        }
        if !same_prefabs {
            Lookup::new(&self.prefabs)?;
        }
        // A road that flattens the ground may take at most ROAD_FLATTEN_WORK_MAX on the
        // terrain's grid, and a river that cuts its bed RIVER_BED_WORK_MAX: checked here,
        // where the terrain is known, as the terrain's own edits are above. Only a flattening
        // road or a cutting river costs anything.
        let grid = self.terrain.as_ref().map(Terrain::grid).transpose()?;
        let regrid = crate::ground::grid_changed(self.terrain.as_ref(), before);
        let checked = match before.and_then(|b| self.changed_entities(b)) {
            Some(changes) => {
                // A character a kept world has seated in a vehicle the change touched or
                // removed: its seat may be gone or renamed under it. Looked for only where a
                // vehicle is among them, as it is a walk of the world (AGENTS.md rule 18).
                let vehicles = merged(changes.changed.clone(), changes.removed.clone());
                let bodies = vehicles.clone();
                let is_body = |id: EntityId| {
                    self.entity(id).is_some_and(|e| e.character().is_some())
                        || before
                            .is_some_and(|b| b.entity(id).is_some_and(|e| e.character().is_some()))
                };
                let is_vehicle = |id: EntityId| {
                    self.entity(id).is_some_and(|e| e.vehicle().is_some())
                        || before
                            .is_some_and(|b| b.entity(id).is_some_and(|e| e.vehicle().is_some()))
                };
                let mut keys = changes.changed;
                if !changes.removed.is_empty() {
                    keys = merged(keys, self.referring_to(&changes.removed));
                    keys = merged(keys, self.jointed_to(&changes.removed));
                    keys = merged(keys, self.keyed_to(&changes.removed));
                    keys = merged(keys, self.felled_to(&changes.removed));
                    keys = merged(keys, self.seats_controlling(&changes.removed));
                }
                if vehicles.iter().any(|&id| is_vehicle(id)) {
                    keys = merged(keys, self.seated_in(&vehicles));
                }
                // A character a kept world has dragging a body the change touched or removed
                // (`bodies`, the same changed and removed as above): its body may be gone or
                // no character any more. Looked for only where a character is among them, as
                // it is a walk of the world.
                if bodies.iter().any(|&id| is_body(id)) {
                    keys = merged(keys, self.dragging_in(&bodies));
                }
                // A seat's control names an actuator: an entity of the change that has a joint
                // (now or before: its actuator may have gone) takes the vehicles whose seats
                // control it along into the check.
                if let Some(was) = before {
                    let jointed: Vec<EntityId> = keys
                        .iter()
                        .copied()
                        .filter(|id| {
                            was.entities.get(*id).is_some_and(|e| e.joint().is_some())
                                || self.entities.get(*id).is_some_and(|e| e.joint().is_some())
                        })
                        .collect();
                    if !jointed.is_empty() {
                        keys = merged(keys, self.seats_controlling(&jointed));
                    }
                }
                // A terrain gained or lost: a prism on it is checked again, as it would
                // stand on nothing (its rule asks only whether there is a terrain).
                if before.is_some_and(|b| b.terrain.is_some() != self.terrain.is_some()) {
                    keys = merged(keys, self.on_the_ground());
                }
                if let Some(before) = before {
                    // An entity that lost its body leaves a joint to it with nothing to hold.
                    let unbodied: Vec<EntityId> = keys
                        .iter()
                        .copied()
                        .filter(|&key| {
                            before.entity(key).is_some_and(|e| e.body().is_some())
                                && self.entities.get(key).is_some_and(|e| e.body().is_none())
                        })
                        .collect();
                    if !unbodied.is_empty() {
                        keys = merged(keys, self.jointed_to(&unbodied));
                    }
                }
                for &key in &keys {
                    if let Some(entity) = self.entities.get(key) {
                        self.check_entity(key, entity, &prefabs)?;
                        if let Some(grid) = &grid {
                            crate::ground::check_flatten_work(entity, grid)?;
                            crate::ground::check_bed_work(entity, grid)?;
                        }
                    }
                }
                // Another grid: every flattening road's work, and every river bed's, is another.
                if let Some(grid) = grid.filter(|_| regrid) {
                    for entity in self.entities.values() {
                        crate::ground::check_flatten_work(entity, &grid)?;
                        crate::ground::check_bed_work(entity, &grid)?;
                    }
                }
                self.check_bodies(keys.iter().filter_map(|key| self.entities.get(*key)))?;
                self.check_below(
                    before,
                    keys.iter().filter_map(|key| self.entities.get(*key)),
                )?;
                self.check_joints(keys.iter().filter_map(|key| self.entities.get(*key)))?;
                self.check_seat_controls(keys.iter().filter_map(|key| self.entities.get(*key)))?;
                self.check_doors(keys.iter().filter_map(|key| self.entities.get(*key)))?;
                self.check_seats(keys.iter().filter_map(|key| self.entities.get(*key)))?;
                self.check_fellings(keys.iter().filter_map(|key| self.entities.get(*key)))?;
                self.check_drags(keys.iter().filter_map(|key| self.entities.get(*key)))?;
                layers::check_entity_layers(
                    self,
                    keys.iter().filter_map(|key| self.entities.get(*key)),
                )?;
                self.check_physics_counts(before, Some(&keys))?;
                keys.len()
            }
            None => {
                for (key, entity) in self.entities.iter() {
                    self.check_entity(key, entity, &prefabs)?;
                    if let Some(grid) = &grid {
                        crate::ground::check_flatten_work(entity, grid)?;
                        crate::ground::check_bed_work(entity, grid)?;
                    }
                }
                self.check_bodies(self.entities.values())?;
                self.check_below(Some(self), self.entities.values())?;
                self.check_joints(self.entities.values())?;
                self.check_seat_controls(self.entities.values())?;
                self.check_doors(self.entities.values())?;
                self.check_seats(self.entities.values())?;
                self.check_fellings(self.entities.values())?;
                self.check_drags(self.entities.values())?;
                layers::check_entity_layers(self, self.entities.values())?;
                self.check_physics_counts(None, None)?;
                self.entities.len()
            }
        };
        // Where the items are: a world with no inventory has nothing to check.
        if !self.entities.placement.inventory.is_empty()
            || before.is_some_and(|b| !b.entities.placement.inventory.is_empty())
        {
            self.check_inventory()?;
        }
        crate::scenario::validate(&self.vars, &self.objectives, &self.timers, &self.triggers)?;
        crate::scenario::validate_scripts(&self.scripts)?;
        Ok(checked)
    }

    /// A material under its name: a plain name, the fields in range, its effect one there is.
    fn check_material(&self, name: &str, material: &Material) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if !crate::material::is_material_name(name) {
            return Err(ctx.invalid(
                "materials",
                name,
                format!(
                    "a material's name is 1 to {} ASCII letters, digits, `-` and `_`, such \
                     as \"concrete_block\"",
                    crate::limits::MAX_MATERIAL_NAME_CHARS
                ),
            ));
        }
        material.validate(ctx, &format!("materials.{name}"))?;
        match &material.effect {
            Some(effect) => self.check_effect_as(
                ctx,
                &format!("materials.{name}.effect"),
                crate::effect::Place::Material,
                effect,
            ),
            None => Ok(()),
        }
    }

    /// The materials table: at most [`MAX_MATERIALS`], each valid, and the ground's material
    /// one the world knows ([`Self::material`]). (What an entity's `material` component names
    /// is checked with the entity.)
    pub(crate) fn check_materials(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.materials.len() > MAX_MATERIALS {
            return Err(ctx.invalid(
                "materials",
                format!("a table of {}", self.materials.len()),
                format!("a world defines at most {MAX_MATERIALS} materials"),
            ));
        }
        for (name, material) in &self.materials {
            self.check_material(name, material)?;
        }
        if let Some(name) = self.terrain.as_ref().and_then(|t| t.material.as_deref())
            && self.material(name).is_none()
        {
            return Err(unknown_material(
                ctx,
                "terrain.material",
                name,
                self.material_names(),
            ));
        }
        for (i, layer) in self
            .terrain
            .iter()
            .flat_map(|t| t.layers.iter())
            .enumerate()
        {
            if let Some(name) = layer.made_of.as_deref()
                && self.material(name).is_none()
            {
                return Err(unknown_material(
                    ctx,
                    &format!("terrain.layers[{i}].made_of"),
                    name,
                    self.material_names(),
                ));
            }
        }
        Ok(())
    }

    /// The sheets table: at most [`MAX_SHEETS`], every name a plain name, every sheet's
    /// fields in range. (What an entity's `sprite` or `tilemap` names is checked with the
    /// entity.)
    fn check_sheets(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.sheets.len() > MAX_SHEETS {
            return Err(ctx.invalid(
                "sheets",
                format!("a table of {}", self.sheets.len()),
                format!("a world defines at most {MAX_SHEETS} sheets"),
            ));
        }
        for (name, sheet) in &self.sheets {
            if !is_sheet_name(name) {
                return Err(ctx.invalid(
                    "sheets",
                    format!("{name:?}"),
                    format!(
                        "a sheet's name is 1 to {} ASCII letters, digits, `-` and `_`, such as \
                         \"town\"",
                        crate::limits::MAX_SHEET_NAME_CHARS
                    ),
                ));
            }
            sheet.validate(ctx, &format!("sheets.{name}"))?;
        }
        Ok(())
    }

    /// The entities still in the world whose chain of parents passes through one of `gone`
    /// (in id order): the only entities a removal can leave invalid, checked as by
    /// [`World::validate_change`]. A walk over the entities per level: the children of a
    /// `gone` entity, then theirs, at most [`MAX_HIERARCHY_DEPTH`] levels; nothing more once a
    /// level finds none. In id order.
    fn referring_to(&self, gone: &[EntityId]) -> Vec<EntityId> {
        let mut hit: Vec<EntityId> = gone.to_vec();
        let mut found: BTreeSet<EntityId> = BTreeSet::new();
        for _ in 0..=MAX_HIERARCHY_DEPTH {
            let next: Vec<EntityId> = self
                .entities
                .values()
                .filter(|e| e.parent.is_some_and(|p| hit.binary_search(&p).is_ok()))
                .map(|e| e.id)
                .filter(|c| !found.contains(c))
                .collect();
            if next.is_empty() {
                break;
            }
            found.extend(next.iter().copied());
            hit = next;
        }
        found.into_iter().collect()
    }

    /// The checks of one entity stored under `key`: its id, its own fields and components,
    /// its prefab and its parents.
    /// The rule of a prism on the terrain (`shape.base` `terrain`, 2026-12-08): the world
    /// has a terrain for its walls to be taken down to. A corner off the terrain stands on
    /// the entity's base ([`crate::prism::bottoms`]), so nothing else is refused here.
    fn check_prism_base(&self, key: EntityId, entity: &Entity) -> Result<(), WorldError> {
        if self.terrain.is_some() {
            return Ok(());
        }
        let on_the_ground = entity
            .shape()
            .filter(|shape| shape.kind == crate::ShapeKind::Prism && !shape.base.is_flat());
        if on_the_ground.is_none() {
            return Ok(());
        }
        Err(Ctx::entity(key).invalid(
            "shape.base",
            "\"terrain\"",
            "a prism whose bottom follows the ground stands on a terrain, and this world has \
             no terrain; give the world a terrain (terrain.set) before it, or leave `base` out",
        ))
    }

    /// The entities with a prism on the terrain ([`Self::check_prism_base`]), in id order.
    fn on_the_ground(&self) -> Vec<EntityId> {
        self.entities
            .iter()
            .filter(|(_, entity)| {
                entity.shape().is_some_and(|shape| {
                    shape.kind == crate::ShapeKind::Prism && !shape.base.is_flat()
                })
            })
            .map(|(id, _)| id)
            .collect()
    }

    fn check_entity(
        &self,
        key: EntityId,
        entity: &Entity,
        prefabs: &BTreeMap<&str, &Prefab>,
    ) -> Result<(), WorldError> {
        let ectx = Ctx::entity(key);
        if entity.id != key {
            return Err(ectx.invalid(
                "id",
                entity.id,
                format!("it must stay {key}, the id the entity is stored under"),
            ));
        }
        if key.0 == 0 {
            return Err(ectx.invalid("id", 0, "entity ids start at 1"));
        }
        if key >= self.next_entity_id {
            return Err(WorldError::EntityIdNotBelowNext {
                id: key,
                next: self.next_entity_id,
            });
        }
        entity.validate()?;
        self.check_prism_base(key, entity)?;
        if let Some(made_of) = entity.made_of()
            && self.material(&made_of.material).is_none()
        {
            return Err(unknown_material(
                ectx,
                "components.material",
                &made_of.material,
                self.material_names(),
            ));
        }
        if let Some(plates) = entity.plates() {
            for (i, plate) in plates.plates.iter().enumerate() {
                if self.material(&plate.material).is_none() {
                    return Err(unknown_material(
                        ectx,
                        &format!("components.plates[{i}].material"),
                        &plate.material,
                        self.material_names(),
                    ));
                }
            }
        }
        if let Some(effect) = entity.effect() {
            self.check_effect_as(ectx, "effect", crate::effect::Place::Component, effect)?;
        }
        if let Some(load) = entity.load()
            && !self.knows_soil(&load.soil)
        {
            return Err(ectx.invalid(
                "components.load.soil",
                &load.soil,
                format!(
                    "it must name a soil the world knows: one of {} or an entry of the \
                     world's soils{}",
                    crate::soil::Soil::NAMES.join(", "),
                    crate::soil::known_list(&self.soils)
                ),
            ));
        }
        if let Some(sprite) = entity.sprite() {
            let sheet = self.sheet_of(ectx, "sprite.sheet", &sprite.sheet)?;
            if sprite.frame >= sheet.frames() {
                return Err(frame_out_of_range(
                    ectx,
                    "sprite.frame",
                    sprite.frame,
                    &sprite.sheet,
                    sheet,
                ));
            }
        }
        if let Some(map) = entity.tile_map() {
            let sheet = self.sheet_of(ectx, "tilemap.sheet", &map.sheet)?;
            if let Some((i, tile)) = map.tile_out_of_range(sheet.frames()) {
                return Err(frame_out_of_range(
                    ectx,
                    || format!("tilemap.tiles[{i}]"),
                    u32::try_from(tile).unwrap_or(0),
                    &map.sheet,
                    sheet,
                ));
            }
        }
        // An instance may lack a component type of its prefab (since 2026-12-26,
        // `docs/design/journal.md`, *Prefabs*): the file keeps it as `removed_components`, and
        // the entity's own checks above refused a component another one needs, as for any
        // entity.
        if let Some(id) = &entity.prefab {
            prefabs
                .get(id.as_str())
                .ok_or_else(|| unknown_prefab(ectx, id, &self.prefabs))?;
        }
        self.check_parent(entity)?;
        Ok(())
    }

    /// No entity with a `body` component sits in a slot: an item in a slot is carried, not
    /// moved by the physics, and a body on it would stand at a position that means nothing
    /// while it is stowed. A pick up takes the `body` off ([`crate::World::stow`]); a document
    /// that keeps one is refused here. Of `checked` (every entity of a full check, or those a
    /// change touched).
    fn check_bodies<'a>(
        &self,
        checked: impl Iterator<Item = &'a Entity>,
    ) -> Result<(), WorldError> {
        for entity in checked {
            if entity.body().is_some()
                && let Some(inside) = self.inside(entity.id)
                && let Err(e) = self.check_not_stowed_body(entity, inside)
            {
                return Err(e);
            }
        }
        Ok(())
    }

    /// What may be below the movers among `checked` ([`is_mover`]): every entity of a full
    /// check, or those a change touched. Each is checked as a child ([`World::check_child`]),
    /// and one that is a mover now and was none in `before` has everything below it checked
    /// too ([`World::check_mover`]): what stands below it is not among the entities a change
    /// touched, and the mover is what the change made. A full check passes itself as
    /// `before`: there every entity is a checked child already.
    fn check_below<'a>(
        &self,
        before: Option<&World>,
        checked: impl Iterator<Item = &'a Entity>,
    ) -> Result<(), WorldError> {
        for entity in checked {
            self.check_child(entity)?;
            if is_mover(entity)
                && !before.is_some_and(|b| b.entities.get(entity.id).is_some_and(is_mover))
            {
                self.check_mover(entity)?;
            }
        }
        Ok(())
    }

    /// Everything below the mover `entity` is checked against that mover, at however many
    /// levels: what the change made a mover is responsible for all of it, also below a mover
    /// of its own that was one before (a character below a character stands; below the rigid
    /// body the character has come under, it does not). The error is the first child's that is
    /// not allowed, on its `parent`, the sentence a whole check gives for the same world: so a
    /// change and a whole check report the same first error.
    fn check_mover(&self, entity: &Entity) -> Result<(), WorldError> {
        let body = entity.body().is_some();
        for below in self.descendants(entity.id) {
            let Some(child) = self.entities.get(below) else {
                continue;
            };
            let collider = holds_collider(child);
            if collider.is_none() && (!body || child.character().is_none()) {
                continue;
            }
            if let Some(levels) = self.levels_under(child, entity.id) {
                return Err(below_mover(child, entity.id, body, levels, collider, false));
            }
        }
        Ok(())
    }

    /// How many levels up the root `root` is above `entity` in this world: `None` when it is
    /// not below it, or not within [`MAX_HIERARCHY_DEPTH`].
    fn levels_under(&self, entity: &Entity, root: EntityId) -> Option<usize> {
        let mut levels = 1;
        let mut above = entity.parent?;
        while levels <= MAX_HIERARCHY_DEPTH {
            if above == root {
                return Some(levels);
            }
            above = self.entities.get(above)?.parent?;
            levels += 1;
        }
        None
    }

    /// What `entity` may be below the first mover above it ([`World::child_foul`]), when it
    /// has a parent: below a rigid body or a character a child holds no collider (a `shape`
    /// that is solid, or a `model` that is: it would be a collider where the mover is moved,
    /// and shove the body or stop the character), and below a rigid body a child is no
    /// character (its capsule would stand inside the body and shove it: a character rides in
    /// a seat, or stands on the body, whose tick carries it). A child with a `body` of its own
    /// is refused whatever is above it ([`Entity::validate`]). The error is the child's, on
    /// its `parent`.
    fn check_child(&self, entity: &Entity) -> Result<(), WorldError> {
        match self.child_foul(entity, None) {
            None => Ok(()),
            Some((above, body, levels, collider)) => {
                Err(below_mover(entity, above, body, levels, collider, false))
            }
        }
    }

    /// Why `entity` may not stand where it does ([`World::check_child`]): the mover above it,
    /// whether that is a rigid body, how many levels up it is, and the part of the entity
    /// that is a collider ([`holds_collider`]; `None` with a character below a rigid body).
    /// `None` when it may. The chain of parents is walked as the world has it, except that it
    /// leaves `via` for the parent it is about to have (`(entity, parent)`), for an entity
    /// that is being attached with what is below it.
    fn child_foul(
        &self,
        entity: &Entity,
        via: Option<(EntityId, EntityId)>,
    ) -> Option<(EntityId, bool, usize, Option<&'static str>)> {
        let collider = holds_collider(entity);
        if collider.is_none() && entity.character().is_none() {
            return None;
        }
        let mut above = entity.parent;
        for levels in 1..=MAX_HIERARCHY_DEPTH {
            let parent = self.entities.get(above?)?;
            if is_mover(parent) {
                let body = parent.body().is_some();
                // A character below a character walks there, and is carried: not foul.
                return (collider.is_some() || body).then_some((parent.id, body, levels, collider));
            }
            above = match via {
                Some((from, to)) if parent.id == from => Some(to),
                _ => parent.parent,
            };
        }
        None
    }

    /// The error for a `body` on the item `entity`, which sits in the slot `inside`: an item
    /// in a slot is not a rigid body.
    fn check_not_stowed_body(&self, entity: &Entity, inside: Inside) -> Result<(), WorldError> {
        let slot = self
            .entity(inside.container)
            .and_then(Entity::container)
            .and_then(|c| c.slots.get(inside.slot))
            .map_or_else(String::new, |s| s.name.clone());
        let ctx = crate::error::Ctx::entity(entity.id);
        Err(ctx.invalid(
            "components",
            "{\"type\": \"body\"}",
            format!(
                "an item in a slot is not a rigid body: entity {} is in slot {slot:?} of \
                 entity {}; take the `body` off, or the item out of the slot",
                entity.id, inside.container
            ),
        ))
    }

    /// The joints of the entities `checked`: each names, when it names another entity, one
    /// that is in the world and has a `body` component. That the joint's own entity has a
    /// body is the entity's check ([`Entity::validate`]).
    fn check_joints<'a>(
        &self,
        checked: impl Iterator<Item = &'a Entity>,
    ) -> Result<(), WorldError> {
        for entity in checked {
            let Some(joint) = entity.joint() else {
                continue;
            };
            let Some(other) = joint.other else {
                continue;
            };
            let ctx = Ctx::entity(entity.id);
            match self.entities.get(other) {
                None => {
                    return Err(ctx.invalid(
                        "joint.other",
                        other,
                        "no entity of this world has that id; name an entity that has a `body` \
                         component, or leave `other` out to joint it to the world",
                    ));
                }
                Some(named) if named.body().is_none() => {
                    return Err(ctx.invalid(
                        "joint.other",
                        format!("entity {other}"),
                        "that entity has no `body` component, and a joint joins two rigid bodies; \
                         give it one first (body.add), name another, or leave `other` out to \
                         joint it to the world",
                    ));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// The `controls` of the seats of the vehicles `checked`: each names an entity that is in
    /// the world, whose `joint` has an `actuator`, and that hangs from the vehicle
    /// ([`World::actuator_head`]).
    fn check_seat_controls<'a>(
        &self,
        checked: impl Iterator<Item = &'a Entity>,
    ) -> Result<(), WorldError> {
        for entity in checked {
            let Some(vehicle) = entity.vehicle() else {
                continue;
            };
            for (index, seat) in vehicle.seats.iter().enumerate() {
                for (place, control) in seat.controls.iter().enumerate() {
                    let ctx = Ctx::entity(entity.id);
                    let field = || format!("vehicle.seats[{index}].controls[{place}].actuator");
                    let actuator = control.actuator;
                    match self.entities.get(actuator) {
                        None => {
                            return Err(ctx.invalid(
                                field(),
                                actuator,
                                "no entity of this world has that id; name an entity whose \
                                 `joint` has an `actuator` and that hangs from this vehicle",
                            ));
                        }
                        Some(named)
                            if named.joint().and_then(|joint| joint.actuator()).is_none() =>
                        {
                            return Err(ctx.invalid(
                                field(),
                                format!("entity {actuator}"),
                                "that entity's `joint` has no `actuator`; give it one \
                                 (joint.set with `actuator`), or name another",
                            ));
                        }
                        Some(_) => {}
                    }
                    match self.actuator_head(actuator) {
                        Some(head) if head == entity.id => {}
                        Some(head) if head == actuator => {
                            return Err(ctx.invalid(
                                field(),
                                format!("entity {actuator}"),
                                "its joint is to the world, so it hangs from no vehicle; a seat \
                                 drives the actuators of its own vehicle (an agent drives this one \
                                 with sim.input naming it)",
                            ));
                        }
                        Some(head) => {
                            return Err(ctx.invalid(
                                field(),
                                format!("entity {actuator}"),
                                format!(
                                    "it hangs from entity {head}, not from this vehicle; a seat \
                                     drives the actuators of its own vehicle"
                                ),
                            ));
                        }
                        None => {
                            return Err(ctx.invalid(
                                field(),
                                format!("entity {actuator}"),
                                format!(
                                    "the chain of joints holding it is a loop or longer than \
                                     {ACTUATOR_CHAIN_MAX}; give it a `joint` whose `other` hangs \
                                     from this vehicle"
                                ),
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The counts of the physics a world may hold ([`crate::limits::MAX_RIGID_BODIES`],
    /// [`crate::limits::MAX_PHYSICS_JOINTS`] and [`crate::limits::MAX_VEHICLES`]): the entities
    /// with a `body`, a `joint` and a `vehicle` component, each at most its limit, refused with
    /// the count and the limit. A whole validation counts each of the three. A change
    /// (`checked`: the entities that differ from `before`, which was valid) counts one only
    /// when an entity of the change has it now and had it not before: a count can grow only
    /// through such an entity, and the sentence names the first of them. `before` without
    /// `checked` is a change whose entities cannot be matched one by one: every count is
    /// taken, as by a whole validation.
    fn check_physics_counts(
        &self,
        before: Option<&World>,
        checked: Option<&[EntityId]>,
    ) -> Result<(), WorldError> {
        for counted in COUNTED {
            // The first entity of the change that gained this one.
            let gained = match (before, checked) {
                (Some(before), Some(checked)) => checked
                    .iter()
                    .filter_map(|key| self.entities.get(*key))
                    .find(|entity| {
                        (counted.has)(entity)
                            && !before
                                .entities
                                .get(entity.id)
                                .is_some_and(|was| (counted.has)(was))
                    })
                    .map(|entity| entity.id),
                _ => None,
            };
            let whole = before.is_none() || checked.is_none();
            if !whole && gained.is_none() {
                continue;
            }
            let count = self
                .entities
                .values()
                .filter(|entity| (counted.has)(entity))
                .count();
            if count <= counted.max {
                continue;
            }
            let allowed = format!(
                "a world holds at most {} {} (entities with a `{}` component); give at most {}",
                counted.max, counted.named, counted.component, counted.max
            );
            return Err(match gained {
                Some(id) => Ctx::entity(id).invalid(
                    counted.component,
                    format!("one more than the world may hold ({count} with it)"),
                    allowed,
                ),
                None => Ctx::WORLD.invalid(counted.field, format!("a count of {count}"), allowed),
            });
        }
        Ok(())
    }

    /// The kept seats of the characters among `checked` (`Character::seated`;
    /// `design/physics.md`, *Seats*): each names an entity of the world that has a `vehicle`
    /// component with a seat of that id, and no other character sits in the same seat. A
    /// fault is refused naming `character.seated.vehicle` or `character.seated.seat`, the
    /// value and the nearest valid one.
    fn check_seats<'a>(&self, checked: impl Iterator<Item = &'a Entity>) -> Result<(), WorldError> {
        let seated: Vec<&Entity> = checked
            .filter(|entity| entity.character().is_some_and(|c| c.seated.is_some()))
            .collect();
        if seated.is_empty() {
            return Ok(());
        }
        // Every seat taken in the world, and by whom: a seat holds one character. One walk of
        // the world, only where a kept seat is checked.
        let mut taken: BTreeMap<(EntityId, &str), Vec<EntityId>> = BTreeMap::new();
        for entity in self.entities.values() {
            if let Some(seated) = entity.character().and_then(|c| c.seated.as_ref()) {
                taken
                    .entry((seated.vehicle, seated.seat.as_str()))
                    .or_default()
                    .push(entity.id);
            }
        }
        for entity in seated {
            let Some(seated) = entity.character().and_then(|c| c.seated.as_ref()) else {
                continue;
            };
            let ctx = Ctx::entity(entity.id);
            let vehicle = match self.entities.get(seated.vehicle) {
                None => {
                    return Err(ctx.invalid(
                        "character.seated.vehicle",
                        seated.vehicle,
                        "no entity of this world has that id; name the vehicle whose seat it \
                         is (a vehicle.add), or take `seated` off the character",
                    ));
                }
                Some(named) if named.vehicle().is_none() => {
                    return Err(ctx.invalid(
                        "character.seated.vehicle",
                        format!("entity {}", seated.vehicle),
                        "that entity has no `vehicle` component, and a seat is a vehicle's; \
                         name a vehicle of this world, or take `seated` off the character",
                    ));
                }
                Some(named) => named.vehicle(),
            };
            let Some(seats) = vehicle else {
                continue;
            };
            if !seats.seats.iter().any(|seat| seat.id == seated.seat) {
                let ids: Vec<String> = seats
                    .seats
                    .iter()
                    .map(|seat| format!("{:?}", seat.id))
                    .collect();
                return Err(ctx.invalid(
                    "character.seated.seat",
                    format!("{:?}", seated.seat),
                    format!(
                        "entity {} has no seat with that id; its seats are {}; name one of \
                         them, or take `seated` off the character",
                        seated.vehicle,
                        ids.join(", ")
                    ),
                ));
            }
            let sitters = taken
                .get(&(seated.vehicle, seated.seat.as_str()))
                .map_or(&[][..], Vec::as_slice);
            if let Some(other) = sitters.iter().find(|&&other| other != entity.id) {
                return Err(ctx.invalid(
                    "character.seated.seat",
                    format!("{:?}", seated.seat),
                    format!(
                        "entity {} sits in seat {:?} of entity {} already; a seat holds one \
                         character: take `seated` off the other",
                        other, seated.seat, seated.vehicle
                    ),
                ));
            }
        }
        Ok(())
    }

    /// The felled plants among the entities `checked`: each names, when it names a trunk, an
    /// entity that is in the world (the entity's own rule refuses the plant itself).
    fn check_fellings<'a>(
        &self,
        checked: impl Iterator<Item = &'a Entity>,
    ) -> Result<(), WorldError> {
        for entity in checked {
            let Some(felled) = entity.plant().and_then(|plant| plant.felled.as_ref()) else {
                continue;
            };
            let Some(trunk) = felled.trunk else {
                continue;
            };
            if self.entities.contains_key(trunk) {
                continue;
            }
            return Err(Ctx::entity(entity.id).invalid(
                "plant.felled.trunk",
                trunk,
                "no entity of this world has that id; name the entity the felling made \
                 (plant.fell makes it), or set it to null when the trunk is gone",
            ));
        }
        Ok(())
    }

    /// The kept drags of the characters among `checked` (`Character::dragging`;
    /// `design/physics.md`, *Dragging a body*): each names an entity of the world that has a
    /// `character` component, not itself, and no other character drags the same body. A
    /// fault is refused naming `character.dragging`, the value and the nearest valid one.
    /// Whether the body is down is not a document's to say: a start ends the hold in its first
    /// tick if the body is up (`gamecraft_sim::drag`).
    fn check_drags<'a>(&self, checked: impl Iterator<Item = &'a Entity>) -> Result<(), WorldError> {
        let dragging: Vec<&Entity> = checked
            .filter(|entity| entity.character().is_some_and(|c| c.dragging.is_some()))
            .collect();
        if dragging.is_empty() {
            return Ok(());
        }
        // Every body dragged in the world, and by whom: a body is dragged by one character.
        // One walk of the world, only where a kept drag is checked.
        let mut holders: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        for entity in self.entities.values() {
            if let Some(body) = entity.character().and_then(|c| c.dragging) {
                holders.entry(body).or_default().push(entity.id);
            }
        }
        for entity in dragging {
            let Some(body) = entity.character().and_then(|c| c.dragging) else {
                continue;
            };
            let ctx = Ctx::entity(entity.id);
            if body == entity.id {
                return Err(ctx.invalid(
                    "character.dragging",
                    body,
                    "a character drags another one; name the body it has taken hold of, or take \
                     `dragging` off the character",
                ));
            }
            match self.entities.get(body) {
                None => {
                    return Err(ctx.invalid(
                        "character.dragging",
                        body,
                        "no entity of this world has that id; name the character whose body it \
                         drags, or take `dragging` off the character",
                    ));
                }
                Some(named) if named.character().is_none() => {
                    return Err(ctx.invalid(
                        "character.dragging",
                        format!("entity {body}"),
                        "that entity has no `character` component, and a body that is dragged \
                         is a character's; name a character of this world, or take `dragging` \
                         off the character",
                    ));
                }
                Some(_) => {}
            }
            if let Some(other) = holders
                .get(&body)
                .and_then(|others| others.iter().find(|&&other| other != entity.id))
            {
                return Err(ctx.invalid(
                    "character.dragging",
                    body,
                    format!(
                        "entity {other} drags entity {body} already; a body is dragged by one \
                         character: take `dragging` off the other"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// The doors of the entities `checked`: each names, when it names a key, an entity that
    /// is in the world and has an `item` component.
    fn check_doors<'a>(&self, checked: impl Iterator<Item = &'a Entity>) -> Result<(), WorldError> {
        for entity in checked {
            let Some(door) = entity.door() else {
                continue;
            };
            let Some(key) = door.key else {
                continue;
            };
            let ctx = Ctx::entity(entity.id);
            match self.entities.get(key) {
                None => {
                    return Err(ctx.invalid(
                        "door.key",
                        key,
                        "no entity of this world has that id; name an entity that has an `item` \
                         component, or leave the key out",
                    ));
                }
                Some(named) if named.item().is_none() => {
                    return Err(ctx.invalid(
                        "door.key",
                        format!("entity {key}"),
                        "that entity has no `item` component, and a key is an item a character \
                         holds; give it one first (item.add), name another, or leave the key out",
                    ));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// An entity's parent exists, is not the entity itself, and the chain above it ends
    /// within [`MAX_HIERARCHY_DEPTH`] steps (no loop).
    fn check_parent(&self, entity: &Entity) -> Result<(), WorldError> {
        let ctx = Ctx::entity(entity.id);
        let mut above = entity.parent;
        for _ in 0..=MAX_HIERARCHY_DEPTH {
            let Some(parent) = above else {
                return Ok(());
            };
            if parent == entity.id {
                return Err(ctx.invalid(
                    "parent",
                    parent,
                    "an entity cannot be its own parent, nor below itself",
                ));
            }
            let Some(p) = self.entities.get(parent) else {
                return Err(ctx.invalid(
                    "parent",
                    parent,
                    "no entity has that id; a parent must exist (or leave `parent` out)",
                ));
            };
            above = p.parent;
        }
        Err(ctx.invalid(
            "parent",
            entity.parent.map_or(0, |p| p.0),
            format!("the chain of parents above it is deeper than {MAX_HIERARCHY_DEPTH} or loops"),
        ))
    }

    /// The objective with this id.
    pub fn objective(&self, id: &str) -> Option<&Objective> {
        self.objectives.iter().find(|o| o.id == id)
    }

    /// The trigger with this id.
    pub fn trigger(&self, id: &str) -> Option<&Trigger> {
        self.triggers.iter().find(|t| t.id == id)
    }

    /// The timer with this id.
    pub fn timer(&self, id: &str) -> Option<&Timer> {
        self.timers.iter().find(|t| t.id == id)
    }

    /// How side `a` stands to side `b`, the same either way ([`Sides::relation`]): a side is
    /// its own friend, a pair the `sides` section names as it says, any other two as its
    /// default (`enemy` unless the world says otherwise). Two characters are enemies when
    /// their sides stand as [`Relation::Enemy`]; a character without a side
    /// ([`Entity::side`]) has no relation to anyone.
    pub fn relation(&self, a: &str, b: &str) -> Relation {
        self.sides.relation(a, b)
    }

    /// The sides the world has, by name: every side one of its entities is on
    /// ([`Entity::side`]), and every side its `sides` section names. A walk over the entities,
    /// for a command that names a side, not for a tick.
    pub fn side_names(&self) -> BTreeSet<String> {
        let mut sides = self.sides.sides();
        sides.extend(
            self.entities
                .values()
                .filter_map(Entity::side)
                .map(str::to_owned),
        );
        sides
    }

    /// The document as pretty-printed JSON in the `.gamecraft` format: fields in a fixed
    /// order, entities sorted by id, numbers written so they read back bit for bit.
    ///
    /// The world is validated first, so only a valid document is ever written.
    pub fn to_json(&self) -> Result<String, WorldError> {
        self.validate()?;
        self.to_json_unchecked()
    }

    /// [`World::to_json`] without validating first: the same text. For a caller that
    /// validated this world just before, or a copy of it that differs in nothing a
    /// validation looks at (a simulation zeroes the positions of the characters of a world
    /// it validated, to hash it): a validation of a large world costs as much as writing
    /// it. An invalid world gives whatever its fields serialise to, or an error of the
    /// prefabs; a host writes a file with [`World::to_json`], never with this.
    pub fn to_json_unchecked(&self) -> Result<String, WorldError> {
        let (lookup, plan) = self.instances()?;
        self.write(
            &|id| self.entities.get(id).map(Cow::Borrowed),
            &lookup,
            &plan,
        )
    }

    /// The document's text with every entity written on its own, by the one writer of the
    /// format (what [`World::to_json_unchecked`] gives). `view` is how an entity is read:
    /// the world's own, or the same seen another way (a simulation hashes its characters at
    /// rest, wherever they stand); `lookup` and `plan` are from [`World::instances`].
    pub(crate) fn write(
        &self,
        view: Seen<'_, '_>,
        lookup: &Lookup<'_>,
        plan: &Written,
    ) -> Result<String, WorldError> {
        self.write_as(view, lookup, plan, false)
    }

    /// [`World::write`] with the environment written without the wetness of the ground when
    /// `without_wetness` (the text a simulation's static hash is taken of:
    /// [`Text::of_without_wetness`](crate::Text::of_without_wetness)).
    pub(crate) fn write_as(
        &self,
        view: Seen<'_, '_>,
        lookup: &Lookup<'_>,
        plan: &Written,
        without_wetness: bool,
    ) -> Result<String, WorldError> {
        let mut entities =
            Vec::with_capacity(self.entities.len().saturating_sub(plan.absorbed.len()));
        for e in self.entities.values() {
            if plan.absorbed.contains(&e.id) {
                continue;
            }
            let seen = view(e.id).unwrap_or(Cow::Borrowed(e));
            entities.push(self.entity_file(lookup, plan, view, &seen));
        }
        self.to_text(entities, plan.derived, without_wetness, Part::Whole)
    }

    /// What the document's text says before its entities but for the prefabs, with no
    /// entity and nothing of what follows them: the text up to the `[` of the `entities`
    /// array is the head of the document's text ([`Text`](crate::Text)) with the prefabs
    /// left out. `derived`: whether any instance has children from its prefab (the file then
    /// says so). `without_wetness`: as [`World::write_as`].
    pub(crate) fn frame_head_as(
        &self,
        derived: bool,
        without_wetness: bool,
    ) -> Result<String, WorldError> {
        self.to_text(Vec::new(), derived, without_wetness, Part::Head)
    }

    /// What the document's text says of the prefabs, in a document with nothing else: the
    /// lines of its `prefabs` field are the ones the whole document writes.
    pub(crate) fn frame_prefabs(&self) -> Result<String, WorldError> {
        self.to_text(Vec::new(), false, false, Part::Prefabs)
    }

    /// What the document's text says after its entities, with none of them and nothing of
    /// what precedes them: the text from the `]` of the `entities` array is the tail of the
    /// document's text ([`Text`](crate::Text)). The prefabs, the terrain and the environment
    /// are before the entities, so this costs none of them.
    pub(crate) fn frame_tail(&self) -> Result<String, WorldError> {
        self.to_text(Vec::new(), false, false, Part::Tail)
    }

    /// Whether everything the head of the document's text is written from but the prefabs
    /// ([`World::frame_head_as`]) is as in `before`. Asked the other way round, so that it
    /// never says yes wrongly: this world with the entities, what a host measured, the
    /// prefabs and every field written after the entities taken from `before` is `before`.
    /// A field this does not know to be written elsewhere counts as written there.
    pub(crate) fn same_head(&self, before: &World) -> bool {
        let as_before = World {
            entities: before.entities.clone(),
            measured: before.measured.clone(),
            prefabs: before.prefabs.clone(),
            vars: before.vars.clone(),
            objectives: before.objectives.clone(),
            triggers: before.triggers.clone(),
            scripts: before.scripts.clone(),
            timers: before.timers.clone(),
            materials: before.materials.clone(),
            surfaces: before.surfaces.clone(),
            soils: before.soils.clone(),
            soil: before.soil.clone(),
            deformation: before.deformation.clone(),
            runoff: before.runoff.clone(),
            sheets: before.sheets.clone(),
            sides: before.sides.clone(),
            sound: before.sound.clone(),
            network: before.network.clone(),
            audio_environment: before.audio_environment.clone(),
            audio: before.audio.clone(),
            physics: before.physics.clone(),
            ..self.clone()
        };
        as_before == *before
    }

    /// The document as `entities` are written, in the `.gamecraft` format, with the
    /// environment without the wetness of the ground when `without_wetness`: all of it, or
    /// with the fields of one side of the entities left as an empty document has them
    /// ([`Part`]). Every field is written on its own, so what a part writes of its side is
    /// what the whole document writes there.
    fn to_text(
        &self,
        entities: Vec<EntityFile>,
        derived: bool,
        without_wetness: bool,
        part: Part,
    ) -> Result<String, WorldError> {
        let head = matches!(part, Part::Whole | Part::Head);
        let prefabs = matches!(part, Part::Whole | Part::Prefabs);
        let tail = matches!(part, Part::Whole | Part::Tail);
        let file = Document {
            gamecraft: FORMAT_VERSION,
            name: if head {
                self.name.clone()
            } else {
                String::new()
            },
            seed: if head { self.seed } else { 0 },
            terrain: self.terrain.clone().filter(|_| head),
            environment: if !head {
                Environment::default()
            } else if without_wetness {
                Environment {
                    wetness: None,
                    ..self.environment.clone()
                }
            } else {
                self.environment.clone()
            },
            view: if head {
                self.view.clone()
            } else {
                View::default()
            },
            prefabs: if prefabs {
                self.prefabs.to_vec()
            } else {
                Vec::new()
            },
            // Written beside the prefabs too: it is the line that ends them in the text.
            next_entity_id: (head || prefabs).then_some(self.next_entity_id),
            derived_children: derived && head,
            entities,
            vars: if tail {
                self.vars.clone()
            } else {
                BTreeMap::new()
            },
            objectives: if tail {
                self.objectives.clone()
            } else {
                Vec::new()
            },
            triggers: if tail {
                self.triggers.to_vec()
            } else {
                Vec::new()
            },
            scripts: if tail {
                self.scripts.to_vec()
            } else {
                Vec::new()
            },
            timers: if tail {
                self.timers.clone()
            } else {
                Vec::new()
            },
            materials: if tail {
                self.materials.clone()
            } else {
                BTreeMap::new()
            },
            surfaces: if tail {
                self.surfaces.clone()
            } else {
                BTreeMap::new()
            },
            soils: if tail {
                self.soils.clone()
            } else {
                BTreeMap::new()
            },
            soil: self.soil.clone().filter(|_| tail),
            deformation: self.deformation.clone().filter(|_| tail),
            runoff: self.runoff.clone().filter(|_| tail),
            sheets: if tail {
                self.sheets.clone()
            } else {
                BTreeMap::new()
            },
            sides: if tail {
                self.sides.clone()
            } else {
                Sides::default()
            },
            sound: self.sound.clone().filter(|_| tail),
            network: self.network.clone().filter(|_| tail),
            audio_environment: self.audio_environment.clone().filter(|_| tail),
            // An entry with nothing in it is not written, as one with lists left empty.
            audio: self.audio.clone().filter(|a| tail && !a.is_empty()),
            physics: self.physics.clone().filter(|_| tail),
        };
        serde_json::to_string_pretty(&file).map_err(|e| WorldError::Serialize {
            message: e.to_string(),
        })
    }

    /// `e` (as `view` sees it) as the file holds it, with what differs in the children of
    /// its instance written on it (`instance.rs`).
    pub(crate) fn entity_file(
        &self,
        lookup: &Lookup<'_>,
        written: &Written,
        view: Seen<'_, '_>,
        e: &Entity,
    ) -> EntityFile {
        let mut file = EntityFile::of(e, lookup.of(e));
        let (children, child_edits) = written.of_instance(lookup, view, e, 1);
        file.children = children;
        file.child_edits = child_edits;
        file
    }

    /// The plan of the document's instances: which entities are written inside their
    /// instance and what each instance says of its children (`instance.rs`).
    pub(crate) fn instances(&self) -> Result<(Lookup<'_>, Written), WorldError> {
        let lookup = Lookup::new(&self.prefabs)?;
        let written = Written::plan(&lookup, &self.entities);
        Ok((lookup, written))
    }

    /// Reads a `.gamecraft` document: parses it, checks the format version first, then
    /// rejects unknown fields, duplicate entity ids and ids at or above `next_entity_id`, and
    /// validates the result. Every problem is an error that says which; no input makes it
    /// panic (nesting deeper than serde_json's recursion limit is an error too).
    ///
    /// The version is read before anything else ([`DOCUMENT_FORMAT`]), so a document of
    /// another version is reported as such, never as a list of unknown keys. A document
    /// without its `gamecraft` key is version 1. One of an older version is brought up by the
    /// format's steps, on read; one of a newer version is refused whole, naming both versions
    /// and this engine's. A document of the current version is read in one pass.
    ///
    /// Optional fields take their defaults; without `next_entity_id` the next id is one more
    /// than the highest entity id.
    pub fn from_json(text: &str) -> Result<World, WorldError> {
        World::from_json_with(text, FromPacks::default())
    }

    /// [`World::from_json`] with what the project's packs give handed over first:
    /// [`World::from_document_with`].
    pub fn from_json_with(text: &str, packs: FromPacks<'_>) -> Result<World, WorldError> {
        let probe: VersionProbe = serde_json::from_str(text)?;
        let Read::Older(from) = DOCUMENT_FORMAT.check(probe.gamecraft.as_ref())? else {
            return World::from_document_with(serde_json::from_str(text)?, packs);
        };
        let serde_json::Value::Object(mut doc) = serde_json::from_str(text)? else {
            return Err(not_an_object());
        };
        DOCUMENT_FORMAT.migrate(&mut doc, from)?;
        World::from_document_with(
            serde_json::from_value(serde_json::Value::Object(doc))?,
            packs,
        )
    }

    /// [`World::from_json`] of a document that is already parsed as JSON (`serde_json::Value`):
    /// the same checks and the same errors, without a line and column. For a host that
    /// assembles a document from many files and need not write it as text to read it: a
    /// large world costs one conversion less. When its entities are typed already,
    /// [`World::from_document`] costs no JSON value per entity either: the other fields are
    /// read with this, and the entities put in.
    pub fn from_value(value: serde_json::Value) -> Result<World, WorldError> {
        World::from_value_with(value, FromPacks::default())
    }

    /// [`World::from_value`] with what the project's packs give handed over first:
    /// [`World::from_document_with`].
    pub fn from_value_with(
        value: serde_json::Value,
        packs: FromPacks<'_>,
    ) -> Result<World, WorldError> {
        let Read::Older(from) = DOCUMENT_FORMAT.check(value.get("gamecraft"))? else {
            return World::from_document_with(serde_json::from_value(value)?, packs);
        };
        let serde_json::Value::Object(mut doc) = value else {
            return Err(not_an_object());
        };
        DOCUMENT_FORMAT.migrate(&mut doc, from)?;
        World::from_document_with(
            serde_json::from_value(serde_json::Value::Object(doc))?,
            packs,
        )
    }

    /// The world of a document: its entities placed (the children of a prefab's instances
    /// derived), checked against its prefabs and validated, with every rule of
    /// [`World::from_json`] and the same errors. For a host that assembles a document from
    /// many files and has its entities typed: [`EntityFile`] for each, and the other fields
    /// read once from the small JSON they come from ([`World::from_value`] of a document
    /// without its entities, then the entities put in).
    pub fn from_document(document: Document) -> Result<World, WorldError> {
        Self::from_document_with(document, FromPacks::default())
    }

    /// [`Self::from_document`] with what the project's packs give handed over first: an effect
    /// that names a pack's preset and a surface that names a pack's material are valid here,
    /// as they are in a session that was handed them, and a name that no pack gives is
    /// refused as it is without them.
    pub fn from_document_with(
        document: Document,
        packs: FromPacks<'_>,
    ) -> Result<World, WorldError> {
        // A document handed over typed is of the version this engine reads: the steps that
        // bring an older one up run on the text ([`World::from_json`]), and a newer one is
        // refused by the format's own sentence.
        match DOCUMENT_FORMAT.check(Some(&serde_json::json!(document.gamecraft)))? {
            Read::Current => {}
            Read::Older(from) => {
                return Err(WorldError::Version {
                    message: format!(
                        "gamecraft (the format version of the world document) is {from}, an older \
                         version, whose steps run on the text: read the document with \
                         `World::from_json` or `World::from_value`, not typed"
                    ),
                });
            }
        }
        if document.entities.len() > MAX_ENTITIES {
            return Err(WorldError::TooManyEntities {
                count: document.entities.len(),
                max: MAX_ENTITIES,
            });
        }
        let lookup = Lookup::new(&document.prefabs)?;
        // The entities go straight into the world's own map, by id: no other order of them
        // is kept and none is sorted afterwards.
        let mut entities = EntityMap::default();
        let mut pending = Vec::new();
        for mut entity in document.entities {
            let (children, edits) = (entity.children.take(), entity.child_edits.take());
            if !document.derived_children && (children.is_some() || edits.is_some()) {
                return Err(Ctx::entity(entity.id).invalid(
                    if children.is_some() {
                        "children"
                    } else {
                        "child_edits"
                    },
                    "given",
                    "an instance's `children` and `child_edits` are read only from a file \
                     with `\"derived_children\": true`; add it, or write the children in full",
                ));
            }
            let entity = entity.into_entity(&document.prefabs)?;
            let id = entity.id;
            if entity.prefab.is_some() {
                pending.push(Pending {
                    id,
                    children,
                    edits: edits.unwrap_or_default(),
                });
            }
            if entities.insert(id, entity) {
                return Err(WorldError::DuplicateEntityId { id });
            }
        }
        if document.derived_children {
            place_derived(&lookup, &mut entities, pending)?;
        } else {
            mark_written(&lookup, &mut entities);
        }
        let next_entity_id = match document.next_entity_id {
            Some(next) => next,
            None => {
                let highest = entities.last_key().map_or(0, |id| id.0);
                EntityId(highest.checked_add(1).ok_or(WorldError::IdsExhausted)?)
            }
        };
        let world = World {
            name: document.name,
            seed: document.seed,
            terrain: document.terrain,
            environment: document.environment,
            view: document.view.clone(),
            vars: document.vars,
            objectives: document.objectives,
            timers: document.timers,
            triggers: document.triggers.into(),
            scripts: document.scripts.into(),
            prefabs: document.prefabs.into(),
            materials: document.materials,
            surfaces: document.surfaces,
            soils: document.soils,
            soil: document.soil,
            deformation: document.deformation,
            runoff: document.runoff,
            sheets: document.sheets,
            sides: document.sides,
            sound: document.sound,
            network: document.network,
            audio_environment: document.audio_environment,
            audio: document.audio,
            physics: document.physics,
            entities,
            next_entity_id,
            measured: Measured::default(),
            copies: Copies,
        };
        let mut world = world;
        world.set_effect_presets(packs.presets.to_vec());
        world.set_material_catalog(packs.materials.cloned().unwrap_or_default());
        world.validate()?;
        Ok(world)
    }
}

/// What the packs of a project give that a document may name and that is not in it: handed to
/// the world before it is checked ([`World::from_document_with`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct FromPacks<'a> {
    /// The effect presets ([`World::set_effect_presets`]).
    pub presets: &'a [crate::effect::EffectPreset],
    /// The materials ([`World::set_material_catalog`]).
    pub materials: Option<&'a BTreeMap<String, Material>>,
}

/// An entity as a candidate in an error: `id "name"`.
fn describe(e: &Entity) -> String {
    format!("{} \"{}\"", e.id, e.name)
}

/// A count of the physics a world may hold ([`World::check_physics_counts`]): what an
/// entity has to be in it, the limit, and how a refusal names it.
struct Counted {
    /// Whether the entity has the component.
    has: fn(&Entity) -> bool,
    /// The limit ([`crate::limits`]).
    max: usize,
    /// What a whole validation calls the count.
    field: &'static str,
    /// The component, as a change's refusal names it on the entity that tipped the count.
    component: &'static str,
    /// What the count is of.
    named: &'static str,
}

/// The bodies, the joints, the tools, the vehicles and the tile maps of a world.
const COUNTED: [Counted; 5] = [
    Counted {
        has: |entity| entity.body().is_some(),
        max: MAX_RIGID_BODIES,
        field: "bodies",
        component: "body",
        named: "rigid bodies",
    },
    Counted {
        has: |entity| entity.joint().is_some(),
        max: MAX_PHYSICS_JOINTS,
        field: "joints",
        component: "joint",
        named: "joints",
    },
    Counted {
        has: |entity| entity.tool().is_some(),
        max: MAX_TOOLS,
        field: "tools",
        component: "tool",
        named: "tools",
    },
    Counted {
        has: |entity| entity.vehicle().is_some(),
        max: MAX_VEHICLES,
        field: "vehicles",
        component: "vehicle",
        named: "vehicles",
    },
    Counted {
        has: |entity| entity.tile_map().is_some(),
        max: TILEMAPS_MAX,
        field: "tilemaps",
        component: "tilemap",
        named: "tile maps",
    },
];

/// Whether the ticks of a simulation move an entity by themselves: it has a `body` or a
/// `character` component. What may stand below such an entity is [`World::check_child`]'s.
fn is_mover(entity: &Entity) -> bool {
    entity.body().is_some() || entity.character().is_some()
}

/// What of `entity` is a collider in the simulation: a `shape` that is solid, or a `model`
/// that is (its boxes, its hulls); `None` when nothing is.
fn holds_collider(entity: &Entity) -> Option<&'static str> {
    if entity.shape().is_some_and(|shape| shape.solid) {
        return Some("shape");
    }
    entity
        .model()
        .is_some_and(|model| model.solid)
        .then_some("model")
}

/// The error for `child`, which stands below the mover `above`: a rigid body when `body`,
/// else a character, `levels` up from the child. `collider` is the part of the child that is
/// one ([`holds_collider`]); `None` with a child that is a character below a rigid body. Said
/// of the mover (`of_mover`: the error is its `components`, for a change or a prefab that made
/// it a mover above this child) or of the child (its `parent`).
fn below_mover(
    child: &Entity,
    above: EntityId,
    body: bool,
    levels: usize,
    collider: Option<&'static str>,
    of_mover: bool,
) -> WorldError {
    let mover = if body { "a rigid body" } else { "a character" };
    let component = if body { "body" } else { "character" };
    let up = if levels == 1 {
        String::new()
    } else {
        format!(", {levels} levels up")
    };
    let (what, fix) = match collider {
        Some(part) => (
            format!(
                "below {mover} a child holds no collider: its `{part}` would be one where \
                 entity {above} is moved, and shove it"
            ),
            format!(
                "take `solid` off entity {}'s `{part}`, or the `parent` off it, or leave the \
                 `{component}` off entity {above}",
                child.id
            ),
        ),
        None => (
            format!(
                "below a rigid body a child is no character: its capsule would stand inside \
                 entity {above} and shove it; a character rides in a seat (vehicle.enter), or \
                 stands on the body, whose tick carries it"
            ),
            format!(
                "take the `character` off entity {}, or the `parent` off it, or leave the \
                 `{component}` off entity {above}",
                child.id
            ),
        ),
    };
    if of_mover {
        return Ctx::entity(above).invalid(
            "components",
            format!("{{\"type\": \"{component}\"}}"),
            format!(
                "an entity with a `{component}` may have children, which ride with it while \
                 the world plays, but not this one (entity {} is below it{up}): {what}; {fix}",
                child.id
            ),
        );
    }
    Ctx::entity(child.id).invalid(
        "parent",
        child
            .parent
            .map_or_else(|| "null".to_owned(), |p| p.to_string()),
        format!("{what}{up}; {fix}"),
    )
}

/// How many levels up the root `root` is above `entity` among `placed` (the entities a prefab
/// places, none in the world yet): `None` when it is not below it, or not within
/// [`MAX_HIERARCHY_DEPTH`].
fn levels_below(placed: &[Entity], entity: &Entity, root: EntityId) -> Option<usize> {
    let mut levels = 1;
    let mut above = entity.parent?;
    while levels <= MAX_HIERARCHY_DEPTH {
        if above == root {
            return Some(levels);
        }
        let parent = placed.iter().find(|e| e.id == above)?;
        levels += 1;
        above = parent.parent?;
    }
    None
}

/// Two lists of ids in id order, each without a double, as one list in id order without
/// doubles.
fn merged(mut a: Vec<EntityId>, mut b: Vec<EntityId>) -> Vec<EntityId> {
    if a.is_empty() {
        return std::mem::take(&mut b);
    }
    if b.is_empty() {
        return std::mem::take(&mut a);
    }
    let mut out = Vec::with_capacity(a.len().saturating_add(b.len()));
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (x, y) = match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) => (*x, *y),
            _ => break,
        };
        match x.cmp(&y) {
            Ordering::Less => {
                out.push(x);
                i += 1;
            }
            Ordering::Greater => {
                out.push(y);
                j += 1;
            }
            Ordering::Equal => {
                out.push(x);
                i += 1;
                j += 1;
            }
        }
    }
    out.extend(a.get(i..).into_iter().flatten());
    out.extend(b.get(j..).into_iter().flatten());
    out
}
