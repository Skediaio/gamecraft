//! What a host needs to know of a model asset without drawing it: its triangle count, its
//! local bounding box and its collision parts (for a solid model in the simulation), and the
//! files a `.gltf` refers to.
//!
//! **Collision parts** ([`Collider`]): the boxes a model with the `mesh` collider collides as,
//! in the asset's own axes. A glTF file may carry its collision geometry as nodes named
//! `*_collider` or `*-collider` ([`crate::lod::is_collider_name`]; the letters in any case, on
//! the node or on its mesh): their meshes are the parts, one box per node, and nothing of them
//! is drawn, counted or measured in the bounds. A file without such nodes gets one box per mesh of the
//! finest level that draws, in the entity's frame (the smallest box around each mesh's
//! vertices where its node places them). More parts than [`MAX_MODEL_PARTS`] fall back to the
//! bounding box, with a sentence.
//!
//! **A collider node outside the scene** (the default scene, else the first) is reached by no
//! reader of a model, so it is not a part: the file has collider nodes, so no box per mesh
//! either, and the bounding box is the collider. That is said ([`Collider::note`], among
//! [`ModelSummary::warnings`]), naming the nodes and how to put them in the scene.
//!
//! **What a part is made of** ([`Collider::materials`]): the name the part's node declares in
//! `extras.gamecraft.material`, an entry of a world's `materials`
//! (`gamecraft_world::Material`), for what a projectile does there. A declaration that is
//! broken is a sentence in the note, and that part has no material.
//!
//! **Reticles** ([`ModelSummary::reticles`]): the nodes that declare one in
//! `extras.gamecraft.reticle` ([`crate::reticle`]), read in the walk that measures the
//! sockets; what is broken in a declaration is a warning too. The lens of
//! [`ModelSummary::held`] is the centre of the first of them.
//!
//! **Skins** ([`ModelSummary::skeleton`], [`crate::skin`]): a primitive that a node with a
//! skin shows is measured in the bind pose (the transform of its node is not applied, as the
//! glTF skinning rule says), so the bounding box and the box of a `mesh` collider are those
//! of the skinned mesh as it stands when nothing moves. A skin that cannot be read is
//! refused with a sentence and its primitives are measured as rigid ones. A model without
//! skins is measured exactly as before.
//!
//! Read with the `gltf` crate's parser (no import feature: the bytes are given). The bounding box
//! is computed in `f64` with plain multiplications and additions over the node transforms the
//! file gives, so it is the same bits on every platform: the simulation's state hash depends on
//! it.

use crate::lod::{self, colliders, levels_of};
pub use crate::lod::{COLLIDER_SUFFIXES, is_collider_name};
use gamecraft_math::DQuat;
use gamecraft_world::hull::decimate;
use gamecraft_world::trimesh::{MAX_MESH_TRIANGLES, MAX_MODEL_TRIANGLES, TriMesh};
use gamecraft_world::{
    ConvexHull, MAX_HULL_POINTS, MAX_MODEL_NODES, ModelBounds, ModelBox, ModelCollider, ModelHull,
    ModelHulls, ModelMesh, ModelMeshes, NodeBounds, NodePart, NodeParts, is_asset_path,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Deepest chain of nodes followed below a scene's roots.
pub const MAX_NODE_DEPTH: usize = 64;
/// Most collision parts a model has before its bounding box is its collider instead: a
/// character or a ray tests them all.
pub const MAX_MODEL_PARTS: usize = 256;
/// Most collider nodes outside the scene a sentence names by name; the rest it counts.
pub const MAX_NAMED_COLLIDERS: usize = 10;
/// Most node visits while walking a scene (a node used by many parents counts each time).
pub const MAX_NODE_VISITS: usize = 100_000;
/// Most vertex positions read from one model.
pub const MAX_MODEL_VERTICES: u64 = 20_000_000;

/// What [`inspect`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelSummary {
    /// Triangles of the finest level of detail that draws (of the triangle, strip and fan
    /// primitives the scene's nodes draw there); [`ModelSummary::lod`] has the other levels.
    pub triangles: u64,
    /// The local bounding box of the vertices of the finest level that draws, node
    /// transforms applied: the box the simulation collides with and rays hit.
    pub bounds: ModelBounds,
    /// Meshes in the file.
    pub meshes: usize,
    /// Materials in the file.
    pub materials: usize,
    /// Images in the file.
    pub images: usize,
    /// The levels of detail: those that draw with their triangles, what the file says of
    /// the distances ([`crate::lod::LodOverride`]: `asset.extras.gamecraft`, else
    /// `MSFT_screencoverage`) and what is broken in them. One level for a model without any.
    pub lod: crate::lod::Levels,
    /// How the levels were found; `None` for a model with one level.
    pub lod_source: Option<crate::lod::LodSource>,
    /// The collision parts of the `mesh` collider, and where they come from; with them the
    /// convex hulls the `convex` collider takes and the triangles the `trimesh` collider
    /// takes.
    pub collider: Collider,
    /// The collider the file says a model of this asset takes when its component says `auto`
    /// (`asset.extras.gamecraft.collider`); `None` when the file says nothing.
    pub default_collider: Option<ModelCollider>,
    /// The sockets of the model (its glTF nodes `socket_<name>`) with their frames in the
    /// asset's own axes, by name: where attachments mount ([`gamecraft_world::attachments`]).
    pub sockets: BTreeMap<String, gamecraft_world::Socket>,
    /// The names of the model's nodes, each once, in the order of the file: what a socket's
    /// `hides` can name. A node without a name goes by its mesh's name; a node with neither
    /// is left out.
    pub nodes: Vec<String>,
    /// The nodes with a mesh under a node named as a vehicle's wheel or hub that no picture
    /// draws with it ([`crate::lod::left_of_wheels`]); empty for a model without such names.
    pub left_of_wheels: Vec<crate::lod::LeftOfWheel>,
    /// The named nodes of the scene the walk reaches, by base name, each where the rest pose
    /// puts its finest level and with the box around everything drawn under it (its own
    /// triangles and those of the nodes below it, at every level of detail); an empty node
    /// (a socket such as `eject_port`) has a frame and no box. What a launcher's loose parts
    /// start from and collide as (`gamecraft_world::Ejects`,
    /// [`gamecraft_world::World::set_model_nodes`]). At most [`gamecraft_world::MAX_MODEL_NODES`]
    /// names, the first in the walk's order.
    pub node_parts: NodeParts,
    /// The reticles of the model ([`crate::reticle`]): the nodes that declare one in
    /// `extras.gamecraft.reticle`, in the order of the file. Empty for a model without.
    pub reticles: Vec<crate::reticle::Reticle>,
    /// The keys of a socket node's `extras.gamecraft` the engine does not read, by the node's
    /// name: a pack's own notes beside its data. Said once by `model check`, under the node
    /// ([`crate::model_check`]); nobody's problem in a picture.
    pub unread: std::collections::BTreeMap<String, Vec<String>>,
    /// What the model declares for the first person ([`gamecraft_world::held`]): the hold of
    /// its file (`extras.gamecraft.hold` on a node), `None` when it declares none, and the
    /// centre of its lens: that of the first of [`Self::reticles`], `None` for a model that
    /// declares no reticle that can be drawn.
    pub held: gamecraft_world::HeldModel,
    /// What the file says of the model's skins: the joints, their root and names, the
    /// influences, and what is wrong with them; `None` for a file without skins.
    pub skeleton: Option<crate::skin::SkeletonSummary>,
    /// The node animations of the file ([`crate::skin::read_animations`]): the name, the
    /// duration and the channels of each, and how many joints it moves. Empty for a file
    /// without.
    pub animations: Vec<crate::skin::AnimationSummary>,
    /// What is to be said of its clips that are falls ([`crate::clip_falls::mark_falls`]).
    pub fall_notes: Vec<String>,
    /// The clip the asset names in `asset.extras.gamecraft.autoplay`
    /// (`docs/design/clips.md`, *Looping clips and blends*): the name as the file gives it,
    /// whether or not the file has a clip of it. `None` where the asset names none, names one
    /// of another kind than a string, or names an empty string.
    pub autoplay: Option<String>,
    /// What the file uses beyond the glTF core and what the engine does with it
    /// ([`crate::features`]): what is left out ([`Self::warnings`]) and how a texture
    /// transform or a transmission is drawn.
    pub features: crate::features::Features,
}

