//! The skins of a glTF model: the joints of every skin with their inverse bind matrices, and
//! the joints and weights of every vertex of a skinned primitive. Read by the host when it
//! measures a model ([`crate::inspect`]: the bounding box and the collision parts of a
//! skinned primitive are measured in the **bind pose**), and by the renderer's parse from the
//! stage that draws skins, from the same function.
//!
//! **What a skin is** (`docs/design/characters.md`): a list of joints (nodes of the file) and,
//! per joint, an inverse bind matrix (IBM). A vertex of a skinned primitive names up to four
//! joints and a weight for each (`JOINTS_0`, `WEIGHTS_0`; further sets are folded into the four
//! heaviest influences and the weights are renormalised). In the pose of the moment a vertex is
//! `Σ wᵢ · (IBM[i] · G[i]) · v`, with `G[i]` the model-space transform of joint `i`. In the
//! bind pose `G[i]` is the joint's rest transform, which is all this module computes
//! ([`skin_points`]). The transform of the node that shows a skinned mesh is not applied (the
//! glTF skinning rule), where a rigid primitive's is.
//!
//! **The same bits for every reader.** The bind pose is computed in `f64` plain arithmetic in a
//! fixed order of operations, as the bounds of a rigid model are ([`crate::lod::extend_bounds`]):
//! the simulation's state hash depends on a model's bounds.
//!
//! **Everything hostile is a sentence, never a panic**: the skin is refused (a sentence in
//! [`Skeleton::warnings`]) and its primitives are measured and drawn as rigid ones, as before
//! any skin was read. Refused: more than [`MAX_JOINTS`] joints, an inverse bind matrix accessor
//! of another count than the joints or not `MAT4` of `F32`, a matrix or a weight that is not a
//! finite number, `JOINTS_n` without `WEIGHTS_n` or the other way round, a set of another
//! length than the positions, a joint index the skin does not have, a chain of joints that
//! loops. A negative weight is clamped to 0 and a vertex whose weights sum to 0 goes to joint
//! 0, as the format leaves both undefined.
//!
//! The **node animations** of a file are listed here too ([`read_animations`]): their names,
//! durations and channels, and how many joints they move, for `asset.list`.

use crate::lod::Visit;
use crate::model::{IDENTITY, MAX_NODE_DEPTH, apply, check_accessor, mul, to_f64};
use gltf::Document;
use gltf::accessor::{DataType as D, Dimensions as V};
use std::collections::{BTreeMap, BTreeSet};

/// Most joints a skin may have: the size of a joint matrix palette.
pub const MAX_JOINTS: usize = 256;
/// Influences kept per vertex: the heaviest of every set of `JOINTS_n` and `WEIGHTS_n`.
pub const INFLUENCES: usize = 4;
/// Most sets of `JOINTS_n` and `WEIGHTS_n` a primitive may have; one with more has its skin
/// refused.
pub const MAX_JOINT_SETS: u32 = 8;
/// Most sets a primitive is looked at for, past [`MAX_JOINT_SETS`]: one found there makes the
/// skin refused instead of dropped.
const MAX_SCANNED_SETS: u32 = 64;
/// Most joint names a summary lists.
pub const MAX_LISTED_JOINTS: usize = 64;
/// Most characters of a node name a gear's `hides` may hold (a glTF node name).
const MAX_LISTED_NAME: usize = 128;
/// Most unnamed joints one sentence names; the rest it counts.
const MAX_NAMED_UNNAMED: usize = 10;
/// Most channels and samplers of one animation its summary reads.
pub const MAX_ANIMATION_SAMPLERS: usize = 4096;
/// Whether a matrix is the identity, as [`Skin::bind_is_rest`] asks: each element within this
/// relative tolerance of the identity's (the file gives single precision).
pub const IDENTITY_TOLERANCE: f64 = 1e-4;

/// A 4 x 4 matrix, column-major, as glTF gives them ([`crate::model::IDENTITY`]).
type Matrix = [f64; 16];

/// One skin of a glTF file: its joints and their inverse bind matrices.
#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    /// Its index in the file.
    pub index: usize,
    /// Its name in the file, when it has one.
    pub name: Option<String>,
    /// Its joints, the indices of its nodes in the file, in the order of the palette.
    pub joints: Vec<usize>,
    /// The root of the skeleton: the skin's `skeleton` node when it lies above every joint,
    /// else the nearest common ancestor of the joints; `None` when they have none (the joints
    /// resolve to the scene root, as the format says of a skin without a `skeleton`).
    pub root: Option<usize>,
    /// How many levels of joints it has below its root: 1 when no joint lies under another, 2
    /// when some do, and so on.
    pub depth: usize,
    /// The inverse bind matrix of each joint (those of [`Skin::joints`], in order): the file's,
    /// the identity for a file that gives none.
    pub inverse_bind: Vec<Matrix>,
    /// The palette of the bind pose: `IBM[j] · G_rest[j]` per joint, the matrix that takes a
    /// vertex bound to joint `j` alone to its place in the bind pose ([`skin_points`]).
    pub bind: Vec<Matrix>,
}

impl Skin {
    /// Whether the bind pose is the rest pose: every [`Skin::bind`] matrix is the identity
    /// (within [`IDENTITY_TOLERANCE`]), so the vertices of a skinned primitive are, in the bind
    /// pose, where the file has them.
    pub fn bind_is_rest(&self) -> bool {
        self.bind.iter().all(is_identity)
    }
}

/// The joints and weights of every vertex of one skinned primitive: the [`INFLUENCES`]
/// heaviest of each vertex, heaviest first, the weights summing to 1 (a vertex without a
/// weight goes to joint 0 with weight 1).
#[derive(Clone, Debug, PartialEq)]
pub struct VertexSkin {
    /// Per vertex, its joints: indices into the skin's palette.
    pub joints: Vec<[u16; INFLUENCES]>,
    /// Per vertex, the weight of each of its joints, renormalised.
    pub weights: Vec<[f64; INFLUENCES]>,
    /// The most influences (weights above 0) a vertex of the primitive has in its file, over
    /// every set, before they were folded into [`INFLUENCES`].
    pub influences: usize,
    /// How many vertices have no weight at all in the file (every weight 0 or negative): they
    /// go to joint 0 ([`crate::rig_check`] says so).
    pub unweighted: usize,
    /// How many vertices have weights, over every set, whose sum in the file is further from 1
    /// than [`WEIGHT_SUM_TOLERANCE`]: they are renormalised.
    pub off_sum: usize,
    /// How many vertices have more than [`INFLUENCES`] weights above 0 in the file: the
    /// lightest are dropped.
    pub over_four: usize,
}

/// How far the sum of a vertex's weights in its file may be from 1 before it counts in
/// [`VertexSkin::off_sum`]: a hundredth, more than the rounding of weights stored as bytes
/// (1/255 per weight).
pub const WEIGHT_SUM_TOLERANCE: f64 = 0.01;

/// What the skins of a model's file gave, read once for both of its readers ([`read`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skeleton {
    /// The skins that were read, in the order of the file (a refused one is not here).
    pub skins: Vec<Skin>,
    /// For each node that shows a primitive with a skin, that skin's index.
    node_skins: BTreeMap<usize, usize>,
    /// The vertices of each skinned primitive that was read, by the node that shows it and
    /// the primitive's index in the file.
    vertices: BTreeMap<(usize, usize), VertexSkin>,
    /// The node tree of the file.
    hierarchy: Hierarchy,
    /// The most influences a vertex has in its file, over every skinned primitive and every
    /// set, before they are folded into [`INFLUENCES`]; 0 for a model without skins.
    pub influences: usize,
    /// Every skin of the file that was refused, with the sentence that says why: its
    /// primitives are measured and drawn as rigid ones.
    pub refused: BTreeMap<usize, String>,
    /// What is wrong with the file's skins, as sentences.
    pub warnings: Vec<String>,
}

