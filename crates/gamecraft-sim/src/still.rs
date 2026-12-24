//! What the static hash is taken of, kept from one take-over of the world to the next.
//!
//! The static hash (what [`Sim::state_hash`](crate::Sim::state_hash) writes after the tick) is
//! the hash of the running world's text with every character and every rigid body at the
//! origin (a body's pose is hashed from the physics' own state), every model
//! without its distances of detail and every road without its material and wear, and the
//! environment without the wetness of the ground (hashed apart, each tick, only while the
//! ground is not as wet as it rains: [`crate::wetness`]), then of the bounds and the parts
//! of the assets that collide. A [`Still`] holds that text in pieces
//! ([`gamecraft_world::Text`]) and which
//! entities use which colliding asset, so that a World command on a running world costs what
//! it changed ([`Sim::replace_world`](crate::Sim::replace_world)): the pieces of the entities
//! the change touched are written again and the rest is kept. The hash is what making all of
//! it again gives, to the bit: no pinned hash moves.
//!
//! What stays is the hash itself: it is taken of the whole text, in one pass over its bytes
//! (FNV-1a, one after the other), so a change to one entity still reads the text of all of
//! them.

use std::borrow::Cow;
use std::collections::BTreeMap;

use gamecraft_math::StateHasher;
use gamecraft_world::{Component, Decompose, Entity, EntityId, Model, ModelCollider, Text, World};

use crate::SimError;

/// Marks the bounds of the model assets in the static hash.
const HASH_MARK_MODELS: u64 = 0x30DE_130D_E130_DE13;
/// Marks the collision parts of the model assets that collide as their own geometry.
const HASH_MARK_PARTS: u64 = 0x9A47_09A4_709A_4709;
/// Marks what the collision parts of the assets are made of in the static hash.
const HASH_MARK_PART_MATERIALS: u64 = 0x4DA7_4DA7_4DA7_4DA7;
/// Marks the convex hulls of the assets that collide as their hulls in the static hash.
const HASH_MARK_HULLS: u64 = 0x20CC_0BCC_20CC_0BCC;
/// Marks the collider defaults the assets' files declare, for the models that follow them,
/// in the static hash.
const HASH_MARK_DEFAULTS: u64 = 0xDEFA_0175_DEFA_0175;
/// Marks the triangles of the assets that collide as the triangles of their meshes in the
/// static hash.
const HASH_MARK_TRIANGLES: u64 = 0x711A_091E_711A_091E;
/// Marks the convex parts of the assets that collide as the parts of their meshes in the
/// static hash.
const HASH_MARK_DECOMPOSED: u64 = 0xDEC0_40ED_DEC0_40ED;

/// The entity as the static hash sees it: a character at the origin (wherever it stands: its
/// position is hashed per tick), a rigid body at the origin and unturned (its pose is hashed
/// from the physics' own state), a door likewise (where its panel is on its swing is hashed
/// apart), a model without the distances at which it changes level of
/// detail and stops being drawn, and a road without its material and wear (what only changes
/// a picture).
fn at_rest(e: &Entity) -> Cow<'_, Entity> {
    let character = e.character().is_some();
    // A door's pose is written every tick it swings; where its panel is on the way is hashed
    // apart ([`crate::doors`]), and the closed pose with it.
    let rigid = e.body().is_some() || e.door().is_some();
    let far = e
        .model()
        .is_some_and(|m| m.lod_distances_m.is_some() || m.draw_distance_m.is_some());
    let textured = e
        .road()
        .is_some_and(|r| r.material.is_some() || r.wear.is_some());
    if !character && !rigid && !far && !textured {
        return Cow::Borrowed(e);
    }
    let mut still = e.clone();
    if character {
        still.position = [0.0; 3];
        still.rotation_y_deg = 0.0;
    }
    if rigid {
        still.position = [0.0; 3];
        still.rotation_y_deg = 0.0;
        still.pitch_deg = 0.0;
        still.roll_deg = 0.0;
    }
    if far && let Some(model) = e.model().cloned() {
        still.set_component(Component::Model(Model {
            lod_distances_m: None,
            draw_distance_m: None,
            ..model
        }));
    }
    if textured && let Some(road) = still.road_mut() {
        road.material = None;
        road.wear = None;
    }
    Cow::Owned(still)
}