/// Where a model's collision parts come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColliderSource {
    /// The file's `*_collider` (or `*-collider`) nodes, one box each.
    Colliders,
    /// One box per mesh of the finest level that draws (the file has no collider nodes).
    Meshes,
    /// The bounding box alone: the model has more meshes than [`MAX_MODEL_PARTS`].
    Box,
}

impl ColliderSource {
    /// Its name in `asset.list`.
    pub fn name(self) -> &'static str {
        match self {
            ColliderSource::Colliders => "colliders",
            ColliderSource::Meshes => "meshes",
            ColliderSource::Box => "box",
        }
    }
}

/// What a model with the `mesh` collider collides as: boxes in the asset's own axes, placed by
/// the entity as its bounding box is.
#[derive(Clone, Debug, PartialEq)]
pub struct Collider {
    /// Where the parts come from.
    pub source: ColliderSource,
    /// The parts, in the file's node order, each axis-aligned in the entity's frame (a mesh
    /// turned in the file gets the smallest box around it there). One part for a model with
    /// one mesh: its bounding box, the collider every model had before.
    pub parts: Vec<ModelBox>,
    /// What each part is made of, in the order of the parts: the name its node declares in
    /// `extras.gamecraft.material` (an entry of a world's `materials`), `None` where it
    /// declares none. As long as `parts`.
    pub materials: Vec<Option<String>>,
    /// What is not as the file meant it, as sentences; `None` when nothing is: why the parts
    /// are the bounding box (too many collision meshes, or no collider node in the scene), and
    /// which collider nodes of the file the scene does not reach, so are not read.
    pub note: Option<String>,
    /// The convex hulls of the same collision meshes, for the `convex` collider: one per
    /// mesh that has one (its points decimated to [`MAX_HULL_POINTS`] when there are more,
    /// [`gamecraft_world::hull`]), in the order of the parts, each with its name (the node's,
    /// else its mesh's, without a `_LOD<n>` suffix: what the collider's `from` names) and what
    /// it is made of.
    pub hulls: Vec<ModelHull>,
    /// Why a collision mesh has no hull, one sentence each naming the mesh (its points are in
    /// one plane or on one line, or its hull has too many corners). Empty when nothing is.
    pub hull_notes: Vec<String>,
    /// The triangles of the same collision meshes, for the `trimesh` collider: one per mesh
    /// with a triangle, where its node places them, in the order of the parts, each with the
    /// name the hulls use and what it is made of. A mesh with more triangles than
    /// [`MAX_MESH_TRIANGLES`] is left out whole (a note says so), and so is every mesh beyond
    /// [`MAX_MODEL_TRIANGLES`] triangles together.
    pub meshes: Vec<ModelMesh>,
    /// Why a collision mesh is no trimesh, one sentence each naming the mesh. Empty when
    /// nothing is.
    pub mesh_notes: Vec<String>,
}

impl Collider {
    /// The bounding box alone.
    fn the_box(bounds: &ModelBounds, note: Option<String>) -> Collider {
        Collider {
            source: ColliderSource::Box,
            parts: vec![box_of(bounds.min, bounds.max)],
            materials: vec![None],
            note,
            hulls: Vec::new(),
            hull_notes: Vec::new(),
            meshes: Vec::new(),
            mesh_notes: Vec::new(),
        }
    }

    /// The triangles of the collision meshes from the triangles the walk placed for each node,
    /// in the order of the parts, for the `trimesh` collider: a mesh over
    /// [`MAX_MESH_TRIANGLES`] (in `left_out`, said why by the caller's note) is not among
    /// `built`, and a mesh is left out when it would take the asset past
    /// [`MAX_MODEL_TRIANGLES`]. No more meshes than parts.
    fn with_meshes(
        mut self,
        built: BTreeMap<usize, TriMesh>,
        names: &BTreeMap<usize, String>,
        nodes: Option<&Vec<Value>>,
        mut left_out: Vec<String>,
    ) -> Collider {
        let mut total = 0usize;
        for (node, mesh) in built {
            if self.meshes.len() >= MAX_MODEL_PARTS {
                break;
            }
            let count = mesh.triangle_count();
            if count == 0 {
                continue;
            }
            let Some(name) = names.get(&node) else {
                continue;
            };
            if total.saturating_add(count) > MAX_MODEL_TRIANGLES {
                left_out.push(format!(
                    "the mesh `{name}` is left out: with it the asset has more than \
                     {MAX_MODEL_TRIANGLES} triangles for the `trimesh` collider; give the file \
                     fewer or smaller collision meshes"
                ));
                continue;
            }
            total = total.saturating_add(count);
            self.meshes.push(ModelMesh {
                name: name.clone(),
                material: crate::lod::node_material(nodes, node, &mut Vec::new()),
                mesh,
            });
        }
        left_out.truncate(MAX_MODEL_PARTS);
        self.mesh_notes = left_out;
        self
    }

    /// The hulls of the collision meshes from the points the walk placed for each node, in
    /// the order of the parts: at most [`MAX_HULL_POINTS`] of a mesh are hulled
    /// ([`decimate`]); a mesh that has no hull is a note naming it. No more hulls than
    /// parts.
    fn with_hulls(
        mut self,
        points: BTreeMap<usize, (String, Vec<[f64; 3]>)>,
        nodes: Option<&Vec<Value>>,
    ) -> Collider {
        for (node, (name, points)) in points {
            if self.hulls.len() >= MAX_MODEL_PARTS {
                break;
            }
            match ConvexHull::of_mesh(&points) {
                Ok(hull) => self.hulls.push(ModelHull {
                    name,
                    material: crate::lod::node_material(nodes, node, &mut Vec::new()),
                    hull,
                }),
                Err(why) => {
                    if self.hull_notes.len() < MAX_MODEL_PARTS {
                        self.hull_notes
                            .push(format!("the mesh `{name}` has no convex hull: {why}"));
                    }
                }
            }
        }
        self
    }
}

/// The indices of a primitive of the reader `r`, as the `trimesh` collider reads its
/// triangles and its triangles are counted: those of the file when it has them, each checked
/// to name one of its `n` vertices (an error, never a panic, for one past them), else 0 to
/// `n` in order.
fn read_indices<'a, 's, F>(r: &gltf::mesh::Reader<'a, 's, F>, n: u64) -> Result<Vec<u32>, String>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    match r.read_indices() {
        Some(indices) => {
            let mut list = Vec::new();
            for i in indices.into_u32() {
                if u64::from(i) >= n {
                    return Err(format!(
                        "an index {i} points past the {n} vertices of a primitive"
                    ));
                }
                list.push(i);
            }
            Ok(list)
        }
        None => Ok((0..n.min(u64::from(u32::MAX))).map(|i| i as u32).collect()),
    }
}

/// The triangles of a primitive of `mode` over `indices`: three indices per triangle, a strip
/// or a fan cut as the renderer draws them (every other triangle of a strip reversed, so they
/// face the same way). A mode that draws no triangles gives `None`. A trailing index or two
/// name no triangle.
fn triangles_of(mode: gltf::mesh::Mode, indices: &[u32]) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    match mode {
        gltf::mesh::Mode::Triangles => {
            out.extend(indices.as_chunks::<3>().0.iter().flatten().copied());
        }
        gltf::mesh::Mode::TriangleStrip => {
            for (i, triple) in indices.windows(3).enumerate() {
                let [a, b, c] = [*triple.first()?, *triple.get(1)?, *triple.get(2)?];
                out.extend(if i.is_multiple_of(2) {
                    [a, b, c]
                } else {
                    [b, a, c]
                });
            }
        }
        gltf::mesh::Mode::TriangleFan => {
            let first = *indices.first()?;
            for pair in indices.get(1..).unwrap_or(&[]).windows(2) {
                out.extend([first, *pair.first()?, *pair.get(1)?]);
            }
        }
        _ => return None,
    }
    Some(out)
}

