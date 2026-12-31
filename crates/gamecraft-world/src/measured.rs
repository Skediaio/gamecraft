//! What a host hands a world beside its document, kept apart from it: the measures of the
//! model assets (bounds, collision parts, hulls, triangles, convex parts, default colliders,
//! sockets, holds, nodes, clips) and the catalogs of the packs (ammunition, marking kinds,
//! effect presets). None of it is written to the file.
//!
//! It is large (the collision triangles of every model of every pack) and it changes only
//! when a host measures an asset anew, while a world is copied and compared all the time: a
//! command works on a copy, a window keeps the world it drew last, the simulation the world
//! its navigation was made for. [`Measured`] holds each kind as one piece ([`Kept`]) that a
//! world and its copies share: a copy of a world copies none of it, two worlds that share a
//! piece are told equal without reading it, and a world made apart takes the pieces of
//! another as they are (`World::share_measured`). A piece is never changed in place: a host
//! that measures an asset anew hands over a new piece, and the copies made before keep
//! theirs. The counters of this module say what the copies and the comparisons of a thread cost
//! ([`world_copies`], [`measured_bytes_written`], [`measured_bytes_compared`]): a measure for
//! tests that assert a frame or a tick costs what changed and not what the packs hold
//! (AGENTS.md rule 18). The counters never affect a world and are part of no state.

use crate::attachments::{Socket, Sockets};
use crate::decompose::ModelDecomposition;
use crate::effect::EffectPreset;
use crate::held::{HeldModel, HeldModels};
use crate::hull::ConvexHull;
use crate::model::{
    ModelClip, ModelClips, ModelCollider, ModelHull, ModelHulls, ModelMesh, ModelMeshes, NodePart,
    Nodes,
};
use crate::trimesh::TriMesh;
use crate::{Ammo, MarkingKind, Material, ModelBounds, ModelBox};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::Arc;

thread_local! {
    /// Copies of a world made on this thread.
    static WORLD_COPIES: Cell<u64> = const { Cell::new(0) };
    /// Bytes of what a host measured that were written into new pieces on this thread.
    static BYTES_WRITTEN: Cell<u64> = const { Cell::new(0) };
    /// Bytes of what a host measured that comparisons of worlds read on this thread.
    static BYTES_COMPARED: Cell<u64> = const { Cell::new(0) };
}

/// Adds `n` to a counter of this module.
fn add(counter: &'static std::thread::LocalKey<Cell<u64>>, n: u64) {
    counter.with(|c| c.set(c.get().saturating_add(n)));
}