/// One skin for `asset.list`.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinSummary {
    /// Its name in the file (`None` when it has none).
    pub name: Option<String>,
    /// How many joints it declares.
    pub joints: usize,
    /// Its root, by name (`node <index>` for a node without a name); `None` when its joints
    /// have no common ancestor, and for a skin that was refused.
    pub root: Option<String>,
    /// How many levels of joints it has below its root; 0 for a skin that was refused.
    pub depth: usize,
    /// Why the skin was refused, when it was: its primitives are measured and drawn as rigid
    /// ones.
    pub refused: Option<String>,
}

/// What a model's file says of its skeleton, for `asset.list`.
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonSummary {
    /// The skins of the file, in the order of the file, those refused included.
    pub skins: Vec<SkinSummary>,
    /// The joints of the skins that were read, each once.
    pub joints: usize,
    /// The nearest common ancestor of all of them, by name; `None` when there is none.
    pub root: Option<String>,
    /// The most levels of joints a skin has below its root.
    pub depth: usize,
    /// The first [`MAX_LISTED_JOINTS`] joint names, in the order of the file (`node <index>`
    /// for a joint without a name).
    pub names: Vec<String>,
    /// The most influences a vertex has in its file; [`INFLUENCES`] are kept.
    pub influences: usize,
    /// Whether every skin's bind pose is its rest pose ([`Skin::bind_is_rest`]): the vertices
    /// are then, in the bind pose, where the file has them. False when no skin was read.
    pub bind_is_rest: bool,
    /// What is wrong with the file's skins, as sentences.
    pub warnings: Vec<String>,
}

/// One node animation of a model's file, for `asset.list`.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationSummary {
    /// Its name in the file (`animation <index>` when it has none).
    pub name: String,
    /// Its duration in seconds: the last key of the samplers that could be read (0 when none
    /// could). A sampler that cannot be read is left out, as the renderer leaves its channel
    /// out and says so.
    pub duration_s: f64,
    /// How many channels it has.
    pub channels: usize,
    /// How many joints of the model's skins its channels move.
    pub joints: usize,
    /// Whether the file says it loops (`extras.gamecraft.loop`): what `anim.play` lets it do
    /// by default, and what loops a play of the model's nodes.
    pub looped: bool,
    /// What the file says of the clip's blend (`extras.gamecraft.blend_s`, seconds): over how
    /// long a play of it blends in over what shows under it on the same node
    /// (`docs/design/clips.md`, *Looping clips and blends*). `None` where it says nothing: the
    /// engine's own time then.
    pub blend_s: Option<f64>,
    /// What the file says of it as a get-up (`extras.gamecraft.interruptible_s` and
    /// `weight_bearing_s`, [`GetUpInfo`]): `None` for a clip that is not named a get-up
    /// ([`get_up_clip`]).
    pub get_up: Option<GetUpInfo>,
    /// When its left hand holds which part of a weapon the body reloads
    /// (`extras.gamecraft.left_hand`, [`clip_hands_of`]); empty where the file says nothing.
    pub left_hand: Vec<HandSpan>,
    /// What it is as a fall ([`crate::clip_falls`]): `None` for a clip that is none.
    pub fall: Option<gamecraft_world::ClipFall>,
}

/// How a body lies when a get-up clip starts ([`get_up_clip`]): face down or on its side
/// (`Prone`), or on its back (`Supine`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lying {
    /// Face down, or on its side: how the engine's own fall lays a body at health 0.
    Prone,
    /// On its back.
    Supine,
}

impl Lying {
    /// Its name in `asset.list` and in a pack's files.
    pub fn name(self) -> &'static str {
        match self {
            Lying::Prone => "prone",
            Lying::Supine => "supine",
        }
    }
}

/// The clips a character's file names its get-ups by (`docs/design/animation.md`, *Down and
/// alive, and getting up*): the clip, and how the body lies when it starts.
pub const GET_UP_CLIPS: [(&str, Lying); 2] =
    [("get_up", Lying::Prone), ("get_up_supine", Lying::Supine)];

/// Whether the clip `name` is a get-up, and from how it starts ([`GET_UP_CLIPS`]); the name
/// as the file gives it, trimmed.
pub fn get_up_clip(name: &str) -> Option<Lying> {
    GET_UP_CLIPS
        .iter()
        .find(|(id, _)| *id == name.trim())
        .map(|(_, lying)| *lying)
}

/// The moments of a get-up clip, seconds from its start (`docs/design/animation.md`, *Down
/// and alive, and getting up*): from when an action may cut it short, and from when the body
/// bears its own weight again. What a file says in the clip's `extras.gamecraft`, or a recipe
/// of a clip list beside a model; `None` where neither says: the clip's length then (the
/// moment is its end). A value of another kind than a number from 0 is as good as one that is
/// absent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moments {
    /// `interruptible_s`: from when what the character does may cut the get-up short.
    pub interruptible_s: Option<f64>,
    /// `weight_bearing_s`: from when the feet are put on the ground and a weapon is held.
    pub weight_bearing_s: Option<f64>,
}

/// What `asset.list` says of a clip that is a get-up ([`get_up_clip`]): how the body lies when
/// it starts and its two moments ([`Moments`]), as the file says them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetUpInfo {
    /// How the body lies when the clip starts.
    pub from: Lying,
    /// From when an action may cut it short; `None` where the file says nothing.
    pub interruptible_s: Option<f64>,
    /// From when the body bears its own weight again; `None` where the file says nothing.
    pub weight_bearing_s: Option<f64>,
}

impl GetUpInfo {
    /// What is said of the clip `name` with the moments `said` ([`ClipExtras::get_up`]):
    /// `None` for a clip that is not named a get-up.
    pub fn of(name: &str, said: Moments) -> Option<GetUpInfo> {
        get_up_clip(name).map(|from| GetUpInfo {
            from,
            interruptible_s: said.interruptible_s,
            weight_bearing_s: said.weight_bearing_s,
        })
    }

    /// The JSON of `asset.list`: `from` (`prone` or `supine`) and the two moments, null where
    /// the file says nothing.
    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "from": self.from.name(),
            "interruptible_s": self.interruptible_s,
            "weight_bearing_s": self.weight_bearing_s,
        })
    }
}

/// The node tree of a file: each node's parent (the last node that lists it, as the
/// renderer's rig reads it) and its local transform in `f64`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Hierarchy {
    parents: Vec<Option<usize>>,
    local: Vec<Matrix>,
}