/// How a sentence names the mesh a hull is of, and what the collider's `from` names: the
/// node's name without its `_LOD<n>` suffix ([`crate::lod::lod_name`]), else its mesh's, else
/// its index in the file.
fn hull_name(node: gltf::Node<'_>) -> String {
    let name = node
        .name()
        .filter(|name| !name.is_empty())
        .or_else(|| node.mesh().and_then(|mesh| mesh.name()))
        .filter(|name| !name.is_empty());
    name.map_or_else(
        || format!("node {}", node.index()),
        |name| {
            crate::lod::lod_name(name)
                .map_or(name, |(base, _)| base)
                .to_string()
        },
    )
}

/// The vertices of a primitive in the model's axes: where the bind pose puts them when it is
/// skinned, where its node puts them otherwise.
fn placed_points(
    skeleton: &Option<crate::skin::Skeleton>,
    node: usize,
    p: &gltf::Primitive,
    world: &[f64; 16],
    positions: &[[f32; 3]],
) -> Vec<[f64; 3]> {
    match skeleton
        .as_ref()
        .and_then(|s| s.points_of(node, p.index(), positions))
    {
        Some(points) => points.collect(),
        None => positions
            .iter()
            .map(|q| apply(world, q.map(f64::from)))
            .collect(),
    }
}

/// The box from `min` to `max`.
fn box_of(min: [f64; 3], max: [f64; 3]) -> ModelBox {
    let (mut center, mut half) = ([0.0; 3], [0.0; 3]);
    for k in 0..3 {
        let (Some(lo), Some(hi)) = (min.get(k), max.get(k)) else {
            continue;
        };
        if let (Some(c), Some(h)) = (center.get_mut(k), half.get_mut(k)) {
            *c = (lo + hi) / 2.0;
            *h = (hi - lo) / 2.0;
        }
    }
    ModelBox {
        center,
        half,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
    }
}

impl ModelSummary {
    /// The size the screen-size rule follows: the extent of the bounds across, metres.
    pub fn size_m(&self) -> f64 {
        crate::lod::size_across(self.bounds.min, self.bounds.max)
    }

    /// Adds what a world is handed of the model, as the asset `asset`, to `out`.
    pub fn measured_into(&self, asset: &str, out: &mut gamecraft_world::ModelMeasurements) {
        let Collider {
            parts,
            materials,
            hulls,
            hull_notes,
            meshes,
            mesh_notes,
            ..
        } = self.collider.clone();
        let asset = || asset.to_string();
        out.bounds.insert(asset(), self.bounds);
        out.materials.insert(asset(), materials);
        out.parts.insert(asset(), parts);
        out.hulls.insert(
            asset(),
            ModelHulls {
                hulls,
                notes: hull_notes,
            },
        );
        out.meshes.insert(
            asset(),
            ModelMeshes {
                meshes,
                notes: mesh_notes,
            },
        );
        if let Some(collider) = &self.default_collider {
            out.defaults.insert(asset(), collider.clone());
        }
        out.sockets.insert(asset(), self.sockets.clone());
        if !self.held.is_empty() {
            out.held.insert(asset(), self.held.clone());
        }
        out.nodes.insert(asset(), self.node_parts.clone());
        let clips = self.animations.iter().map(crate::clip_falls::clip_of);
        out.clips.insert(asset(), clips.collect());
    }

    /// The images of the pack its lenses' reticles name (their paths inside `assets/`), each
    /// once: files a host hands to the renderer beside the models, like a held view's.
    pub fn reticle_images(&self) -> impl Iterator<Item = &str> {
        let mut seen: Vec<&str> = Vec::new();
        self.reticles
            .iter()
            .filter_map(|r| r.lens.reticle_image.as_deref())
            .filter(move |image| {
                if seen.contains(image) {
                    false
                } else {
                    seen.push(image);
                    true
                }
            })
    }

    /// Everything that is wrong with the model's file, as sentences an agent can act on: what
    /// is broken in its levels ([`Self::lod`], `asset.list`'s `lod_warnings`), what is not as
    /// its collision geometry was meant (the note of [`Self::collider`]) and what is wrong
    /// with its skins ([`Self::skeleton`]) and what its glTF features leave out
    /// ([`Self::features`]). The model is drawn and collides all the same.
    pub fn warnings(&self) -> Vec<String> {
        self.lod
            .warnings
            .iter()
            .chain(self.collider.note.iter())
            .chain(self.skeleton.iter().flat_map(|s| s.warnings.iter()))
            .chain(self.features.problems.iter())
            .cloned()
            .collect()
    }
}

/// The files a glTF document refers to by relative URI (its buffers and images), in order, as
/// the document writes them: paths relative to the document's folder, which may climb with `..`
/// (a model refers to the pack's texture store that way; [`resolve_uri`] turns them into paths
/// inside `assets/`). `data:` URIs are left out. An error when the text is not a glTF document or
/// a URI is absolute, has a scheme, or is not a plain relative path.
pub fn references(gltf_json: &[u8]) -> Result<Vec<String>, String> {
    Ok(references_with_fields(gltf_json)?
        .into_iter()
        .map(|(path, _, _)| path)
        .collect())
}

/// Relative resource paths with their glTF array name and index, in document order.
pub(crate) fn references_with_fields(
    gltf_json: &[u8],
) -> Result<Vec<(String, &'static str, usize)>, String> {
    let root = gltf::json::Root::from_slice(gltf_json)
        .map_err(|e| format!("not a valid glTF document: {e}"))?;
    let buffers = root
        .buffers
        .iter()
        .enumerate()
        .filter_map(|(i, b)| b.uri.as_deref().map(|uri| (uri, "buffers", i)));
    let images = root
        .images
        .iter()
        .enumerate()
        .filter_map(|(i, image)| image.uri.as_deref().map(|uri| (uri, "images", i)));
    let mut out = Vec::new();
    for (uri, field, index) in buffers.chain(images) {
        if uri.starts_with("data:") {
            continue;
        }
        let path = decode_uri(uri)?;
        if !out.iter().any(|(existing, _, _)| existing == &path) {
            out.push((path, field, index));
        }
    }
    Ok(out)
}

/// A relative URI as a path: percent escapes decoded, no scheme, no leading `/`, no `\`, no
/// empty part. `.` and `..` parts are kept for [`resolve_uri`] to resolve.
pub fn decode_uri(uri: &str) -> Result<String, String> {
    let bad = || {
        format!(
            "the URI {uri:?} is not a plain relative path; a model refers to files beside it \
             (\"crate.bin\", \"textures/wood.png\", \"../textures/wood.png\")"
        )
    };
    let mut bytes = Vec::with_capacity(uri.len());
    let mut it = uri.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next().ok_or_else(bad)?, it.next().ok_or_else(bad)?];
            let text = std::str::from_utf8(&hex).map_err(|_| bad())?;
            bytes.push(u8::from_str_radix(text, 16).map_err(|_| bad())?);
        } else {
            bytes.push(b);
        }
    }
    let path = String::from_utf8(bytes).map_err(|_| bad())?;
    let plain = !path.is_empty()
        && !path.contains(':')
        && !path.starts_with('/')
        && !path.contains('\\')
        && path.split('/').all(|p| !p.is_empty());
    if plain { Ok(path) } else { Err(bad()) }
}

/// The file a glTF document in the folder `folder` of a pack's `assets/` (`models/`, empty at
/// the top) names by `uri`: the URI decoded, `.` and `..` parts resolved against the folder, as a
/// plain path inside `assets/` (`models/crate.glb` + `../textures/0abc.png` gives
/// `textures/0abc.png`). An error, never a path, for a URI that is not plain or that climbs out
/// of `assets/`.
pub fn resolve_uri(folder: &str, uri: &str) -> Result<String, String> {
    let path = decode_uri(uri)?;
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(format!(
                        "the URI {uri:?} of a model in `{folder}` leads outside the pack's assets/ \
                         folder; a model refers to files inside it"
                    ));
                }
            }
            part => parts.push(part),
        }
    }
    let inside = parts.join("/");
    if !is_asset_path(&inside) {
        return Err(format!(
            "the URI {uri:?} of a model in `{folder}` does not name a plain file inside assets/ \
             (ASCII letters, digits, `-`, `_`, `.` and `/`); rename the file"
        ));
    }
    Ok(inside)
}