/// The collider `e`'s model takes in `world`: its own, or for `auto` the default its
/// asset's file declares ([`World::model_collider`]).
fn collider_of<'a>(world: &'a World, e: &'a Entity) -> Option<&'a ModelCollider> {
    world.model_collider(e)
}

/// Enters what the model of `e` makes the hash read: the asset it collides by the bounds of
/// (counted per asset), the entity when it collides as its own geometry, the entity when it
/// collides as the hulls of its asset (with the mesh its collider names, if any), as the
/// triangles of its asset, as the convex parts of its asset (with the settings its collider
/// names), and the entity whose collider follows its asset's file.
#[allow(clippy::too_many_arguments)]
fn enter(
    world: &World,
    used: &mut BTreeMap<String, usize>,
    meshed: &mut Vec<(EntityId, String)>,
    hulled: &mut Vec<(EntityId, String, Option<String>)>,
    decomposed: &mut Vec<(EntityId, String, Decompose)>,
    auto: &mut Vec<(EntityId, String)>,
    triangled: &mut Vec<(EntityId, String)>,
    e: &Entity,
) {
    let Some(model) = e.model() else {
        return;
    };
    let collider = collider_of(world, e);
    if collider.is_some_and(|c| c.collides()) {
        let count = used.entry(model.asset.clone()).or_default();
        *count = count.saturating_add(1);
    }
    if collider == Some(&ModelCollider::Mesh) {
        let at = meshed.partition_point(|(id, _)| *id < e.id);
        if meshed.get(at).is_none_or(|(id, _)| *id != e.id) {
            meshed.insert(at, (e.id, model.asset.clone()));
        }
    }
    if let Some(ModelCollider::Convex { from }) = collider {
        let at = hulled.partition_point(|(id, _, _)| *id < e.id);
        if hulled.get(at).is_none_or(|(id, _, _)| *id != e.id) {
            hulled.insert(at, (e.id, model.asset.clone(), from.clone()));
        }
    }
    if let Some(ModelCollider::Decomposed(settings)) = collider {
        let at = decomposed.partition_point(|(id, _, _)| *id < e.id);
        if decomposed.get(at).is_none_or(|(id, _, _)| *id != e.id) {
            decomposed.insert(at, (e.id, model.asset.clone(), *settings));
        }
    }
    if collider == Some(&ModelCollider::Trimesh) {
        let at = triangled.partition_point(|(id, _)| *id < e.id);
        if triangled.get(at).is_none_or(|(id, _)| *id != e.id) {
            triangled.insert(at, (e.id, model.asset.clone()));
        }
    }
    if model.collider == ModelCollider::Auto {
        let at = auto.partition_point(|(id, _)| *id < e.id);
        if auto.get(at).is_none_or(|(id, _)| *id != e.id) {
            auto.insert(at, (e.id, model.asset.clone()));
        }
    }
}

/// Takes back what [`enter`] entered for `e` (as it was in `world`).
#[allow(clippy::too_many_arguments)]
fn leave(
    world: &World,
    used: &mut BTreeMap<String, usize>,
    meshed: &mut Vec<(EntityId, String)>,
    hulled: &mut Vec<(EntityId, String, Option<String>)>,
    decomposed: &mut Vec<(EntityId, String, Decompose)>,
    auto: &mut Vec<(EntityId, String)>,
    triangled: &mut Vec<(EntityId, String)>,
    e: &Entity,
) {
    let Some(model) = e.model() else {
        return;
    };
    let collider = collider_of(world, e);
    if collider.is_some_and(|c| c.collides())
        && let Some(count) = used.get_mut(&model.asset)
    {
        *count = count.saturating_sub(1);
        if *count == 0 {
            used.remove(&model.asset);
        }
    }
    let at = meshed.partition_point(|(id, _)| *id < e.id);
    if meshed.get(at).is_some_and(|(id, _)| *id == e.id) {
        meshed.remove(at);
    }
    let at = hulled.partition_point(|(id, _, _)| *id < e.id);
    if hulled.get(at).is_some_and(|(id, _, _)| *id == e.id) {
        hulled.remove(at);
    }
    let at = auto.partition_point(|(id, _)| *id < e.id);
    if auto.get(at).is_some_and(|(id, _)| *id == e.id) {
        auto.remove(at);
    }
    let at = triangled.partition_point(|(id, _)| *id < e.id);
    if triangled.get(at).is_some_and(|(id, _)| *id == e.id) {
        triangled.remove(at);
    }
    let at = decomposed.partition_point(|(id, _, _)| *id < e.id);
    if decomposed.get(at).is_some_and(|(id, _, _)| *id == e.id) {
        decomposed.remove(at);
    }
}