impl Hierarchy {
    fn of(nodes: &[gltf::Node<'_>]) -> Hierarchy {
        let mut parents = vec![None; nodes.len()];
        for node in nodes {
            for c in node.children() {
                if let Some(p) = parents.get_mut(c.index()) {
                    *p = Some(node.index());
                }
            }
        }
        Hierarchy {
            parents,
            local: nodes
                .iter()
                .map(|n| to_f64(&n.transform().matrix()))
                .collect(),
        }
    }

    fn parent(&self, node: usize) -> Option<usize> {
        self.parents
            .get(node)
            .copied()
            .flatten()
            .filter(|&p| p < self.parents.len())
    }

    /// The chain from `node` up to its root, `node` first. `Err` when the chain loops or is
    /// deeper than a scene is walked ([`MAX_NODE_DEPTH`]).
    fn chain(&self, node: usize) -> Result<Vec<usize>, String> {
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut at = Some(node);
        while let Some(k) = at {
            if !seen.insert(k) {
                return Err(format!(
                    "its joint node {node} lies in a loop of the node tree"
                ));
            }
            if chain.len() > MAX_NODE_DEPTH.saturating_add(1) {
                return Err(format!(
                    "its joint node {node} lies more than {MAX_NODE_DEPTH} nodes below the root"
                ));
            }
            chain.push(k);
            at = self.parent(k);
        }
        Ok(chain)
    }

    /// Whether `above` is `node` or lies above it.
    fn above(&self, above: usize, node: usize) -> bool {
        let mut at = Some(node);
        for _ in 0..=MAX_NODE_DEPTH.saturating_add(2) {
            match at {
                Some(k) if k == above => return true,
                Some(k) => at = self.parent(k),
                None => return false,
            }
        }
        false
    }

    /// The model-space transform of each node of `of`: the products of its chain from the root
    /// down, each `parent · local` as the walk over the scene computes them
    /// ([`crate::lod::walk`]), so both readers agree to the bit. `Err` says why a chain
    /// cannot be followed.
    fn globals(&self, of: &[usize]) -> Result<Vec<Matrix>, String> {
        let mut out = vec![IDENTITY; self.parents.len()];
        let mut done = vec![false; self.parents.len()];
        for &j in of {
            let chain = self.chain(j)?;
            for &k in chain.iter().rev() {
                if done.get(k) == Some(&true) {
                    continue;
                }
                let own = self.local.get(k).copied().unwrap_or(IDENTITY);
                let above = self.parent(k).and_then(|p| out.get(p).copied());
                let world = mul(above.as_ref().unwrap_or(&IDENTITY), &own);
                if let Some(slot) = out.get_mut(k) {
                    *slot = world;
                }
                if let Some(was) = done.get_mut(k) {
                    *was = true;
                }
            }
        }
        Ok(out)
    }

    /// The nearest common ancestor of the nodes `of`: the first, from the first node upwards,
    /// that is or lies above every one of them. `None` when there is none, or when a chain
    /// cannot be followed.
    fn common_ancestor(&self, of: &[usize]) -> Option<usize> {
        let first = self.chain(*of.first()?).ok()?;
        first
            .iter()
            .copied()
            .find(|&c| of.iter().all(|&n| self.above(c, n)))
    }
}

/// Reads the skins of `document` over the primitives `visits` reach (the walk over a model's
/// scene and its collider nodes, [`crate::lod::walk`]): each skin's joints, root and inverse
/// bind matrices, and the joints and weights of every vertex of a primitive that a node with
/// a skin shows. `data` gives the bytes of a buffer. Never fails: what is broken is a
/// sentence in [`Skeleton::warnings`] and [`Skeleton::refused`], and the skin's primitives
/// are rigid ones.
pub fn read<'a, 's, F>(document: &'a Document, visits: &[Visit<'a>], data: &F) -> Skeleton
where
    F: Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    use gltf::Semantic;
    let nodes: Vec<gltf::Node<'a>> = document.nodes().collect();
    let mut out = Skeleton {
        hierarchy: Hierarchy::of(&nodes),
        ..Skeleton::default()
    };
    let get = |b: gltf::Buffer<'a>| data(b);
    for skin in document.skins() {
        let index = skin.index();
        match read_skin(&skin, &nodes, &out.hierarchy, &get, &mut out.warnings) {
            Ok(skin) => out.skins.push(skin),
            Err(why) => {
                out.refused
                    .insert(index, refused_sentence(index, skin.name(), &why));
            }
        }
    }
    for visit in visits {
        let node = visit.node;
        let Some(skin) = nodes.get(node).and_then(|n| n.skin()) else {
            continue;
        };
        let index = skin.index();
        if out.refused.contains_key(&index) {
            continue;
        }
        out.node_skins.entry(node).or_insert(index);
        let key = (node, visit.primitive.index());
        if out.vertices.contains_key(&key) {
            continue;
        }
        let Some(positions) = visit.primitive.get(&Semantic::Positions) else {
            continue;
        };
        // A primitive without joints and weights is a rigid one, as any primitive of a node
        // without a skin; one with only weights is refused by `check_attributes`.
        if visit.primitive.get(&Semantic::Joints(0)).is_none()
            && visit.primitive.get(&Semantic::Weights(0)).is_none()
        {
            continue;
        }
        let Some(skin) = out.skins.iter().find(|s| s.index == index) else {
            continue;
        };
        let named = skin.name.clone();
        match read_vertex_skin(&visit.primitive, skin, positions.count(), &get) {
            Ok(vertices) => {
                out.influences = out.influences.max(vertices.influences);
                out.vertices.insert(key, vertices);
            }
            Err(why) => refuse(&mut out, index, named.as_deref(), &why),
        }
    }
    out
}

/// The sentence that refuses a skin.
fn refused_sentence(index: usize, name: Option<&str>, why: &str) -> String {
    format!(
        "skin {index}{} is refused, so the primitives it skins are measured and drawn as rigid \
         ones: {why}",
        named(name)
    )
}

/// ` (`name`)` for a name, nothing without one.
fn named(name: Option<&str>) -> String {
    name.filter(|n| !n.is_empty())
        .map(|n| format!(" (`{n}`)"))
        .unwrap_or_default()
}

/// Refuses the skin `index`: it is no longer read, and the vertices read for it are dropped.
fn refuse(out: &mut Skeleton, index: usize, name: Option<&str>, why: &str) {
    out.refused
        .insert(index, refused_sentence(index, name, why));
    out.skins.retain(|s| s.index != index);
    out.node_skins.retain(|_, skin| *skin != index);
    out.vertices
        .retain(|(node, _), _| out.node_skins.contains_key(node));
    out.influences = out
        .vertices
        .values()
        .map(|v| v.influences)
        .max()
        .unwrap_or(0);
}