/// The folder part of an asset path (`models/crate.gltf` -> `models/`), empty at the top.
pub fn folder_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) => path.get(..=i).unwrap_or(""),
        None => "",
    }
}

/// The files a model at `path` (inside a pack's `assets/`) refers to, as the licence gate
/// checks them and a host hands them to a renderer: what its glTF document names
/// ([`references`]), each URI resolved against the model's folder into a plain path inside
/// `assets/` ([`resolve_uri`]), in the document's order, each once (`models/a.glb` referring
/// to `../textures/0abc.png` gives `textures/0abc.png`). A model with embedded images needs
/// none. An error for a document that is not glTF or a URI that is not a plain relative path
/// or climbs out of `assets/`.
pub fn referred(path: &str, gltf_json: &[u8]) -> Result<Vec<String>, String> {
    let folder = folder_of(path);
    references(gltf_json)?
        .iter()
        .map(|uri| resolve_uri(folder, uri))
        .collect()
}

/// Reads a `.glb` or `.gltf` model: `resource(path)` gives the bytes of a file it refers to
/// (a path relative to the model's folder, from [`references`]). Counts the triangles of each
/// level of detail ([`crate::lod`]: one for a model without any) and measures the bounding
/// box of the finest level that draws, over the default scene (else the first). What the file
/// uses beyond the glTF core is read with it ([`ModelSummary::features`];
/// `design/projects.md`, *What a glTF file may assume*). An error, never a panic, for a file that is
/// not glTF, a buffer that is missing or too short, an index past the vertices, a scene
/// without triangles, a model past the limits, or one the engine cannot draw
/// ([`crate::features::refusal`]: an extension it requires and the engine does not read, a
/// mesh in a compression the engine cannot decode, an image as a `data:` URI).
pub fn inspect(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<ModelSummary, String> {
    inspect_inner(bytes, resource, crate::features::DataImages::Refuse)
}

/// [`inspect`] as the import into a pack reads a model before its images go to the texture
/// store: an image as a `data:` URI does not refuse it then ([`crate::textures::import`]).
pub(crate) fn inspect_for_import(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<ModelSummary, String> {
    inspect_inner(bytes, resource, crate::features::DataImages::Allow)
}

fn inspect_inner(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    data_images: crate::features::DataImages,
) -> Result<ModelSummary, String> {
    let (document, blob) = open(bytes)?;
    let doc = &document;
    // The JSON chunk is read once, for the levels, the sockets, the reticles, the hold and
    // the materials of the collision parts.
    let json = split_glb(bytes)?.0;
    let parsed = serde_json::from_slice::<serde_json::Value>(json);
    if let Ok(root) = &parsed
        && let Some(why) = crate::features::refusal(doc, root, data_images)
    {
        return Err(why);
    }
    let (plan, declared, held) = match &parsed {
        Ok(root) => {
            let mut warnings = Vec::new();
            let declared = crate::lod::declared(doc, root, &mut warnings)?;
            let held = crate::lod::held(doc, root, &declared.reticles, &mut warnings)?;
            let mut plan = crate::lod::Plan::of_json(doc, root);
            plan.warnings.extend(warnings);
            (plan, declared, held)
        }
        Err(e) => (
            crate::lod::Plan::unreadable(e),
            crate::lod::Declared::default(),
            Default::default(),
        ),
    };
    let mut buffers: Vec<Option<Vec<u8>>> = Vec::new();
    for buffer in doc.buffers() {
        let data =
            match buffer.source() {
                gltf::buffer::Source::Bin => blob.clone(),
                gltf::buffer::Source::Uri(uri) if uri.starts_with("data:") => {
                    return Err(
                        "a buffer is embedded as a data: URI, which is not supported; save the \
                     model as .glb or with its buffers as files"
                            .into(),
                    );
                }
                gltf::buffer::Source::Uri(uri) => {
                    let path = decode_uri(uri)?;
                    Some(resource(&path).ok_or_else(|| {
                        format!("the buffer file {path:?} it refers to is missing")
                    })?)
                }
            };
        if let Some(d) = &data
            && (d.len() as u64) < buffer.length() as u64
        {
            return Err(format!(
                "buffer {} holds {} bytes, but the file says {}",
                buffer.index(),
                d.len(),
                buffer.length()
            ));
        }
        buffers.push(data);
    }
    let data = |b: gltf::Buffer| buffers.get(b.index()).and_then(|d| d.as_deref());
    if doc
        .default_scene()
        .or_else(|| doc.scenes().next())
        .is_none()
    {
        return Err("the model has no scene".into());
    }
    let mut vertices: u64 = 0;
    let mut level_triangles = vec![0u64; plan.levels];
    let mut level_lo = vec![[f64::INFINITY; 3]; plan.levels];
    let mut level_hi = vec![[f64::NEG_INFINITY; 3]; plan.levels];
    // The collision parts: by node, the box of its mesh's vertices where the node places them.
    let from_colliders = !plan.colliders.is_empty();
    let mut part_lo: BTreeMap<usize, [f64; 3]> = BTreeMap::new();
    let mut part_hi: BTreeMap<usize, [f64; 3]> = BTreeMap::new();
    // The triangles of the `trimesh` collider: by node, the triangles of its mesh's
    // primitives where the node places them. A node whose mesh has more triangles than a
    // collision mesh may hold is left out whole (nothing of it is kept), with a note.
    let mut mesh_triangles: BTreeMap<usize, TriMesh> = BTreeMap::new();
    let mut mesh_left: BTreeSet<usize> = BTreeSet::new();
    let mut mesh_left_out: Vec<String> = Vec::new();
    let keep_triangles = |mesh_triangles: &mut BTreeMap<usize, TriMesh>,
                          mesh_left: &mut BTreeSet<usize>,
                          mesh_left_out: &mut Vec<String>,
                          node: usize,
                          name: String,
                          mode: gltf::mesh::Mode,
                          placed: &[[f64; 3]],
                          indices: &[u32]| {
        if mesh_left.contains(&node) {
            return;
        }
        let Some(triangles) = triangles_of(mode, indices) else {
            return;
        };
        let held = mesh_triangles.get(&node).map_or(0, TriMesh::triangle_count);
        if held.saturating_add(triangles.len() / 3) > MAX_MESH_TRIANGLES {
            mesh_triangles.remove(&node);
            mesh_left.insert(node);
            mesh_left_out.push(format!(
                "the mesh `{name}` has more than {MAX_MESH_TRIANGLES} triangles for the \
                 `trimesh` collider and is left out; give the file a `*_collider` node with \
                 fewer triangles"
            ));
            return;
        }
        let mesh = mesh_triangles.entry(node).or_default();
        let base = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
        mesh.positions.extend_from_slice(placed);
        mesh.indices
            .extend(triangles.into_iter().map(|i| i.saturating_add(base)));
    };
    // The convex hulls: by node, the vertices of its mesh where the node places them, kept
    // within four times [`MAX_HULL_POINTS`] as they come (decimated when they outgrow it), so
    // a mesh of millions of vertices is no hull's memory.
    let mut hull_points: BTreeMap<usize, Vec<[f64; 3]>> = BTreeMap::new();
    let keep_hull_points = |hull_points: &mut BTreeMap<usize, Vec<[f64; 3]>>,
                            node: usize,
                            placed: &mut Vec<[f64; 3]>| {
        if placed.is_empty() {
            return;
        }
        match hull_points.get_mut(&node) {
            Some(list) => {
                list.append(placed);
                if list.len() > 4 * MAX_HULL_POINTS {
                    *list = decimate(list, MAX_HULL_POINTS);
                }
            }
            None => {
                hull_points.insert(node, std::mem::take(placed));
            }
        }
    };
    // The named nodes of the scene: each base name's box and its finest level's frame.
    let mut named = NamedNodes::of(doc);
    // The skins, read once over every primitive the walks reach ([`crate::skin`]): a skinned
    // primitive is measured in the bind pose.
    let has_skins = doc.skins().next().is_some();
    let visits = crate::lod::walk(doc, &plan)?;
    // How a sentence names the mesh of a node: what the notes of the `trimesh` collider say.
    let mesh_names: BTreeMap<usize, String> = doc
        .nodes()
        .map(|node| (node.index(), hull_name(node)))
        .collect();
    let collider_visits = if from_colliders || has_skins {
        colliders(doc, &plan)?
    } else {
        Vec::new()
    };
    let skeleton = has_skins.then(|| {
        let all: Vec<lod::Visit<'_>> = visits
            .iter()
            .cloned()
            .chain(collider_visits.iter().cloned())
            .collect();
        crate::skin::read(doc, &all, &data)
    });
    // Grows a box over the vertices of a primitive: where the bind pose puts them when it is
    // skinned, where its node puts them otherwise.
    let measure = |node: usize,
                   p: &gltf::Primitive,
                   world: &[f64; 16],
                   positions: &[[f32; 3]],
                   lo: &mut [f64; 3],
                   hi: &mut [f64; 3]| {
        match skeleton
            .as_ref()
            .and_then(|s| s.points_of(node, p.index(), positions))
        {
            Some(points) => lod::extend_with(points, lo, hi),
            None => lod::extend_bounds(world, positions, lo, hi),
        }
    };
    let left_of_wheels = crate::lod::left_of_wheels(doc, &plan, &visits, |node, primitive| {
        skeleton
            .as_ref()
            .is_some_and(|s| s.vertices_of(node, primitive).is_some())
    });
    for visit in visits {
        let p = visit.primitive;
        let count_of = |n: u64| match p.mode() {
            gltf::mesh::Mode::Triangles => n / 3,
            gltf::mesh::Mode::TriangleStrip | gltf::mesh::Mode::TriangleFan => n.saturating_sub(2),
            _ => 0,
        };
        check_primitive(&p)?;
        let r = p.reader(data);
        let Some(positions) = r.read_positions() else {
            continue;
        };
        let positions: Vec<[f32; 3]> = positions.collect();
        let n = positions.len() as u64;
        vertices = vertices.saturating_add(n);
        if vertices > MAX_MODEL_VERTICES {
            return Err(format!(
                "the model has more than {MAX_MODEL_VERTICES} vertices to read"
            ));
        }
        // The indices as the triangles of the `trimesh` collider need them: every one checked
        // to name a vertex, as the count below always did.
        let indices = read_indices(&r, n)?;
        let drawn = count_of(indices.len() as u64);
        if drawn == 0 {
            continue;
        }
        for k in levels_of(visit.drawn_at) {
            if let (Some(slot), Some(lo), Some(hi)) = (
                level_triangles.get_mut(k),
                level_lo.get_mut(k),
                level_hi.get_mut(k),
            ) {
                *slot = slot.saturating_add(drawn);
                measure(visit.node, &p, &visit.world, &positions, lo, hi);
            }
        }
        // Without collider nodes every mesh of the finest level is a part.
        if !from_colliders && visit.drawn_at & 1 == 1 {
            let lo = part_lo.entry(visit.node).or_insert([f64::INFINITY; 3]);
            let hi = part_hi.entry(visit.node).or_insert([f64::NEG_INFINITY; 3]);
            measure(visit.node, &p, &visit.world, &positions, lo, hi);
            let mut placed = placed_points(&skeleton, visit.node, &p, &visit.world, &positions);
            keep_triangles(
                &mut mesh_triangles,
                &mut mesh_left,
                &mut mesh_left_out,
                visit.node,
                mesh_names.get(&visit.node).cloned().unwrap_or_default(),
                p.mode(),
                &placed,
                &indices,
            );
            keep_hull_points(&mut hull_points, visit.node, &mut placed);
        }
        named.measure(visit.node, &mut |lo, hi| {
            measure(visit.node, &p, &visit.world, &positions, lo, hi)
        });
    } // A collider node with a skin is measured in the bind pose too.
    if from_colliders {
        for visit in &collider_visits {
            let p = &visit.primitive;
            check_primitive(p)?;
            let r = p.reader(data);
            let Some(positions) = r.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = positions.collect();
            let lo = part_lo.entry(visit.node).or_insert([f64::INFINITY; 3]);
            let hi = part_hi.entry(visit.node).or_insert([f64::NEG_INFINITY; 3]);
            measure(visit.node, p, &visit.world, &positions, lo, hi);
            let mut placed = placed_points(&skeleton, visit.node, p, &visit.world, &positions);
            keep_triangles(
                &mut mesh_triangles,
                &mut mesh_left,
                &mut mesh_left_out,
                visit.node,
                mesh_names.get(&visit.node).cloned().unwrap_or_default(),
                p.mode(),
                &placed,
                &read_indices(&r, positions.len() as u64)?,
            );
            keep_hull_points(&mut hull_points, visit.node, &mut placed);
        }
    }
    let lod = plan.finish(&level_triangles);
    // The box of the finest level that draws is the model's: what most engines collide with.
    let (Some(&finest), Some(triangles)) = (lod.drawn.first(), lod.triangles.first().copied())
    else {
        return Err("the model's scene has no triangles".into());
    };
    let (Some(min), Some(max)) = (level_lo.get(finest), level_hi.get(finest)) else {
        return Err("the model's scene has no triangles".into());
    };
    let bounds = ModelBounds {
        min: *min,
        max: *max,
    };
    if !bounds.is_valid() {
        return Err("the model's vertices are not finite numbers".into());
    }
    // A node's mesh is a part when its vertices gave a usable box; what it is made of is
    // what the node declares in `extras.gamecraft.material`.
    let nodes = parsed
        .as_ref()
        .ok()
        .and_then(|root| root.get("nodes"))
        .and_then(Value::as_array);
    let (mut parts, mut materials, mut broken): (Vec<ModelBox>, Vec<Option<String>>, Vec<String>) =
        (Vec::new(), Vec::new(), Vec::new());
    for (node, lo) in &part_lo {
        let Some(hi) = part_hi.get(node) else {
            continue;
        };
        if !lo
            .iter()
            .zip(hi.iter())
            .all(|(l, h)| l.is_finite() && h.is_finite() && l <= h)
        {
            continue;
        }
        parts.push(box_of(*lo, *hi));
        materials.push(crate::lod::node_material(nodes, *node, &mut broken));
    }
    // A collider node outside the scene is not read quietly: said, with how to fix the file.
    let outside = outside_scene_note(doc, &plan);
    let collider = if parts.len() > MAX_MODEL_PARTS {
        Collider::the_box(
            &bounds,
            sentences(vec![
                Some(format!(
                    "the model has {} collision meshes, more than {MAX_MODEL_PARTS}; its bounding box \
                 is its collider",
                    parts.len()
                )),
                outside,
            ]),
        )
    } else if parts.is_empty() {
        // No mesh with a position, or no collider node in the scene: the box is the collider,
        // as for every model before.
        Collider::the_box(&bounds, outside)
    } else {
        Collider {
            source: if from_colliders {
                ColliderSource::Colliders
            } else {
                ColliderSource::Meshes
            },
            parts,
            materials,
            note: sentences(vec![
                (!broken.is_empty()).then(|| broken.join("; ")),
                outside,
            ]),
            hulls: Vec::new(),
            hull_notes: Vec::new(),
            meshes: Vec::new(),
            mesh_notes: Vec::new(),
        }
        .with_meshes(mesh_triangles, &mesh_names, nodes, mesh_left_out)
        .with_hulls(
            hull_points
                .into_iter()
                .take_while(|(node, _)| part_lo.contains_key(node))
                .filter_map(|(node, points)| {
                    doc.nodes()
                        .nth(node)
                        .map(|named| (node, (hull_name(named), points)))
                })
                .collect(),
            nodes,
        )
    };
    let mut animations = crate::skin::read_animations(doc, &data);
    let mut fall_notes = Vec::new();
    if let Ok(root) = &parsed {
        crate::skin::mark_loops(&mut animations, root);
        fall_notes = crate::clip_falls::mark_falls(&mut animations, root, doc, &buffers);
    }
    let autoplay = parsed.as_ref().ok().and_then(crate::skin::autoplay);
    Ok(ModelSummary {
        triangles,
        bounds,
        collider,
        default_collider: plan.collider,
        sockets: declared.sockets,
        meshes: doc.meshes().len(),
        materials: doc.materials().len(),
        images: doc.images().len(),
        lod,
        lod_source: plan.source,
        nodes: crate::lod::node_names(doc),
        left_of_wheels,
        node_parts: named.finish(),
        reticles: declared.reticles,
        unread: declared.unread,
        held,
        skeleton: skeleton.map(|s| s.summary(doc)),
        animations,
        fall_notes,
        autoplay,
        features: match &parsed {
            Ok(root) => crate::features::read(doc, root),
            Err(_) => Default::default(),
        },
    })
}

/// The named nodes of a scene as [`inspect`] measures them: for every base name (a name
/// without its `_LOD<n>` suffix, [`crate::lod::lod_name`]) the frame of its finest level,
/// where the default scene has it (the level every coarser one stands in for, as the walk
/// draws it), and the box around everything the walk draws under a node of that name: its
/// own triangles and those of the nodes below it, named or not, at every level of detail. A
/// node without a name goes by its mesh's name, as the sockets' `hides` does; a node with
/// neither belongs to its nearest named ancestor alone. A named node nothing is drawn under
/// (a socket such as `eject_port`) has a frame and no box. At most
/// [`MAX_MODEL_NODES`] names, the first in the tree's order.
struct NamedNodes {
    /// Each node's base name, else `None`.
    base: Vec<Option<String>>,
    /// Each node's parent.
    parents: Vec<Option<usize>>,
    /// What is measured, by base name.
    measured: BTreeMap<String, NodePart>,
}

impl NamedNodes {
    /// Every named node of the default scene's tree, with its frame.
    fn of(doc: &gltf::Document) -> NamedNodes {
        let nodes: Vec<gltf::Node<'_>> = doc.nodes().collect();
        let mut parents = vec![None; nodes.len()];
        let base: Vec<Option<String>> = nodes
            .iter()
            .enumerate()
            .map(|(i, node)| {
                for c in node.children() {
                    if let Some(p) = parents.get_mut(c.index()) {
                        *p = Some(i);
                    }
                }
                let name = node
                    .name()
                    .filter(|n| !n.is_empty())
                    .or_else(|| node.mesh().and_then(|m| m.name()))
                    .filter(|n| !n.is_empty())?;
                Some(
                    lod::lod_name(name)
                        .map_or(name, |(base, _)| base)
                        .to_string(),
                )
            })
            .collect();
        let mut measured: BTreeMap<String, NodePart> = BTreeMap::new();
        if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
            // A node, its parent's matrix and turn, and its depth; the finest level seen of a
            // name so far, so that only the level every other stands in for gives the frame.
            // The turn is the turns of the chain, multiplied, as the sockets' reader takes it.
            let mut stack: Vec<(usize, [f64; 16], DQuat, usize)> = scene
                .nodes()
                .map(|n| (n.index(), IDENTITY, DQuat::IDENTITY, 0))
                .collect();
            let mut visits = 0usize;
            let mut finest: BTreeMap<String, u32> = BTreeMap::new();
            while let Some((index, parent, parent_turn, depth)) = stack.pop() {
                visits += 1;
                if visits > MAX_NODE_VISITS || depth > MAX_NODE_DEPTH {
                    break;
                }
                let Some(node) = nodes.get(index) else {
                    continue;
                };
                let world = mul(&parent, &to_f64(&node.transform().matrix()));
                let own = DQuat::from_array(node.transform().decomposed().1.map(f64::from));
                let own_sq = own.length_squared();
                if !own_sq.is_finite() || own_sq <= 1e-24 {
                    continue;
                }
                let turn = parent_turn * (own * (1.0 / own_sq.sqrt()));
                stack.extend(
                    node.children()
                        .map(|c| (c.index(), world, turn, depth.saturating_add(1))),
                );
                let Some(name) = base.get(index).and_then(Option::as_deref) else {
                    continue;
                };
                let level = node
                    .name()
                    .and_then(lod::lod_name)
                    .map_or(0, |(_, number)| number);
                let seen = finest.entry(name.to_string()).or_insert(u32::MAX);
                if level > *seen || (level == *seen && measured.contains_key(name)) {
                    continue;
                }
                *seen = level;
                let (position, rotation) = (
                    [
                        world.get(12).copied().unwrap_or(0.0),
                        world.get(13).copied().unwrap_or(0.0),
                        world.get(14).copied().unwrap_or(0.0),
                    ],
                    turn.to_array(),
                );
                if !(position.iter().chain(&rotation).all(|v| v.is_finite())) {
                    continue;
                }
                if let Some(part) = measured.get_mut(name) {
                    part.position = position;
                    part.rotation = rotation;
                } else if measured.len() < MAX_MODEL_NODES {
                    measured.insert(
                        name.to_string(),
                        NodePart {
                            position,
                            rotation,
                            bounds: None,
                        },
                    );
                } else {
                    break;
                }
            }
        }
        NamedNodes {
            base,
            parents,
            measured,
        }
    }

    /// The primitive of `node` the walk draws: the box of every named node above it, itself
    /// included, grows over it (`measure` grows a box). A name with no box yet gets one when
    /// its triangles give a usable one.
    fn measure(&mut self, node: usize, measure: &mut dyn FnMut(&mut [f64; 3], &mut [f64; 3])) {
        let mut at = Some(node);
        // Bounded: every node of the file once.
        for _ in 0..=self.parents.len() {
            let Some(i) = at else {
                return;
            };
            if let Some(base) = self.base.get(i).and_then(Option::as_deref)
                && let Some(part) = self.measured.get_mut(base)
            {
                let (mut lo, mut hi) = part
                    .bounds
                    .map(|b| (b.min, b.max))
                    .unwrap_or(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]));
                measure(&mut lo, &mut hi);
                let bounds = NodeBounds { min: lo, max: hi };
                if bounds.is_valid() {
                    part.bounds = Some(bounds);
                }
            }
            at = self.parents.get(i).copied().flatten();
        }
    }

    fn finish(self) -> NodeParts {
        self.measured
            .into_iter()
            .filter(|(_, part)| part.is_valid())
            .collect()
    }
}