/// A count of bytes as the counters keep it.
fn bytes(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// How many copies of a world were made on this thread since it started (`World::clone`).
pub fn world_copies() -> u64 {
    WORLD_COPIES.with(Cell::get)
}

/// How many bytes of what hosts measured (the kinds of [`Measure`]) were written into new
/// pieces on this thread since it started ([`Weigh`], an underestimate of what the allocator
/// handed out): by a hand-over of a host, which makes a piece of what it is handed, and by
/// every copy of a piece that is not the piece itself. A copy of a world writes none
/// (2026-12-23); until then it wrote every triangle of every model of its packs.
pub fn measured_bytes_written() -> u64 {
    BYTES_WRITTEN.with(Cell::get)
}

/// How many bytes of what hosts measured the comparisons of worlds read on this thread since
/// it started: the weight of each piece that two worlds did not share and so had to be read
/// to be told apart ([`Weigh`]).
pub fn measured_bytes_compared() -> u64 {
    BYTES_COMPARED.with(Cell::get)
}

/// A member of [`crate::World`] that counts the copies of worlds ([`world_copies`]): it
/// holds nothing and every one equals every other.
#[derive(Debug, Default)]
pub(crate) struct Copies;

impl Clone for Copies {
    fn clone(&self) -> Self {
        add(&WORLD_COPIES, 1);
        Copies
    }
}

impl PartialEq for Copies {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// How many bytes a value keeps on the heap: what a copy of it has to allocate and write
/// beyond the value itself. Counted from lengths, not asked of the allocator, so spare
/// capacity and the nodes of a map are left out.
pub trait Weigh {
    /// Whether no value of the type keeps anything on the heap worth counting.
    const FLAT: bool = false;

    /// The bytes on the heap.
    fn heap(&self) -> usize {
        0
    }
}

/// The types counted by their own size only.
macro_rules! flat {
    ($($t:ty),* $(,)?) => {
        $(impl Weigh for $t {
            const FLAT: bool = true;
        })*
    };
}

flat!(
    ModelBounds,
    ModelBox,
    ModelCollider,
    Socket,
    HeldModel,
    NodePart,
    Ammo,
    MarkingKind,
    EffectPreset,
    Material,
);

impl Weigh for String {
    fn heap(&self) -> usize {
        self.len()
    }
}

impl<T: Weigh> Weigh for Option<T> {
    const FLAT: bool = T::FLAT;

    fn heap(&self) -> usize {
        self.as_ref().map_or(0, Weigh::heap)
    }
}

impl<T: Weigh> Weigh for Vec<T> {
    fn heap(&self) -> usize {
        let own = self.len().saturating_mul(size_of::<T>());
        if T::FLAT {
            return own;
        }
        self.iter()
            .fold(own, |sum, item| sum.saturating_add(item.heap()))
    }
}

impl<V: Weigh> Weigh for BTreeMap<String, V> {
    fn heap(&self) -> usize {
        let entry = size_of::<String>().saturating_add(size_of::<V>());
        self.iter()
            .fold(self.len().saturating_mul(entry), |sum, (key, value)| {
                sum.saturating_add(key.len()).saturating_add(value.heap())
            })
    }
}

impl Weigh for ModelClip {
    fn heap(&self) -> usize {
        let fall = self.fall.as_ref().map_or(0, |fall| size_of_val(&**fall));
        self.name.heap().saturating_add(fall)
    }
}

impl Weigh for TriMesh {
    fn heap(&self) -> usize {
        size_of_val(self.positions.as_slice()).saturating_add(size_of_val(self.indices.as_slice()))
    }
}

impl Weigh for ConvexHull {
    fn heap(&self) -> usize {
        size_of_val(self.points()).saturating_add(size_of_val(self.faces()))
    }
}

impl Weigh for ModelMesh {
    fn heap(&self) -> usize {
        self.name
            .heap()
            .saturating_add(self.material.heap())
            .saturating_add(self.mesh.heap())
    }
}

impl Weigh for ModelHull {
    fn heap(&self) -> usize {
        self.name
            .heap()
            .saturating_add(self.material.heap())
            .saturating_add(self.hull.heap())
    }
}

impl Weigh for ModelMeshes {
    fn heap(&self) -> usize {
        self.meshes.heap().saturating_add(self.notes.heap())
    }
}

impl Weigh for ModelHulls {
    fn heap(&self) -> usize {
        self.hulls.heap().saturating_add(self.notes.heap())
    }
}

impl Weigh for ModelDecomposition {
    fn heap(&self) -> usize {
        self.meshes.heap().saturating_add(self.parts.heap())
    }
}

/// One piece of what a host measured, as a world keeps it: read like the value itself, never
/// changed in place (a host hands over a new one).
#[derive(Default)]
pub struct Kept<T>(Arc<T>);

impl<T: std::fmt::Debug> std::fmt::Debug for Kept<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<T: Weigh> Kept<T> {
    /// The piece holding `value`, counted as written ([`measured_bytes_written`]).
    pub(crate) fn new(value: T) -> Self {
        add(&BYTES_WRITTEN, bytes(value.heap()));
        Kept(Arc::new(value))
    }
}

impl<T> Deref for Kept<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T, A> FromIterator<A> for Kept<T>
where
    T: FromIterator<A> + Weigh,
{
    fn from_iter<I: IntoIterator<Item = A>>(iter: I) -> Self {
        Kept::new(iter.into_iter().collect())
    }
}

impl<T> Clone for Kept<T> {
    /// The same piece once more: nothing of it is copied.
    fn clone(&self) -> Self {
        Kept(Arc::clone(&self.0))
    }
}

impl<T: PartialEq + Weigh> PartialEq for Kept<T> {
    /// Whether the two hold equal values: the same piece first, which a world and its copies
    /// share; two pieces handed over apart are read value by value, and what is read is
    /// counted ([`measured_bytes_compared`]).
    fn eq(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.0, &other.0) {
            return true;
        }
        add(&BYTES_COMPARED, bytes(self.0.heap().min(other.0.heap())));
        *self.0 == *other.0
    }
}

/// A kind of what a host hands a world beside its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// The bounding boxes of the model assets (`World::set_model_bounds`).
    Bounds,
    /// The collision parts of the model assets and what each is made of
    /// (`World::set_model_parts`).
    Parts,
    /// The convex hulls of the collision meshes (`World::set_model_hulls`).
    Hulls,
    /// The triangles of the collision meshes (`World::set_model_meshes`).
    Meshes,
    /// The convex parts of the collision meshes (`World::set_model_decompositions`).
    Decompositions,
    /// The colliders the assets' files declare (`World::set_model_defaults`).
    Defaults,
    /// The sockets of the model assets (`World::set_model_sockets`).
    Sockets,
    /// What is measured for the first person (`World::set_model_holds`).
    Holds,
    /// The named nodes of the model assets (`World::set_model_nodes`).
    Nodes,
    /// The clips of the model assets (`World::set_model_clips`).
    Clips,
    /// The ammunition catalog (`World::set_ammo_catalog`).
    Ammo,
    /// The marking kinds of the packs (`World::set_marking_catalog`).
    Markings,
    /// The effect presets of the packs (`World::set_effect_presets`).
    Presets,
    /// The materials of the packs (`World::set_material_catalog`).
    Materials,
}