/// Reads one skin: its joints, its inverse bind matrices, its root and its bind pose. A
/// `skeleton` node that is not above every joint is a sentence in `warnings`, and the joints'
/// common ancestor is the root. `Err` says why the skin is refused.
fn read_skin<'a, 's, F>(
    skin: &gltf::Skin<'a>,
    nodes: &[gltf::Node<'_>],
    hierarchy: &Hierarchy,
    get: &F,
    warnings: &mut Vec<String>,
) -> Result<Skin, String>
where
    F: Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    let index = skin.index();
    let joints: Vec<usize> = skin.joints().map(|n| n.index()).collect();
    if joints.is_empty() {
        return Err("it has no joints".into());
    }
    if joints.len() > MAX_JOINTS {
        return Err(format!(
            "it has {} joints, more than the {MAX_JOINTS} a skin may have",
            joints.len()
        ));
    }
    let globals = hierarchy.globals(&joints)?;
    let mut inverse_bind = vec![IDENTITY; joints.len()];
    if let Some(accessor) = skin.inverse_bind_matrices() {
        check_accessor(&accessor, "inverse bind matrix", &[V::Mat4], &[D::F32])?;
        if accessor.count() != joints.len() {
            return Err(format!(
                "its inverse bind matrix accessor {} holds {} matrices where the skin has {} \
                 joints; a skin has one per joint",
                accessor.index(),
                accessor.count(),
                joints.len()
            ));
        }
        // Checked by `check_accessor`, so the reader cannot panic.
        let Some(mut matrices) = gltf::accessor::Iter::<[[f32; 4]; 4]>::new(accessor, get) else {
            return Err("its inverse bind matrices lie in a buffer that could not be read".into());
        };
        for (slot, m) in inverse_bind
            .iter_mut()
            .zip(matrices.by_ref().take(joints.len()))
        {
            *slot = to_f64(&m);
        }
    }
    for (j, m) in inverse_bind.iter().enumerate() {
        if !m.iter().all(|v| v.is_finite()) {
            return Err(format!(
                "the inverse bind matrix of its joint {j} ({}) is not made of finite numbers",
                node_label(nodes, joints.get(j).copied().unwrap_or(0))
            ));
        }
    }
    // The root: the skin's `skeleton` when it lies above every joint, else the joints' nearest
    // common ancestor.
    let common = hierarchy.common_ancestor(&joints);
    let root = match skin.skeleton() {
        Some(declared) if joints.iter().all(|&j| hierarchy.above(declared.index(), j)) => {
            Some(declared.index())
        }
        Some(declared) => {
            warnings.push(format!(
                "skin {index}{}: its `skeleton` names {}, which is not above every joint; \
                 {}",
                named(skin.name()),
                node_label(nodes, declared.index()),
                match common {
                    Some(c) => format!(
                        "its joints' common ancestor, {}, is the root",
                        node_label(nodes, c)
                    ),
                    None =>
                        "its joints have no common ancestor, so the skin has no root".to_string(),
                }
            ));
            common
        }
        None => common,
    };
    let set: BTreeSet<usize> = joints.iter().copied().collect();
    let mut depth = 0usize;
    for &j in &joints {
        let levels = hierarchy
            .chain(j)?
            .iter()
            .filter(|k| set.contains(*k))
            .count();
        depth = depth.max(levels);
    }
    let bind: Vec<Matrix> = joints
        .iter()
        .enumerate()
        .map(|(j, &node)| {
            let g = globals.get(node).copied().unwrap_or(IDENTITY);
            mul(inverse_bind.get(j).unwrap_or(&IDENTITY), &g)
        })
        .collect();
    Ok(Skin {
        index,
        name: skin.name().filter(|n| !n.is_empty()).map(str::to_string),
        joints,
        root,
        depth,
        inverse_bind,
        bind,
    })
}

/// How a sentence names a node: `node 7 (`name`)`, or `node 7` without a name.
fn node_label(nodes: &[gltf::Node<'_>], index: usize) -> String {
    format!(
        "node {index}{}",
        named(nodes.get(index).and_then(|n| n.name()))
    )
}

/// Whether `m` is the identity, within [`IDENTITY_TOLERANCE`].
pub(crate) fn is_identity(m: &Matrix) -> bool {
    IDENTITY
        .iter()
        .zip(m.iter())
        .all(|(&i, &v)| (v - i).abs() <= IDENTITY_TOLERANCE * i.abs().max(1.0))
}

impl Skeleton {
    /// The skin and the vertices of the primitive `primitive` of the file, shown by the node
    /// `node`: `Some` when the node has a skin that was read and the primitive is skinned;
    /// `None` for a rigid primitive, a primitive without joints and weights, or one whose
    /// skin was refused.
    pub fn vertices_of(&self, node: usize, primitive: usize) -> Option<(&Skin, &VertexSkin)> {
        let skin = self.skins.get(self.node_skins.get(&node).copied()?)?;
        let vertices = self.vertices.get(&(node, primitive))?;
        Some((skin, vertices))
    }

    /// Every skinned primitive that was read: the node that shows it, the primitive's index
    /// in the file, the index of its skin in the file and its vertices, in a stable order.
    pub fn primitives(&self) -> impl Iterator<Item = (usize, usize, usize, &VertexSkin)> + '_ {
        self.vertices
            .iter()
            .filter_map(|(&(node, primitive), vertices)| {
                let skin = self.node_skins.get(&node).copied()?;
                Some((node, primitive, skin, vertices))
            })
    }

    /// The palette rows of the skin whose index in the file is `skin` that a vertex of one of
    /// its primitives uses with a weight above 0 (after the four heaviest are kept).
    pub fn weighted_joints(&self, skin: usize) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        for (_, _, of, vertices) in self.primitives() {
            if of != skin {
                continue;
            }
            for (js, ws) in vertices.joints.iter().zip(&vertices.weights) {
                for (j, w) in js.iter().zip(ws.iter()) {
                    if *w > 0.0 {
                        out.insert(usize::from(*j));
                    }
                }
            }
        }
        out
    }

    /// The parent of the node `node` in the file's node tree (the last node that lists it);
    /// `None` for a root or a node the file does not have.
    pub fn parent_of(&self, node: usize) -> Option<usize> {
        self.hierarchy.parent(node)
    }

    /// The bind-pose positions of the vertices `positions` of the primitive `primitive` shown
    /// by the node `node` ([`skin_points`]) when it is skinned ([`Self::vertices_of`]).
    pub fn points_of<'a>(
        &'a self,
        node: usize,
        primitive: usize,
        positions: &'a [[f32; 3]],
    ) -> Option<impl Iterator<Item = [f64; 3]> + 'a> {
        let (skin, vertices) = self.vertices_of(node, primitive)?;
        Some(skin_points(
            &skin.bind,
            &vertices.joints,
            &vertices.weights,
            positions,
        ))
    }

    /// What a summary says of the skeleton, for `asset.list` ([`SkeletonSummary`]).
    pub fn summary(&self, document: &Document) -> SkeletonSummary {
        let nodes: Vec<gltf::Node<'_>> = document.nodes().collect();
        let name_of = |at: usize| {
            nodes
                .get(at)
                .and_then(|n| n.name())
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("node {at}"))
        };
        let skins: Vec<SkinSummary> = document
            .skins()
            .map(|skin| {
                let read = self.skins.iter().find(|s| s.index == skin.index());
                SkinSummary {
                    name: skin.name().filter(|n| !n.is_empty()).map(str::to_string),
                    joints: skin.joints().count(),
                    root: read.and_then(|s| s.root).map(&name_of),
                    depth: read.map_or(0, |s| s.depth),
                    refused: self.refused.get(&skin.index()).cloned(),
                }
            })
            .collect();
        let all: Vec<usize> = self
            .skins
            .iter()
            .flat_map(|s| s.joints.iter().copied())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let unnamed: Vec<String> = all
            .iter()
            .filter(|&&j| {
                nodes
                    .get(j)
                    .and_then(|n| n.name())
                    .is_none_or(str::is_empty)
            })
            .map(|&j| format!("`{}`", name_of(j)))
            .collect();
        // A refused skin is said with the skeleton, as it is in the model's warnings.
        let mut warnings: Vec<String> = self
            .warnings
            .iter()
            .cloned()
            .chain(self.refused.values().cloned())
            .collect();
        if !unnamed.is_empty() {
            let listed: Vec<String> = unnamed.iter().take(MAX_NAMED_UNNAMED).cloned().collect();
            let more = unnamed.len().saturating_sub(MAX_NAMED_UNNAMED);
            let and_more = if more > 0 {
                format!(", and {more} more")
            } else {
                String::new()
            };
            warnings.push(format!(
                "{} of the model's joints {} no name ({}{and_more}); name {} in the modelling \
                 tool, as sockets, clips and poses refer to a joint by its name",
                if unnamed.len() == 1 {
                    "one".to_string()
                } else {
                    unnamed.len().to_string()
                },
                if unnamed.len() == 1 { "has" } else { "have" },
                listed.join(", "),
                if unnamed.len() == 1 { "it" } else { "them" }
            ));
        }
        SkeletonSummary {
            skins,
            joints: all.len(),
            root: self.hierarchy.common_ancestor(&all).map(&name_of),
            depth: self.skins.iter().map(|s| s.depth).max().unwrap_or(0),
            names: all
                .iter()
                .take(MAX_LISTED_JOINTS)
                .map(|&j| name_of(j))
                .collect(),
            influences: self.influences,
            bind_is_rest: !self.skins.is_empty() && self.skins.iter().all(Skin::bind_is_rest),
            warnings,
        }
    }
}