/// The sentence about the collider nodes the default scene does not reach
/// ([`crate::lod::Plan::colliders_outside_scene`]), or `None` when it reaches them all: which
/// nodes (the first [`MAX_NAMED_COLLIDERS`] by name, the rest counted), that they are not read,
/// that the bounding box is the collider when they were all there was (else the nodes in the
/// scene are the parts), and how to put them in the scene.
fn outside_scene_note(document: &gltf::Document, plan: &crate::lod::Plan) -> Option<String> {
    let count = plan.colliders_outside_scene.len();
    if count == 0 {
        return None;
    }
    let nodes: Vec<gltf::Node<'_>> = document.nodes().collect();
    let mut names: Vec<String> = plan
        .colliders_outside_scene
        .iter()
        .filter_map(|index| nodes.get(*index).cloned())
        .map(collider_name)
        .collect();
    let more = names.split_off(names.len().min(MAX_NAMED_COLLIDERS));
    let one = count == 1;
    let more = (!more.is_empty()).then(|| format!(" and {} more", more.len()));
    let fix = format!(
        "put {} in the scene (among the `nodes` of the model's default scene, under its root \
         for example): a collider node is never drawn, wherever it stands",
        if one { "it" } else { "them" }
    );
    let said = if count == plan.colliders.len() {
        format!(
            "the collider node{} {}{} not in the model's scene, so {} read and the model's \
             bounding box is its collider; {fix}",
            if one { "" } else { "s" },
            named_list(&names),
            more.unwrap_or_default(),
            if one { "it is not" } else { "none of them is" },
        )
    } else {
        format!(
            "the collider node{} {}{} not in the model's scene and {} not read; {fix}",
            if one { "" } else { "s" },
            named_list(&names),
            more.unwrap_or_default(),
            if one { "is" } else { "are" },
        )
    };
    Some(said)
}