impl Measure {
    /// Every kind, in the order of the declaration.
    pub const ALL: [Measure; 14] = [
        Measure::Bounds,
        Measure::Parts,
        Measure::Hulls,
        Measure::Meshes,
        Measure::Decompositions,
        Measure::Defaults,
        Measure::Sockets,
        Measure::Holds,
        Measure::Nodes,
        Measure::Clips,
        Measure::Ammo,
        Measure::Markings,
        Measure::Presets,
        Measure::Materials,
    ];

    /// The kinds a model's collider is made from: what the solids of a world follow from
    /// beside its entities.
    pub const COLLIDERS: [Measure; 6] = [
        Measure::Bounds,
        Measure::Parts,
        Measure::Hulls,
        Measure::Meshes,
        Measure::Decompositions,
        Measure::Defaults,
    ];
}

/// Everything a host handed a world beside its document ([`crate::World::measured`]), each
/// kind of [`Measure`] one piece. Every piece was checked by the world it was handed to, so
/// another world takes it as it is ([`crate::World::share_measured`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measured {
    pub(crate) bounds: Kept<BTreeMap<String, ModelBounds>>,
    pub(crate) parts: Kept<BTreeMap<String, Vec<ModelBox>>>,
    pub(crate) part_materials: Kept<BTreeMap<String, Vec<Option<String>>>>,
    pub(crate) hulls: Kept<BTreeMap<String, ModelHulls>>,
    pub(crate) meshes: Kept<BTreeMap<String, ModelMeshes>>,
    pub(crate) decompositions: Kept<BTreeMap<String, Vec<ModelDecomposition>>>,
    pub(crate) defaults: Kept<BTreeMap<String, ModelCollider>>,
    pub(crate) sockets: Kept<Sockets>,
    pub(crate) holds: Kept<HeldModels>,
    pub(crate) nodes: Kept<Nodes>,
    pub(crate) clips: Kept<ModelClips>,
    pub(crate) ammo: Kept<BTreeMap<String, Ammo>>,
    pub(crate) markings: Kept<BTreeMap<String, MarkingKind>>,
    pub(crate) presets: Kept<BTreeMap<String, EffectPreset>>,
    pub(crate) materials: Kept<BTreeMap<String, Material>>,
}

impl Measured {
    /// Whether the kind `what` is the same here and in `other`.
    pub fn same(&self, what: Measure, other: &Measured) -> bool {
        match what {
            Measure::Bounds => self.bounds == other.bounds,
            Measure::Parts => {
                self.parts == other.parts && self.part_materials == other.part_materials
            }
            Measure::Hulls => self.hulls == other.hulls,
            Measure::Meshes => self.meshes == other.meshes,
            Measure::Decompositions => self.decompositions == other.decompositions,
            Measure::Defaults => self.defaults == other.defaults,
            Measure::Sockets => self.sockets == other.sockets,
            Measure::Holds => self.holds == other.holds,
            Measure::Nodes => self.nodes == other.nodes,
            Measure::Clips => self.clips == other.clips,
            Measure::Ammo => self.ammo == other.ammo,
            Measure::Markings => self.markings == other.markings,
            Measure::Presets => self.presets == other.presets,
            Measure::Materials => self.materials == other.materials,
        }
    }

    /// Takes the kind `what` from `from`, as it is there.
    pub(crate) fn take(&mut self, what: Measure, from: &Measured) {
        match what {
            Measure::Bounds => self.bounds = from.bounds.clone(),
            Measure::Parts => {
                self.parts = from.parts.clone();
                self.part_materials = from.part_materials.clone();
            }
            Measure::Hulls => self.hulls = from.hulls.clone(),
            Measure::Meshes => self.meshes = from.meshes.clone(),
            Measure::Decompositions => self.decompositions = from.decompositions.clone(),
            Measure::Defaults => self.defaults = from.defaults.clone(),
            Measure::Sockets => self.sockets = from.sockets.clone(),
            Measure::Holds => self.holds = from.holds.clone(),
            Measure::Nodes => self.nodes = from.nodes.clone(),
            Measure::Clips => self.clips = from.clips.clone(),
            Measure::Ammo => self.ammo = from.ammo.clone(),
            Measure::Markings => self.markings = from.markings.clone(),
            Measure::Presets => self.presets = from.presets.clone(),
            Measure::Materials => self.materials = from.materials.clone(),
        }
    }

    /// The bytes every kind keeps together ([`Weigh`]).
    pub fn bytes(&self) -> usize {
        [
            self.bounds.heap(),
            self.parts.heap(),
            self.part_materials.heap(),
            self.hulls.heap(),
            self.meshes.heap(),
            self.decompositions.heap(),
            self.defaults.heap(),
            self.sockets.heap(),
            self.holds.heap(),
            self.nodes.heap(),
            self.clips.heap(),
            self.ammo.heap(),
            self.markings.heap(),
            self.presets.heap(),
            self.materials.heap(),
        ]
        .iter()
        .fold(0usize, |sum, bytes| sum.saturating_add(*bytes))
    }
}