/// The vertices of a skinned primitive in the bind pose, one by one: for each
/// `Σ wᵢ · (IBM[i] · G_rest[i]) · v` over its [`INFLUENCES`] influences, in `f64` plain
/// arithmetic in a fixed order of operations (every influence is applied, a zero weight
/// included, so every reader has the same bits). `bind` is the skin's [`Skin::bind`]. Nothing
/// is allocated: a model may have millions of vertices.
pub fn skin_points<'a>(
    bind: &'a [Matrix],
    joints: &'a [[u16; INFLUENCES]],
    weights: &'a [[f64; INFLUENCES]],
    positions: &'a [[f32; 3]],
) -> impl Iterator<Item = [f64; 3]> + 'a {
    joints
        .iter()
        .zip(weights.iter().zip(positions.iter()))
        .map(|(js, (ws, v))| {
            let p = v.map(f64::from);
            let mut sum = [0.0; 3];
            for (j, w) in js.iter().zip(ws.iter()) {
                let m = bind.get(usize::from(*j)).copied().unwrap_or(IDENTITY);
                let q = apply(&m, p);
                for k in 0..3 {
                    if let (Some(s), Some(&qk)) = (sum.get_mut(k), q.get(k)) {
                        *s += w * qk;
                    }
                }
            }
            sum
        })
}

/// Checks the accessors of a primitive that a reader of its skin reads: `JOINTS_n` and
/// `WEIGHTS_n` for every set, both or neither, each a `VEC4`, of unsigned bytes or shorts for
/// the joints and of unsigned bytes, shorts or floats for the weights, with as many elements
/// as the primitive has positions ([`check_accessor`] does the rest). An error names the
/// accessor, what is wrong with it and the nearest valid value.
pub fn check_attributes(p: &gltf::Primitive, positions: usize) -> Result<(), String> {
    use gltf::Semantic;
    for set in 0..MAX_JOINT_SETS {
        let (joints, weights) = (
            p.get(&Semantic::Joints(set)),
            p.get(&Semantic::Weights(set)),
        );
        if joints.is_none() && weights.is_none() {
            // The sets start at 0 and have no gaps: one further on is refused, not dropped.
            return (1..MAX_SCANNED_SETS.saturating_sub(set))
                .find_map(|beyond| {
                    let n = set + beyond;
                    (p.get(&Semantic::Joints(n)).is_some()
                        || p.get(&Semantic::Weights(n)).is_some())
                    .then_some(n)
                })
            .map_or(Ok(()), |n| {
                Err(format!(
                    "a primitive has `JOINTS_{n}` (or `WEIGHTS_{n}`) without `JOINTS_{set}` and \
                     `WEIGHTS_{set}`; the sets start at 0 and have no gaps"
                ))
            });
        }
        let (joints, weights) = match (joints, weights) {
            (Some(j), Some(w)) => (j, w),
            (Some(_), None) => {
                return Err(format!(
                    "a primitive has `JOINTS_{set}` without `WEIGHTS_{set}`; give each vertex \
                     both"
                ));
            }
            (None, Some(_)) => {
                return Err(format!(
                    "a primitive has `WEIGHTS_{set}` without `JOINTS_{set}`; give each vertex \
                     both"
                ));
            }
            (None, None) => continue,
        };
        check_accessor(
            &joints,
            &format!("JOINTS_{set}"),
            &[V::Vec4],
            &[D::U8, D::U16],
        )?;
        check_accessor(
            &weights,
            &format!("WEIGHTS_{set}"),
            &[V::Vec4],
            &[D::U8, D::U16, D::F32],
        )?;
        for (accessor, name) in [
            (&joints, format!("JOINTS_{set}")),
            (&weights, format!("WEIGHTS_{set}")),
        ] {
            if accessor.count() != positions {
                return Err(format!(
                    "the {name} accessor {} holds {} elements where the primitive has {positions} \
                     vertices; one per vertex",
                    accessor.index(),
                    accessor.count()
                ));
            }
        }
    }
    // A primitive with more sets than are read is refused: the sets beyond would be dropped
    // silently otherwise.
    if p.get(&Semantic::Joints(MAX_JOINT_SETS)).is_some()
        || p.get(&Semantic::Weights(MAX_JOINT_SETS)).is_some()
    {
        return Err(format!(
            "a primitive has more than {MAX_JOINT_SETS} sets of JOINTS_n and WEIGHTS_n; at most \
             {MAX_JOINT_SETS} are read"
        ));
    }
    Ok(())
}

/// The influences of one vertex of every set, as they are read.
type Raw = [(u16, f64); INFLUENCES * MAX_JOINT_SETS as usize];