/// How a sentence names a collider node: its name, else the name of its mesh (a file that
/// names a mesh need not name its node), else its index in the file.
fn collider_name(node: gltf::Node<'_>) -> String {
    if let Some(name) = node.name().filter(|name| !name.is_empty()) {
        return name.to_string();
    }
    if let Some(name) = node.mesh().and_then(|mesh| mesh.name()) {
        return name.to_string();
    }
    format!("node {}", node.index())
}

/// The names as a sentence lists them, each in backticks: `a` alone; `a` and `b`; `a`, `b`
/// and `c`. Nothing for no name.
pub(crate) fn named_list(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, head)) => format!("{} and {}", head.join(", "), last),
        None => String::new(),
    }
}

/// The sentences that are there, joined by a semicolon and a space (they start in lower case,
/// as the notes of a model do); `None` when there is none.
fn sentences(sentences: Vec<Option<String>>) -> Option<String> {
    let there: Vec<String> = sentences.into_iter().flatten().collect();
    (!there.is_empty()).then(|| there.join("; "))
}

/// The URI a model in the folder `folder` of a pack's `assets/` writes for the file `path`
/// inside `assets/`: `../` for every folder of its own, then the path (`models/` +
/// `textures/0abc.png` gives `../textures/0abc.png`). [`resolve_uri`] turns it back into `path`.
pub fn relative_uri(folder: &str, path: &str) -> String {
    let mut out = String::with_capacity(folder.len() + path.len() + 3);
    for _ in 0..folder.matches('/').count() {
        out.push_str("../");
    }
    out.push_str(path);
    out
}