thread_local! {
    /// Bytes the static hash read on this thread ([`static_bytes_hashed`]).
    static BYTES_HASHED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many bytes of the running world's text the static hash was taken of on this thread
/// since it started: the whole text every time the hash is taken again. A measure for tests
/// that assert a take-over costs what changed (AGENTS.md rule 18); it is not part of any
/// state.
pub fn static_bytes_hashed() -> u64 {
    BYTES_HASHED.with(std::cell::Cell::get)
}

/// What the static hash is taken of: the running world's text in pieces, with its characters
/// at rest, and the assets that collide. All of it is as the world `made_for` is, the one it
/// was last made or brought up to date for: a later world is compared with that one, not
/// with the one the simulation runs in between (the ticks change health, not only where the
/// characters stand, and the session's commands start from the running world).
#[derive(Clone, Debug)]
pub(crate) struct Still {
    text: Text,
    /// The world the text and the assets are as.
    made_for: World,
    /// The assets that entities collide by the bounds of, and how many entities use each.
    used: BTreeMap<String, usize>,
    /// The entities whose model collides as its own geometry, with the asset of each, in id
    /// order: one entry per entity, as several entities on one asset are several entries.
    meshed: Vec<(EntityId, String)>,
    /// The entities whose model collides as the hulls of its asset, with the asset of each
    /// and the mesh the collider names (all of them when `None`), in id order.
    hulled: Vec<(EntityId, String, Option<String>)>,
    /// The entities whose model collides as the convex parts of its asset, with the asset of
    /// each and the settings its collider names, in id order.
    decomposed: Vec<(EntityId, String, Decompose)>,
    /// The entities whose model says `auto`, with the asset of each, in id order: what the
    /// file of that asset declares as its collider moves them.
    auto: Vec<(EntityId, String)>,
    /// The entities whose model collides as the triangles of its asset, with the asset of
    /// each, in id order: what the host handed over as its meshes moves them.
    triangled: Vec<(EntityId, String)>,
    /// The hash of it all, taken again whenever the text or the assets change.
    hash: u64,
}

impl Still {
    /// Everything of `world`, made again: the text written whole, the assets counted.
    pub(crate) fn of(world: &World) -> Result<Still, SimError> {
        let text = Text::of_without_wetness(world, &at_rest)
            .map_err(|e| SimError::World(e.to_string()))?;
        let mut used = BTreeMap::new();
        let mut meshed = Vec::new();
        let mut hulled = Vec::new();
        let mut decomposed = Vec::new();
        let mut auto = Vec::new();
        let mut triangled = Vec::new();
        for entity in world.entities() {
            enter(
                world,
                &mut used,
                &mut meshed,
                &mut hulled,
                &mut decomposed,
                &mut auto,
                &mut triangled,
                entity,
            );
        }
        let mut still = Still {
            text,
            made_for: world.clone(),
            used,
            meshed,
            hulled,
            decomposed,
            auto,
            triangled,
            hash: 0,
        };
        still.hash = still.hashed(world);
        Ok(still)
    }

    /// Brings it from the world it is as to `world`: the change between the two is listed
    /// ([`World::changes_since`]) or everything is made again. The same as [`Still::of`]
    /// gives for `world`.
    pub(crate) fn update(&mut self, world: &World) -> Result<(), SimError> {
        let Some(changes) = world.changes_since(&self.made_for) else {
            *self = Still::of(world)?;
            return Ok(());
        };
        // A text that could not follow (what the writer of the format gave is not what its
        // pieces expect) is made again: never an error of the take-over, and never a text
        // that is half changed.
        if self
            .text
            .update(&self.made_for, world, &changes, &at_rest)
            .is_err()
        {
            *self = Still::of(world)?;
            return Ok(());
        }
        for id in changes.touched() {
            // Out as it was, in as it is.
            if let Some(old) = self.made_for.entity(id) {
                leave(
                    &self.made_for,
                    &mut self.used,
                    &mut self.meshed,
                    &mut self.hulled,
                    &mut self.decomposed,
                    &mut self.auto,
                    &mut self.triangled,
                    old,
                );
            }
            if let Some(now) = world.entity(id) {
                enter(
                    world,
                    &mut self.used,
                    &mut self.meshed,
                    &mut self.hulled,
                    &mut self.decomposed,
                    &mut self.auto,
                    &mut self.triangled,
                    now,
                );
            }
        }
        self.made_for = world.clone();
        self.hash = self.hashed(world);
        Ok(())
    }

    /// The world the text and the assets are as: what the simulation derived last, at the
    /// take-over before.
    pub(crate) fn as_of(&self) -> &World {
        &self.made_for
    }

    /// How many pieces of the text the last making or update wrote.
    pub(crate) fn written(&self) -> usize {
        self.text.written()
    }

    /// The static hash ([`Sim::state_hash`](crate::Sim::state_hash)): of the text, then of
    /// the bounds of the assets that collide and of the parts of those that collide as their
    /// own geometry, of the hulls, of the triangles and of the convex parts, each written
    /// only when there are any, so a world without models hashes as before.
    pub(crate) fn hash(&self) -> u64 {
        self.hash
    }

    fn hashed(&self, world: &World) -> u64 {
        let mut hasher = StateHasher::new();
        // The text as one string: its length, then its bytes.
        hasher.write_u64(self.text.len() as u64);
        hasher.write_bytes(self.text.as_str().as_bytes());
        BYTES_HASHED.with(|bytes| bytes.set(bytes.get().saturating_add(self.text.len() as u64)));
        let bounded: Vec<(&str, &gamecraft_world::ModelBounds)> = self
            .used
            .keys()
            .filter_map(|asset| world.model_bounds(asset).map(|b| (asset.as_str(), b)))
            .collect();
        if !bounded.is_empty() {
            hasher.write_u64(HASH_MARK_MODELS);
            for (asset, bounds) in bounded {
                hasher.write_str(asset);
                for v in bounds.min.iter().chain(&bounds.max) {
                    hasher.write_f64(*v);
                }
            }
        }
        let meshed: Vec<(&str, &[gamecraft_world::ModelBox])> = self
            .meshed
            .iter()
            .filter_map(|(_, asset)| world.model_parts(asset).map(|p| (asset.as_str(), p)))
            .collect();
        if !meshed.is_empty() {
            hasher.write_u64(HASH_MARK_PARTS);
            for (asset, parts) in meshed {
                hasher.write_str(asset);
                for part in parts {
                    for v in part.center.iter().chain(&part.half) {
                        hasher.write_f64(*v);
                    }
                }
            }
        }
        // What those parts are made of: written only when a part names a material, so a world
        // whose models say none hashes as it did before materials.
        let made: Vec<(&str, &[Option<String>])> = self
            .meshed
            .iter()
            .filter_map(|(_, asset)| {
                world
                    .model_part_materials(asset)
                    .map(|m| (asset.as_str(), m))
            })
            .collect();
        if made.iter().any(|(_, m)| m.iter().any(Option::is_some)) {
            hasher.write_u64(HASH_MARK_PART_MATERIALS);
            for (asset, materials) in made {
                hasher.write_str(asset);
                for material in materials {
                    match material {
                        Some(name) => {
                            hasher.write_bool(true);
                            hasher.write_str(name);
                        }
                        None => hasher.write_bool(false),
                    }
                }
            }
        }
        // The hulls the `convex` colliders meet, and the defaults the `auto` models follow:
        // written only when an asset has any, so a world whose host handed none over hashes
        // as it did before.
        let hulls: Vec<(&str, Option<&str>, Vec<&gamecraft_world::ModelHull>)> = self
            .hulled
            .iter()
            .filter_map(|(_, asset, from)| {
                let hulls = world.model_hulls_of(asset, from.as_deref());
                (!hulls.is_empty()).then_some((asset.as_str(), from.as_deref(), hulls))
            })
            .collect();
        if !hulls.is_empty() {
            hasher.write_u64(HASH_MARK_HULLS);
            for (asset, from, used) in hulls {
                hasher.write_str(asset);
                match from {
                    Some(name) => {
                        hasher.write_bool(true);
                        hasher.write_str(name);
                    }
                    None => hasher.write_bool(false),
                }
                for hull in used {
                    if let Some(material) = &hull.material {
                        hasher.write_bool(true);
                        hasher.write_str(material);
                    } else {
                        hasher.write_bool(false);
                    }
                    for point in hull.hull.points() {
                        for v in point {
                            hasher.write_f64(*v);
                        }
                    }
                    for face in hull.hull.faces() {
                        for vertex in face {
                            hasher.write_u32(*vertex);
                        }
                    }
                }
            }
        }
        // The triangles the `trimesh` colliders meet: written only when the host handed
        // any over, so a world without them hashes as it did before.
        let triangled: Vec<(&str, &[gamecraft_world::ModelMesh])> = self
            .triangled
            .iter()
            .filter_map(|(_, asset)| {
                let meshes = world.model_meshes_of(asset);
                (!meshes.is_empty()).then_some((asset.as_str(), meshes))
            })
            .collect();
        if !triangled.is_empty() {
            hasher.write_u64(HASH_MARK_TRIANGLES);
            for (asset, meshes) in triangled {
                hasher.write_str(asset);
                for mesh in meshes {
                    match &mesh.material {
                        Some(name) => {
                            hasher.write_bool(true);
                            hasher.write_str(name);
                        }
                        None => hasher.write_bool(false),
                    }
                    for point in &mesh.mesh.positions {
                        for v in point {
                            hasher.write_f64(*v);
                        }
                    }
                    for index in &mesh.mesh.indices {
                        hasher.write_u32(*index);
                    }
                }
            }
        }
        // The convex parts the `decomposed` colliders meet, each made with the settings its
        // model names: written only when an asset has parts, so a world without them, or
        // one whose models wait for theirs (and collide as their boxes), hashes as before.
        let decomposed: Vec<(&str, (u32, u32), &[gamecraft_world::ModelHull])> = self
            .decomposed
            .iter()
            .filter_map(|(_, asset, settings)| {
                let made = world.model_decomposition(asset, *settings)?;
                (!made.parts.hulls.is_empty()).then_some((
                    asset.as_str(),
                    (made.resolution, made.max_parts),
                    made.parts.hulls.as_slice(),
                ))
            })
            .collect();
        if !decomposed.is_empty() {
            hasher.write_u64(HASH_MARK_DECOMPOSED);
            for (asset, (resolution, max_parts), parts) in decomposed {
                hasher.write_str(asset);
                hasher.write_u32(resolution);
                hasher.write_u32(max_parts);
                for part in parts {
                    if let Some(material) = &part.material {
                        hasher.write_bool(true);
                        hasher.write_str(material);
                    } else {
                        hasher.write_bool(false);
                    }
                    for point in part.hull.points() {
                        for v in point {
                            hasher.write_f64(*v);
                        }
                    }
                    for face in part.hull.faces() {
                        for vertex in face {
                            hasher.write_u32(*vertex);
                        }
                    }
                }
            }
        }
        let defaults: Vec<(&str, &str)> = self
            .auto
            .iter()
            .filter_map(|(_, asset)| {
                world
                    .model_default(asset)
                    .map(|collider| (asset.as_str(), collider.name()))
            })
            .collect();
        if !defaults.is_empty() {
            hasher.write_u64(HASH_MARK_DEFAULTS);
            for (asset, collider) in defaults {
                hasher.write_str(asset);
                hasher.write_str(collider);
                if let Some(ModelCollider::Convex { from }) = world.model_default(asset) {
                    match from {
                        Some(name) => {
                            hasher.write_bool(true);
                            hasher.write_str(name);
                        }
                        None => hasher.write_bool(false),
                    }
                }
            }
        }
        hasher.finish()
    }
}