/// Reads the joints and weights of every vertex of the primitive `p`, skinned by `skin`:
/// every set's four influences folded into the [`INFLUENCES`] heaviest, the weights
/// renormalised. `Err` says why the skin is refused.
fn read_vertex_skin<'a, 's, F>(
    p: &gltf::Primitive<'a>,
    skin: &Skin,
    positions: usize,
    get: &F,
) -> Result<VertexSkin, String>
where
    F: Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    use gltf::Semantic;
    check_attributes(p, positions)?;
    let joint_count = skin.joints.len();
    let blank = (
        [(0u16, 0.0f64); INFLUENCES * MAX_JOINT_SETS as usize],
        0usize,
    );
    let mut raw: Vec<(Raw, usize)> = vec![blank; positions];
    // The joints of every vertex of one set, as `u16`; `None` when the type is not allowed
    // (refused by `check_attributes`) or the buffer could not be read.
    let read_joints = |a: gltf::Accessor<'a>| -> Option<Vec<u16>> {
        let it = |t: gltf::Accessor<'a>| gltf::accessor::Iter::<[u16; 4]>::new(t, get);
        match a.data_type() {
            D::U8 => gltf::accessor::Iter::<[u8; 4]>::new(a, get)
                .map(|xs| xs.flatten().map(u16::from).collect()),
            D::U16 => it(a).map(|xs| xs.flatten().collect()),
            _ => None,
        }
    };
    // The weights of every vertex of one set, as `f64`: unsigned weights are normalised.
    let read_weights = |a: gltf::Accessor<'a>| -> Option<Vec<f64>> {
        match a.data_type() {
            D::U8 => gltf::accessor::Iter::<[u8; 4]>::new(a, get).map(|xs| {
                xs.flatten()
                    .map(|v| f64::from(v) / f64::from(u8::MAX))
                    .collect()
            }),
            D::U16 => gltf::accessor::Iter::<[u16; 4]>::new(a, get).map(|xs| {
                xs.flatten()
                    .map(|v| f64::from(v) / f64::from(u16::MAX))
                    .collect()
            }),
            D::F32 => gltf::accessor::Iter::<[f32; 4]>::new(a, get)
                .map(|xs| xs.flatten().map(f64::from).collect()),
            _ => None,
        }
    };
    for set in 0..MAX_JOINT_SETS {
        let (Some(joint_accessor), Some(weight_accessor)) = (
            p.get(&Semantic::Joints(set)),
            p.get(&Semantic::Weights(set)),
        ) else {
            break;
        };
        let (Some(joints), Some(weights)) =
            (read_joints(joint_accessor), read_weights(weight_accessor))
        else {
            return Err(format!(
                "its `JOINTS_{set}` and `WEIGHTS_{set}` lie in a buffer that could not be read"
            ));
        };
        for (v, (js, ws)) in joints
            .as_chunks::<INFLUENCES>()
            .0
            .iter()
            .zip(weights.as_chunks::<INFLUENCES>().0)
            .enumerate()
        {
            let Some((slot, used)) = raw.get_mut(v) else {
                break;
            };
            for k in 0..INFLUENCES {
                let (Some(&j), Some(&w)) = (js.get(k), ws.get(k)) else {
                    continue;
                };
                let j = usize::from(j);
                if j >= joint_count {
                    return Err(format!(
                        "its `JOINTS_{set}` names joint {j} of vertex {v} where the skin has \
                         {joint_count} joints (0 to {})",
                        joint_count.saturating_sub(1)
                    ));
                }
                if !w.is_finite() {
                    return Err(format!(
                        "its `WEIGHTS_{set}` of vertex {v} is not a finite number ({w})"
                    ));
                }
                // A negative weight is clamped to 0.
                if let Some(place) = slot.get_mut(*used) {
                    *place = (j as u16, w.max(0.0));
                    *used += 1;
                }
            }
        }
    }
    let mut out = VertexSkin {
        joints: Vec::with_capacity(positions),
        weights: Vec::with_capacity(positions),
        influences: 0,
        unweighted: 0,
        off_sum: 0,
        over_four: 0,
    };
    let mut most = 0usize;
    for (v, (raw, used)) in raw.into_iter().enumerate() {
        // What the file gives, before the four heaviest are kept: more than four says the
        // rest was dropped.
        let given = raw.iter().take(used).filter(|&&(_, w)| w > 0.0).count();
        most = most.max(given);
        let raw_sum: f64 = raw.iter().take(used).map(|&(_, w)| w.max(0.0)).sum();
        if given == 0 {
            out.unweighted = out.unweighted.saturating_add(1);
        } else if (raw_sum - 1.0).abs() > WEIGHT_SUM_TOLERANCE {
            out.off_sum = out.off_sum.saturating_add(1);
        }
        if given > INFLUENCES {
            out.over_four = out.over_four.saturating_add(1);
        }
        let kept = fold(&raw, used);
        let sum: f64 = kept.iter().map(|&(_, w)| w).sum();
        if !sum.is_finite() {
            return Err(format!(
                "the weights of its vertex {v} sum to a number that is not finite ({sum})"
            ));
        }
        let mut js = [0u16; INFLUENCES];
        let mut ws = [0.0; INFLUENCES];
        if sum <= 0.0 {
            // A vertex without a weight goes to joint 0.
            ws[0] = 1.0;
        } else {
            for (i, &(j, w)) in kept.iter().enumerate() {
                if let (Some(slot), Some(weight)) = (js.get_mut(i), ws.get_mut(i)) {
                    *slot = j;
                    *weight = w / sum;
                }
            }
        }
        out.joints.push(js);
        out.weights.push(ws);
    }
    out.influences = most;
    Ok(out)
}

/// The [`INFLUENCES`] heaviest of the first `used` influences of `raw`, heaviest first; among
/// equals the one the file gives first. An influence without a weight (0, or negative before
/// the clamp) is none and is left out.
fn fold(raw: &Raw, used: usize) -> Vec<(u16, f64)> {
    let mut kept: Vec<(u16, f64)> = Vec::with_capacity(INFLUENCES);
    for &(j, w) in raw.iter().take(used.min(raw.len())) {
        if w <= 0.0 {
            continue;
        }
        let at = kept.iter().position(|&(_, k)| k < w);
        match at {
            Some(at) => {
                kept.insert(at, (j, w));
                kept.truncate(INFLUENCES);
            }
            None if kept.len() < INFLUENCES => kept.push((j, w)),
            None => {}
        }
    }
    kept
}

/// The node animations of `document`, for `asset.list`: the name, the duration (the last key
/// of the samplers that could be read) and the channels of each, and how many joints of the
/// model's skins its channels move. Nothing here fails: a sampler that cannot be read is left
/// out of the duration.
pub fn read_animations<'a, 's, F>(document: &'a Document, data: &F) -> Vec<AnimationSummary>
where
    F: Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    let joints: BTreeSet<usize> = document
        .skins()
        .flat_map(|s| s.joints().map(|n| n.index()))
        .collect();
    document
        .animations()
        .enumerate()
        .map(|(index, a)| {
            let name = a.name().unwrap_or_default().trim();
            let channels = a.channels().count();
            let moved: BTreeSet<usize> = a
                .channels()
                .take(MAX_ANIMATION_SAMPLERS)
                .map(|c| c.target().node().index())
                .collect();
            let mut duration = 0.0f64;
            for sampler in a.samplers().take(MAX_ANIMATION_SAMPLERS) {
                let input = sampler.input();
                if check_accessor(&input, "animation time", &[V::Scalar], &[D::F32]).is_err() {
                    continue;
                }
                let count = input.count();
                let Some(times) = gltf::accessor::Iter::<f32>::new(input, data) else {
                    continue;
                };
                for t in times.take(count) {
                    let t = f64::from(t);
                    if t.is_finite() && t > duration {
                        duration = t;
                    }
                }
            }
            AnimationSummary {
                name: if name.is_empty() {
                    format!("animation {index}")
                } else {
                    name.to_string()
                },
                duration_s: duration,
                channels,
                joints: moved.iter().filter(|j| joints.contains(*j)).count(),
                looped: false,
                blend_s: None,
                get_up: None,
                left_hand: Vec::new(),
                fall: None,
            }
        })
        .collect()
}

/// Says of each animation in `animations` whether it loops and how long it blends, as
/// [`ModelSummary::animations`] lists them: what `extras.gamecraft` declares of the clip of
/// that name ([`clip_extras_of`]).
pub fn mark_loops(animations: &mut [AnimationSummary], root: &serde_json::Value) {
    let said = clip_extras_of(root);
    let (mut hands, _) = clip_hands_of(root);
    for a in animations {
        let of = said
            .iter()
            .find(|(name, _)| name == &a.name)
            .map(|(_, said)| *said);
        a.looped = of.and_then(|said| said.looped).unwrap_or(false);
        a.blend_s = of.and_then(|said| said.blend_s);
        a.get_up = of.and_then(|said| GetUpInfo::of(&a.name, said.get_up));
        a.left_hand = hands.remove(&a.name).unwrap_or_default();
    }
}

/// What the file says of a clip in `extras.gamecraft` (`docs/design/animation.md`, *The
/// file*, and `docs/design/clips.md`, *Looping clips and blends*): the speed a moving clip
/// was captured at, whether it loops, how long a play of it blends in, and the moments of a
/// get-up. A value of another kind than the format asks (`speed_mps` a number above 0,
/// `blend_s` one from 0, `loop` true or false, the moments numbers from 0) is as good as one
/// that is absent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipExtras {
    /// `speed_mps`: the speed the clip was captured at, metres per second.
    pub speed_mps: Option<f64>,
    /// `loop`: whether the clip loops.
    pub looped: Option<bool>,
    /// `blend_s`: over how many seconds a play of the clip blends in over what shows under
    /// it on the same node.
    pub blend_s: Option<f64>,
    /// `interruptible_s` and `weight_bearing_s`: the moments of a get-up, read whatever the
    /// clip is named (which clips are get-ups is [`get_up_clip`]).
    pub get_up: Moments,
}

/// What the file says of each of its animations in `extras.gamecraft`
/// ([`ClipExtras`]), in the file's order, each with the animation's name as the readers give
/// it (its own, else `animation <index>`); a file whose JSON cannot be read says nothing.
pub fn clip_extras(json: &[u8]) -> Vec<(String, ClipExtras)> {
    serde_json::from_slice::<serde_json::Value>(json)
        .map(|root| clip_extras_of(&root))
        .unwrap_or_default()
}