/// The length of the JSON chunk of a GLB file from its first 20 bytes and the file's length:
/// a reader reads only that chunk ([`split_glb`] reads the whole file). The same checks as
/// [`split_glb`] on the header, and the chunk must lie inside the file.
pub fn glb_json_len(head: &[u8], file_len: u64) -> Result<usize, String> {
    let word = |at: usize| -> Option<u32> {
        let b = head.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes([
            *b.first()?,
            *b.get(1)?,
            *b.get(2)?,
            *b.get(3)?,
        ]))
    };
    if head.get(..4) != Some(b"glTF".as_slice()) {
        return Err("the file is not a GLB model (it does not start with glTF)".into());
    }
    if word(4) != Some(2) {
        return Err("the GLB file is not glTF version 2".into());
    }
    let total = word(8).ok_or("the GLB file is cut short")? as u64;
    if total > file_len {
        return Err("the GLB file is cut short or its length is wrong".into());
    }
    let json_len = word(12).ok_or("the GLB file is cut short")? as u64;
    if head.get(16..20) != Some(b"JSON".as_slice()) {
        return Err("the GLB file's first chunk is not JSON".into());
    }
    let end = 20u64
        .checked_add(json_len)
        .ok_or("the GLB file is cut short or its lengths are wrong")?;
    if end > total {
        return Err("the GLB file is cut short or its lengths are wrong".into());
    }
    usize::try_from(json_len)
        .map_err(|_| "the GLB file's JSON chunk is too large for this platform".into())
}

/// The JSON chunk and the binary chunk of a GLB file, or the whole of a `.gltf` document (no
/// binary chunk). Every length is checked against the bytes there are.
pub fn split_glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), String> {
    if !bytes.starts_with(b"glTF") {
        return Ok((bytes, None));
    }
    let word = |at: usize| -> Option<u32> {
        let b = bytes.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes([
            *b.first()?,
            *b.get(1)?,
            *b.get(2)?,
            *b.get(3)?,
        ]))
    };
    let short = || "the GLB file is cut short or its lengths are wrong".to_string();
    if word(4) != Some(2) {
        return Err("the GLB file is not glTF version 2".into());
    }
    let total = word(8).ok_or_else(short)? as usize;
    let bytes = bytes.get(..total).ok_or_else(short)?;
    let json_len = word(12).ok_or_else(short)? as usize;
    if bytes.get(16..20) != Some(b"JSON".as_slice()) {
        return Err("the GLB file's first chunk is not JSON".into());
    }
    let json_end = 20usize.checked_add(json_len).ok_or_else(short)?;
    let json = bytes.get(20..json_end).ok_or_else(short)?;
    if json_end >= bytes.len() {
        return Ok((json, None));
    }
    let bin_len = word(json_end).ok_or_else(short)? as usize;
    let tag_end = json_end.checked_add(8).ok_or_else(short)?;
    if bytes.get(json_end + 4..tag_end) != Some(b"BIN\0".as_slice()) {
        return Err("the GLB file's second chunk is not BIN".into());
    }
    let bin_end = tag_end.checked_add(bin_len).ok_or_else(short)?;
    let bin = bytes.get(tag_end..bin_end).ok_or_else(short)?;
    Ok((json, Some(bin)))
}

/// Reads and validates a `.glb` or `.gltf` file into its document and its binary chunk.
///
/// The `gltf` crate's own reader can panic on hostile files (a GLB header shorter than its
/// length field, a `POSITION` index past the accessors during validation), so the GLB is split
/// here and those indices are checked before the crate validates the rest.
pub fn open(bytes: &[u8]) -> Result<(gltf::Document, Option<Vec<u8>>), String> {
    let (json, bin) = split_glb(bytes)?;
    let root = gltf::json::Root::from_slice(json).map_err(|e| format!("not a glTF model: {e}"))?;
    // Before the crate refuses the file for a required extension it does not know, with a
    // sentence nobody can act on: this one names the way out.
    if let Some(why) = crate::features::required_refusal(&root) {
        return Err(why);
    }
    for mesh in &root.meshes {
        for p in &mesh.primitives {
            let attributes = p.attributes.values().chain(
                p.targets
                    .iter()
                    .flatten()
                    .flat_map(|t| [&t.positions, &t.normals, &t.tangents])
                    .flatten(),
            );
            for index in attributes.chain(p.indices.iter()) {
                if root.accessors.get(index.value()).is_none() {
                    return Err(format!(
                        "a primitive refers to accessor {}, but the file has {}",
                        index.value(),
                        root.accessors.len()
                    ));
                }
            }
        }
    }
    let document =
        gltf::Document::from_json(root).map_err(|e| format!("not a valid glTF model: {e}"))?;
    Ok((document, bin.map(<[u8]>::to_vec)))
}

/// Checks an accessor before the `gltf` crate's reader reads it (its reader can panic on an
/// empty accessor, a stride shorter than an element or a sparse accessor): one of the
/// `dimensions` and `types`, not sparse, at least one element, a buffer view, a stride of at
/// least an element, and every element inside the view.
pub fn check_accessor(
    accessor: &gltf::Accessor,
    what: &str,
    dimensions: &[gltf::accessor::Dimensions],
    types: &[gltf::accessor::DataType],
) -> Result<(), String> {
    let bad = |why: String| Err(format!("the {what} accessor {} {why}", accessor.index()));
    if !dimensions.contains(&accessor.dimensions()) || !types.contains(&accessor.data_type()) {
        return bad(format!(
            "is {:?} of {:?}, which is not allowed here",
            accessor.dimensions(),
            accessor.data_type()
        ));
    }
    if accessor.sparse().is_some() {
        return bad("is sparse, which is not supported".into());
    }
    if accessor.count() == 0 {
        return bad("is empty".into());
    }
    let Some(view) = accessor.view() else {
        return bad("has no buffer view".into());
    };
    let size = accessor.size();
    let stride = view.stride().unwrap_or(size);
    if size == 0 || stride < size {
        return bad(format!(
            "has a stride of {stride} for elements of {size} bytes"
        ));
    }
    let end = (accessor.count() - 1)
        .checked_mul(stride)
        .and_then(|n| n.checked_add(size))
        .and_then(|n| n.checked_add(accessor.offset()));
    if end.is_none_or(|e| e > view.length()) {
        return bad("reaches past its buffer view".into());
    }
    let view_end = view.offset().checked_add(view.length());
    if view_end.is_none_or(|e| e > view.buffer().length()) {
        return bad("lies in a view that reaches past its buffer".into());
    }
    Ok(())
}

/// Checks the accessors of a primitive that a reader of positions, normals, the first texture
/// coordinates and indices reads ([`check_accessor`]). The joints and weights of a skin are
/// checked apart, by [`crate::skin::check_attributes`]: a broken skin refuses the skin, not
/// the model.
pub fn check_primitive(p: &gltf::Primitive) -> Result<(), String> {
    use gltf::Semantic;
    use gltf::accessor::{DataType as D, Dimensions as V};
    for (semantic, accessor) in p.attributes() {
        match semantic {
            Semantic::Positions => check_accessor(&accessor, "POSITION", &[V::Vec3], &[D::F32])?,
            Semantic::Normals => check_accessor(&accessor, "NORMAL", &[V::Vec3], &[D::F32])?,
            Semantic::TexCoords(0) => check_accessor(
                &accessor,
                "TEXCOORD_0",
                &[V::Vec2],
                &[D::F32, D::U8, D::U16],
            )?,
            _ => {}
        }
    }
    if let Some(indices) = p.indices() {
        check_accessor(&indices, "index", &[V::Scalar], &[D::U8, D::U16, D::U32])?;
    }
    Ok(())
}

/// A column-major 4 x 4 matrix, as glTF gives them.
pub(crate) const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

pub(crate) fn to_f64(m: &[[f32; 4]; 4]) -> [f64; 16] {
    let mut out = [0.0; 16];
    for (dst, src) in out.iter_mut().zip(m.iter().flatten()) {
        *dst = f64::from(*src);
    }
    out
}

/// The element at column `c`, row `r`.
fn at(m: &[f64; 16], c: usize, r: usize) -> f64 {
    m.get(c * 4 + r).copied().unwrap_or(0.0)
}

/// `a * b`, column-major, in a fixed order of operations.
pub(crate) fn mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            let v = at(a, 0, r) * at(b, c, 0)
                + at(a, 1, r) * at(b, c, 1)
                + at(a, 2, r) * at(b, c, 2)
                + at(a, 3, r) * at(b, c, 3);
            if let Some(slot) = out.get_mut(c * 4 + r) {
                *slot = v;
            }
        }
    }
    out
}

/// The point `p` transformed by `m` (an affine transform: the last row is ignored).
pub(crate) fn apply(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = p;
    let row = |r: usize| at(m, 0, r) * x + at(m, 1, r) * y + at(m, 2, r) * z + at(m, 3, r);
    [row(0), row(1), row(2)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_are_plain_relative_paths() {
        assert_eq!(decode_uri("a%20b.bin").unwrap(), "a b.bin");
        assert_eq!(decode_uri("tex/wood.png").unwrap(), "tex/wood.png");
        for bad in ["/x.bin", "http://x/y.bin", "a//b", "%zz", "%2", "c:\\x", ""] {
            assert!(decode_uri(bad).is_err(), "{bad}");
        }
        // `.` and `..` are kept for `resolve_uri`.
        assert_eq!(decode_uri("../x.bin").unwrap(), "../x.bin");
        assert_eq!(folder_of("models/a.gltf"), "models/");
        assert_eq!(folder_of("a.gltf"), "");
    }

    #[test]
    fn uris_resolve_against_the_model_s_folder_and_stay_inside_assets() {
        assert_eq!(
            resolve_uri("models/", "crate.bin").unwrap(),
            "models/crate.bin"
        );
        assert_eq!(
            resolve_uri("models/", "../textures/0abc.png").unwrap(),
            "textures/0abc.png"
        );
        assert_eq!(
            resolve_uri("models/houses/", "../../textures/0abc.png").unwrap(),
            "textures/0abc.png"
        );
        assert_eq!(
            resolve_uri("", "textures/0abc.png").unwrap(),
            "textures/0abc.png"
        );
        assert_eq!(
            resolve_uri("models/", "a/../b/c.bin").unwrap(),
            "models/b/c.bin"
        );
        for (folder, uri) in [
            ("", "../x.png"),
            ("models/", "../../x.png"),
            ("models/", ".."),
            ("models/", "/x.png"),
            ("models/", "my crate.bin"),
        ] {
            assert!(resolve_uri(folder, uri).is_err(), "{folder} {uri}");
        }
        // The URI a model writes for a texture of the store comes back as its path.
        for (folder, path) in [
            ("models/", "textures/0abc.png"),
            ("models/houses/", "textures/0abc.jpg"),
            ("", "textures/0abc.jpg"),
        ] {
            assert_eq!(
                resolve_uri(folder, &relative_uri(folder, path)).unwrap(),
                path
            );
        }
    }

    #[test]
    fn the_files_a_model_refers_to_are_its_uris_resolved_inside_assets() {
        // The demo crate: its buffer and its image are in the file; nothing beside it.
        let crate_: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
        let (json, _) = split_glb(crate_).unwrap();
        assert_eq!(
            referred("models/crate.glb", json).unwrap(),
            Vec::<String>::new()
        );
        // Stored for the texture store at models/b.glb: its image, by its path in the store.
        let imported = crate::textures::import(crate_, &|_: &str| None, "models/b.glb").unwrap();
        assert_eq!(
            referred("models/b.glb", split_glb(&imported.model).unwrap().0).unwrap(),
            vec![
                imported
                    .textures
                    .first()
                    .map(|t| t.path.clone())
                    .unwrap_or_default()
            ]
        );
        // A .gltf beside its buffer and an image of the store: both, as written, once.
        let doc = serde_json::json!({
            "asset": {"version": "2.0"},
            "buffers": [{"uri": "house.bin", "byteLength": 44}],
            "images": [{"uri": "../../textures/0abc.png"}, {"uri": "house.bin"}]
        });
        assert_eq!(
            referred(
                "models/houses/house.gltf",
                &serde_json::to_vec(&doc).unwrap()
            )
            .unwrap(),
            ["models/houses/house.bin", "textures/0abc.png"]
        );
        // Not a glTF document, or a URI that climbs out of assets/.
        assert!(referred("models/a.glb", b"{}").is_err());
        let doc = serde_json::json!({
            "asset": {"version": "2.0"},
            "images": [{"uri": "../../outside.png"}]
        });
        let e = referred("models/a.glb", &serde_json::to_vec(&doc).unwrap()).unwrap_err();
        assert!(e.contains("../../outside.png"), "{e}");
    }

    #[test]
    fn the_json_chunk_length_is_read_from_the_header() {
        let crate_: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
        let head = &crate_[..20];
        assert_eq!(glb_json_len(head, crate_.len() as u64).unwrap(), 1240);
        assert!(glb_json_len(head, 100).is_err());
        assert!(glb_json_len(&crate_[..19], crate_.len() as u64).is_err());
        assert!(glb_json_len(b"not a glb file at all!", 30).is_err());
    }

    #[test]
    fn matrices_multiply_in_column_major_order() {
        let mut t = IDENTITY;
        t[12] = 2.0; // translate x by 2
        let mut s = IDENTITY;
        s[0] = 3.0; // scale x by 3
        // Scale first, then translate.
        assert_eq!(apply(&mul(&t, &s), [1.0, 0.0, 0.0]), [5.0, 0.0, 0.0]);
    }

    #[test]
    fn names_are_listed_and_sentences_joined() {
        assert_eq!(named_list(&[]), "");
        assert_eq!(named_list(&["a".into()]), "`a`");
        assert_eq!(named_list(&["a".into(), "b".into()]), "`a` and `b`");
        assert_eq!(
            named_list(&["a".into(), "b".into(), "c".into()]),
            "`a`, `b` and `c`"
        );
        assert_eq!(sentences(vec![None, None]), None);
        assert_eq!(sentences(Vec::new()), None);
        assert_eq!(sentences(vec![None, Some("x".into())]), Some("x".into()));
        assert_eq!(
            sentences(vec![Some("x".into()), Some("y".into())]),
            Some("x; y".into())
        );
    }
}