/// Most spans of a clip's `left_hand` that are read ([`clip_hands_of`]).
pub const MAX_HAND_SPANS: usize = 32;

/// What the left hand of a body holds of the weapon it reloads, by the name a clip gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandOn {
    /// The handguard, as while nothing is reloaded.
    Handguard,
    /// The magazine: it is where the hand is, or the hand where the weapon's clip has it.
    Magazine,
    /// The charging handle.
    ChargingHandle,
}

impl HandOn {
    /// Every one, in the order a message lists them.
    pub const ALL: [HandOn; 3] = [HandOn::Handguard, HandOn::Magazine, HandOn::ChargingHandle];

    /// Its name in a clip's extras.
    pub fn name(self) -> &'static str {
        match self {
            HandOn::Handguard => "handguard",
            HandOn::Magazine => "magazine",
            HandOn::ChargingHandle => "charging_handle",
        }
    }
}

/// A stretch of a clip in which the left hand holds a part of the weapon
/// (`extras.gamecraft.left_hand` of the clip; `docs/design/held-weapon.md`, *A reload the body
/// plays*).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandSpan {
    /// What it holds.
    pub on: HandOn,
    /// From when, seconds from the clip's start.
    pub from_s: f64,
    /// Until when, after `from_s`.
    pub to_s: f64,
}

impl HandSpan {
    /// The span as a clip's extras and `asset.list` have it.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"on": self.on.name(), "from_s": self.from_s, "to_s": self.to_s})
    }
}

/// The spans of a `left_hand` (a list of `{"on": "magazine", "from_s": 0.4, "to_s": 1.2}`), and
/// a sentence for each that is not one, which is left out.
pub fn hand_spans(value: &serde_json::Value) -> (Vec<HandSpan>, Vec<String>) {
    let Some(list) = value.as_array() else {
        let why = "`left_hand` is not a list of {on, from_s, to_s}".to_string();
        return (Vec::new(), vec![why]);
    };
    let mut spans = Vec::new();
    let mut said = Vec::new();
    if list.len() > MAX_HAND_SPANS {
        said.push(format!(
            "`left_hand` has {} spans; at most {MAX_HAND_SPANS} are read",
            list.len()
        ));
    }
    for (i, span) in list.iter().take(MAX_HAND_SPANS).enumerate() {
        let on = span
            .get("on")
            .and_then(|v| v.as_str())
            .and_then(|on| HandOn::ALL.into_iter().find(|h| h.name() == on));
        let time = |key: &str| moment(span.get(key));
        match (on, time("from_s"), time("to_s")) {
            (Some(on), Some(from_s), Some(to_s)) if to_s > from_s => {
                spans.push(HandSpan { on, from_s, to_s });
            }
            _ => said.push(format!(
                "`left_hand[{i}]` is not {{\"on\": {}, \"from_s\", \"to_s\"}} with seconds from 0 \
                 and `to_s` after `from_s`",
                HandOn::ALL
                    .map(|h| format!("\"{}\"", h.name()))
                    .join(" or ")
            )),
        }
    }
    (spans, said)
}

/// The spans each animation of a file declares (`extras.gamecraft.left_hand`,
/// [`hand_spans`]), by the animation's name, the first of a name; and a sentence for what is
/// not one. A clip that says nothing is not listed.
pub fn clip_hands_of(
    root: &serde_json::Value,
) -> (
    std::collections::BTreeMap<String, Vec<HandSpan>>,
    Vec<String>,
) {
    let mut out = std::collections::BTreeMap::new();
    let mut said = Vec::new();
    let animations = root.get("animations").and_then(|a| a.as_array());
    for a in animations
        .into_iter()
        .flatten()
        .take(MAX_ANIMATION_SAMPLERS)
    {
        let Some(value) = a.pointer("/extras/gamecraft/left_hand") else {
            continue;
        };
        let name = a.get("name").and_then(|n| n.as_str()).map_or("", str::trim);
        let (spans, why) = hand_spans(value);
        said.extend(
            why.into_iter()
                .map(|why| format!("clip `{name}`: extras.gamecraft: {why}; it is left out")),
        );
        if !spans.is_empty() {
            out.entry(name.to_string()).or_insert(spans);
        }
    }
    (out, said)
}

/// [`clip_extras`] of a file's JSON, already read.
pub fn clip_extras_of(root: &serde_json::Value) -> Vec<(String, ClipExtras)> {
    let Some(animations) = root.get("animations").and_then(|a| a.as_array()) else {
        return Vec::new();
    };
    animations
        .iter()
        .take(MAX_ANIMATION_SAMPLERS)
        .enumerate()
        .map(|(index, a)| {
            let said = a
                .get("extras")
                .and_then(|e| e.get("gamecraft"))
                .and_then(|g| g.as_object());
            let field = |name: &str| said.and_then(|o| o.get(name));
            let name = a
                .get("name")
                .and_then(|n| n.as_str())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("animation {index}"), str::to_string);
            (
                name,
                ClipExtras {
                    speed_mps: field("speed_mps")
                        .and_then(|v| v.as_f64())
                        .filter(|v| v.is_finite() && *v > 0.0),
                    looped: field("loop").and_then(|v| v.as_bool()),
                    blend_s: field("blend_s")
                        .and_then(|v| v.as_f64())
                        .filter(|v| v.is_finite() && *v >= 0.0),
                    get_up: Moments {
                        interruptible_s: moment(field("interruptible_s")),
                        weight_bearing_s: moment(field("weight_bearing_s")),
                    },
                },
            )
        })
        .collect()
}

/// A moment of a clip in its `extras.gamecraft`: a finite number from 0, or `None`.
fn moment(value: Option<&serde_json::Value>) -> Option<f64> {
    value
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v >= 0.0)
}

/// The clip an asset names in `asset.extras.gamecraft.autoplay`
/// (`docs/design/clips.md`, *Looping clips and blends*): the one that plays from the start of
/// the world on every entity that shows the model. Its name as the file gives it, trimmed;
/// `None` for a file that names none, names one of another kind than a string, or names an
/// empty string. Whether the file has a clip of that name is for the reader of the animation
/// to say.
pub fn autoplay(root: &serde_json::Value) -> Option<String> {
    root.get("asset")
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get("gamecraft"))
        .and_then(|g| g.get("autoplay"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
}

/// The state machine graph a character's model names in
/// `asset.extras.gamecraft.locomotion_graph` (`docs/design/state-machines.md`, *The
/// animation graph*): the id of a graph of the open project, a pack's `graphs/<id>.json` or
/// the engine's own `locomotion` ([`crate::graphs::builtin_locomotion`]). `None` for a file
/// that names none, names one of another kind than a string, or names one that is not a
/// graph's id ([`crate::graphs::is_graph_id`]): the engine's own graph plays then, as for a
/// file that says nothing.
pub fn locomotion_graph(json: &[u8]) -> Option<String> {
    let root = serde_json::from_slice::<serde_json::Value>(json).ok()?;
    let named = root
        .get("asset")
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get("gamecraft"))
        .and_then(|g| g.get("locomotion_graph"))
        .and_then(|g| g.as_str())?;
    crate::graphs::is_graph_id(named).then(|| named.to_string())
}

/// What a gear model declares in `asset.extras.gamecraft.gear`
/// (`docs/design/skeleton.md`, *Gear slots and layers*): `hides`, the body regions of the
/// wearer a garment covers fully and that are not drawn while it is worn. Empty for a file
/// that declares nothing; what it names that the body does not have hides nothing.
pub fn gear_hides(json: &[u8]) -> Vec<String> {
    let Ok(root) = serde_json::from_slice::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let Some(names) = root
        .get("asset")
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get("gamecraft"))
        .and_then(|g| g.get("gear"))
        .and_then(|g| g.get("hides"))
        .and_then(|h| h.as_array())
    else {
        return Vec::new();
    };
    names
        .iter()
        .take(MAX_JOINT_SETS as usize * MAX_JOINTS)
        .filter_map(|n| {
            n.as_str()
                .filter(|n| !n.is_empty() && n.len() <= MAX_LISTED_NAME)
                .map(str::to_string)
        })
        .collect()
}

/// The name map a skin declares in `extras.gamecraft.humanoid`
/// (`docs/design/skeleton.md`, *How a pack uses it*): from a canonical joint name to the
/// joint's own name in the file. Empty for a skin that declares none, or one that is not an
/// object of strings. Whether the names it gives are the skin's is for the reader of the rig
/// to say.
pub fn name_map(json: &[u8], skin: usize) -> BTreeMap<String, String> {
    serde_json::from_slice::<serde_json::Value>(json)
        .map(|root| name_map_of(&root, skin))
        .unwrap_or_default()
}

/// [`name_map`] of a file's JSON, already read.
pub fn name_map_of(root: &serde_json::Value, skin: usize) -> BTreeMap<String, String> {
    let Some(said) = root
        .get("skins")
        .and_then(|s| s.as_array())
        .and_then(|s| s.get(skin))
        .and_then(|s| s.get("extras"))
        .and_then(|e| e.get("gamecraft"))
        .and_then(|g| g.get("humanoid"))
        .and_then(|h| h.as_object())
    else {
        return BTreeMap::new();
    };
    said.iter()
        .take(MAX_JOINT_SETS as usize * MAX_JOINTS)
        .filter_map(|(canonical, own)| {
            own.as_str()
                .filter(|own| !own.is_empty())
                .map(|own| (canonical.clone(), own.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * b.abs().max(1.0)
    }

    #[test]
    fn the_bind_pose_of_a_vertex_is_the_weighted_sum_of_its_joints() {
        // Joint 0: the identity. Joint 1: moved 2 m along x. Joint 2: a quarter turn about
        // +Y, taking +x to -z (column-major: the first column is where x goes).
        let mut turn = IDENTITY;
        turn[0] = 0.0;
        turn[2] = -1.0;
        turn[8] = 1.0;
        turn[10] = 0.0;
        let mut shift = IDENTITY;
        shift[12] = 2.0;
        let bind = [IDENTITY, shift, turn];
        let points: Vec<[f64; 3]> = skin_points(
            &bind,
            &[[0, 1, 2, 0], [2, 0, 0, 0]],
            &[[0.5, 0.5, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]],
            &[[1.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
        )
        .collect();
        assert_eq!(points.len(), 2);
        // Half of (1, 0, 0) and half of (3, 0, 0).
        assert!(
            close(points[0][0], 2.0) && close(points[0][1], 0.0),
            "{points:?}"
        );
        assert!(
            close(points[1][0], 0.0) && close(points[1][2], -1.0),
            "{points:?}"
        );
    }

    #[test]
    fn the_four_heaviest_influences_are_kept_heaviest_first() {
        let mut raw = [(0u16, 0.0f64); INFLUENCES * MAX_JOINT_SETS as usize];
        for (i, (j, w)) in [(3, 0.1), (5, 0.4), (7, 0.2), (2, 0.2), (9, 0.1)]
            .iter()
            .enumerate()
        {
            raw[i] = (*j, *w);
        }
        assert_eq!(fold(&raw, 5), vec![(5, 0.4), (7, 0.2), (2, 0.2), (3, 0.1)]);
        assert_eq!(fold(&raw, 3), vec![(5, 0.4), (7, 0.2), (3, 0.1)]);
        assert_eq!(fold(&raw, 0), vec![]);
    }

    #[test]
    fn the_identity_is_told_from_anything_else() {
        assert!(is_identity(&IDENTITY));
        let mut almost = IDENTITY;
        almost[12] = 5e-5;
        assert!(is_identity(&almost));
        almost[12] = 1e-3;
        assert!(!is_identity(&almost));
    }

    /// A model names its locomotion graph in `asset.extras.gamecraft.locomotion_graph`: the
    /// id only when it is one (a plain name), nothing for a file that says nothing, names one
    /// of another kind, or names something that is no graph's id.
    #[test]
    fn a_model_names_its_locomotion_graph() {
        let said = |extras: &str| {
            locomotion_graph(format!(r#"{{"asset": {{"extras": {extras}}}}}"#).as_bytes())
        };
        assert_eq!(
            said(r#"{"gamecraft": {"locomotion_graph": "limp"}}"#).as_deref(),
            Some("limp")
        );
        assert_eq!(
            said(r#"{"gamecraft": {"locomotion_graph": "locomotion"}}"#).as_deref(),
            Some("locomotion")
        );
        assert_eq!(said(r#"{"gamecraft": {"humanoid": {}}}"#), None);
        assert_eq!(said(r#"{"gamecraft": {"locomotion_graph": 3}}"#), None);
        assert_eq!(said(r#"{"gamecraft": {"locomotion_graph": ""}}"#), None);
        assert_eq!(
            said(r#"{"gamecraft": {"locomotion_graph": "../escape"}}"#),
            None
        );
        assert_eq!(said(r#"{"gamecraft": {"locomotion_graph": "a b"}}"#), None);
        assert_eq!(locomotion_graph(b"not json"), None);
        assert_eq!(
            locomotion_graph(br#"{"extras": {"gamecraft": {"locomotion_graph": "x"}}}"#),
            None
        );
    }

    /// What a clip says its left hand holds is read by the clip's name, and what is no span is
    /// said and left out.
    #[test]
    fn a_clip_says_when_its_left_hand_holds_what() {
        let clip = |name: &str, spans: serde_json::Value| serde_json::json!({"name": name, "extras": {"gamecraft": {"left_hand": spans}}});
        let root = serde_json::json!({"animations": [
            clip("reload", serde_json::json!([
                {"on": "magazine", "from_s": 0.4, "to_s": 1.1},
                {"on": "magazine", "from_s": 1.1, "to_s": 0.4},
                {"on": "bolt", "from_s": 0, "to_s": 1},
            ])),
            clip("reload", serde_json::json!([{"on": "handguard", "from_s": 0, "to_s": 1}])),
            clip("odd", serde_json::json!("magazine")),
            {"name": "walk"},
        ]});
        let (hands, said) = clip_hands_of(&root);
        let span = HandSpan {
            on: HandOn::Magazine,
            from_s: 0.4,
            to_s: 1.1,
        };
        assert_eq!(
            hands.into_iter().collect::<Vec<_>>(),
            [("reload".to_string(), vec![span])]
        );
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(said[0].starts_with("clip `reload`: extras.gamecraft: `left_hand[1]` is not {"));
        assert!(said[1].contains("`left_hand[2]`") && said[2].contains("clip `odd`"));
    }

    /// The get-up clips are named, trimmed as the readers give a clip's name.
    #[test]
    fn the_get_up_clips_are_found_by_name() {
        assert_eq!(get_up_clip("get_up"), Some(Lying::Prone));
        assert_eq!(get_up_clip(" get_up_supine "), Some(Lying::Supine));
        assert_eq!(get_up_clip("getup"), None);
        assert_eq!(get_up_clip(""), None);
        assert_eq!(Lying::Prone.name(), "prone");
        assert_eq!(Lying::Supine.name(), "supine");
    }
}
