//! glTF models on the CPU: a `.glb` or `.gltf` read into one merged triangle list per material
//! with the node transforms applied, its PBR materials with the roles of their images, and the
//! images decoded to RGBA8. A primitive with a skin is a list of its own with its joints and
//! weights, where the file has its vertices ([`ModelData::skins`]). Uploading is the
//! renderer's job (`renderer.rs`).
//!
//! Ported from VisionCraft's `apps/visioncraft/src/gltf_load.rs` (MIT): the walk over the
//! scene's nodes, the merge per material, the normals made when a file has none and the
//! winding flipped under a mirroring transform, the material fields. Changed here: the file is
//! opened and every accessor checked by `gamecraft_project::model` first (the `gltf` crate's
//! reader can panic on hostile files), a `.gltf` reads its buffers and images from the files
//! beside it, the occlusion texture is read (VisionCraft's library packs it into the
//! metallic-roughness image), the texture samplers' wrap modes are kept, and the walk over the
//! scene is `gamecraft_project::lod::walk`, which tells the levels of detail of every
//! primitive (the same walk as the host's `inspect`, so both read the same levels), and the
//! reticles the nodes declare are read with the sockets (`ModelData::reticles`). What the file
//! uses beyond the glTF core is read here as every reader reads it
//! (`gamecraft_project::features`): a file the engine cannot draw is refused with its reason, a
//! texture transform is applied to the texture coordinates, a transmission is thin glass, and
//! what is left out is a sentence in [`ModelData::warnings`] (`design/projects.md`, *What a
//! glTF file may assume*). What it carries for its shading is read as it is: a material's
//! `emissiveTexture` ([`ModelMaterial::emissive_image`]) and a primitive's `TANGENT`
//! ([`Prim::tangents`]).

use crate::keyframes;
use crate::locomotion::ClipInfo;
use crate::rig::{CharacterRig, LocomotionGraph, wearable};
use gamecraft_project::features::{self, DataImages};
use gamecraft_project::lod::{self, Levels, LodSource};
use gamecraft_project::model::{check_accessor, check_primitive, decode_uri, open};
use gamecraft_project::rig_check::{self, RigCheck, Verdict};
use gamecraft_project::skin;
use glam::{Mat3, Mat4, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// Largest side of a texture image, pixels.
pub const MAX_TEXTURE_SIDE: u32 = gamecraft_project::MAX_MAP_TILE_SIDE;
/// Most vertices of one model.
pub const MAX_VERTICES: usize = 4_000_000;

/// How a material treats its alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alpha {
    /// Alpha is ignored.
    Opaque,
    /// Cut out below the threshold.
    Mask(f32),
    /// Blended.
    Blend,
}

/// A texture slot of a material: the image and whether it repeats outside 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexRef {
    /// Index into [`ModelData::images`].
    pub image: usize,
    /// Repeat (both wrap modes not clamp-to-edge); otherwise clamp.
    pub repeat: bool,
}

/// A glTF PBR material, as the renderer's material takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelMaterial {
    /// Linear RGBA.
    pub base_color: [f32; 4],
    /// Metallic factor, 0 to 1.
    pub metallic: f32,
    /// Roughness factor, 0 to 1.
    pub roughness: f32,
    /// Base colour image (sRGB).
    pub base_image: Option<TexRef>,
    /// Normal map (tangent space).
    pub normal_image: Option<TexRef>,
    /// The normal map's scale.
    pub normal_scale: f32,
    /// Metallic-roughness image: roughness in green, metallic in blue.
    pub metal_rough_image: Option<TexRef>,
    /// Occlusion image: occlusion in red.
    pub occlusion_image: Option<TexRef>,
    /// Linear emissive colour.
    pub emissive: [f32; 3],
    /// `KHR_materials_emissive_strength` (1 when absent).
    pub emissive_strength: f32,
    /// Emissive image (sRGB), glTF's `emissiveTexture`: the surface emits `emissive * strength *
    /// texel`, sampled with the material's texture coordinates.
    pub emissive_image: Option<TexRef>,
    /// `occlusionTexture.strength` (1 when absent): the occlusion map's share.
    pub occlusion_strength: f32,
    /// Alpha mode.
    pub alpha: Alpha,
    /// Draw both sides.
    pub double_sided: bool,
    /// Named like glass.
    pub glass: bool,
    /// `KHR_materials_transmission`'s factor (0 without the extension): drawn as thin glass of
    /// it, whatever its name.
    pub transmission: f32,
}

impl Default for ModelMaterial {
    /// glTF's default material.
    fn default() -> Self {
        ModelMaterial {
            base_color: [1.0; 4],
            metallic: 1.0,
            roughness: 1.0,
            base_image: None,
            normal_image: None,
            normal_scale: 1.0,
            metal_rough_image: None,
            occlusion_image: None,
            emissive: [0.0; 3],
            emissive_strength: 1.0,
            emissive_image: None,
            occlusion_strength: 1.0,
            alpha: Alpha::Opaque,
            double_sided: false,
            glass: false,
            transmission: 0.0,
        }
    }
}

/// All triangles of one material that the same levels of detail draw, in the model's own
/// axes (the node transforms applied), and that move together: with the whole model, or with
/// the animated node they are under. A skinned primitive's triangles ([`Prim::skin`]) are one
/// list per skin: their positions are where the file has them (in its bind pose, the transform
/// of their node not applied, as glTF skins), and they move with the palette of their instance,
/// never with an animated node ([`Prim::mover`] is `None`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prim {
    /// Index into [`ModelData::materials`].
    pub material: usize,
    /// The animated node the triangles move with ([`Animation::mover_of`]): they are in the
    /// model's own axes as the rest pose has them, and the item that draws them is turned by
    /// that node's play. `None` for the triangles of a model at rest, and always for a skinned
    /// primitive: its triangles move with its joints.
    pub mover: Option<usize>,
    /// The skin the primitive is bound to, an index into [`ModelData::skins`]; `None` for a
    /// rigid primitive (or one whose skin was refused: it is drawn as a rigid one, said in
    /// [`ModelData::warnings`]).
    pub skin: Option<usize>,
    /// Per vertex, the four joints that move it, rows of its skin's palette (indices into
    /// [`SkinData::joints`]), the heaviest first; empty for a rigid primitive.
    pub joints: Vec<[u16; INFLUENCES]>,
    /// Per vertex, the weight of each of its joints, summing to 1; empty for a rigid primitive.
    pub weights: Vec<[f32; INFLUENCES]>,
    /// Positions, metres: where the file has them for a skinned primitive.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals.
    pub normals: Vec<[f32; 3]>,
    /// The file's `TANGENT`, a vertex each, as glTF 2.0 defines it: `xyz` the unit tangent along
    /// +u, `w` the bitangent's sign (`cross(normal, tangent) * w`). Through the node's transform
    /// as the positions are for a rigid primitive (the sign turned where the node mirrors, as
    /// the winding is), in bind space as the file has them for a skinned one. Empty unless every
    /// triangle of the list came with a whole set: the normal map is then shaded in the frame
    /// this gives, where a list without them has it built per pixel from screen-space
    /// derivatives.
    pub tangents: Vec<[f32; 4]>,
    /// First texture coordinates.
    pub uvs: Vec<[f32; 2]>,
    /// Triangles, counter-clockwise from outside.
    pub indices: Vec<u32>,
}

/// Influences kept per vertex: the heaviest of the file's sets ([`gamecraft_project::skin::INFLUENCES`]).
pub const INFLUENCES: usize = skin::INFLUENCES;

// The region of a triangle is found from as many influences per corner as are kept
// (`gamecraft_world::gear::triangle_regions`).
const _: () = assert!(INFLUENCES == gamecraft_world::gear::INFLUENCES);

/// A skin of a model's file, as the renderer poses it: the joints of one palette, in its order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinData {
    /// The skin's index in the file.
    pub index: usize,
    /// The skin's name in the file, when it has one.
    pub name: Option<String>,
    /// The joints, the indices of their nodes in the file, in the order of the palette.
    pub joints: Vec<usize>,
    /// The joints' names, as [`SkinData::joints`] orders them: what a pose, a clip and gear
    /// refer to. Empty for a joint without a name (said in [`ModelData::warnings`]).
    pub names: Vec<String>,
    /// Each joint's inverse bind matrix, model space from the joint's.
    pub inverse_bind: Vec<Mat4>,
    /// Whether the bind pose is the rest pose: the vertices are, in the bind pose, where the
    /// file has them, and a palette of identity matrices draws them unchanged.
    pub bind_is_rest: bool,
    /// The joint each row of the palette follows on a wearer, by name, in the order of
    /// [`SkinData::joints`]: its canonical name (after the joint map), the nearest canonical
    /// joint above an extra joint, else its own name
    /// ([`gamecraft_project::rig_check::RigCheck::follows`]).
    pub follows: Vec<String>,
}

/// A model read into plain CPU data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelData {
    /// One triangle list per material and set of levels that draw it. A model with levels of
    /// detail keeps them apart: one list for the geometry of each level, one for the geometry
    /// every level shares ([`ModelData::lods`]). A skinned primitive is a list of its own per
    /// skin ([`Prim::skin`]).
    pub prims: Vec<Prim>,
    /// The skins of the file that were read, in the order of the file (empty for a model
    /// without skins, and for one whose every skin was refused).
    pub skins: Vec<SkinData>,
    /// The rig of a character's model: its skin's skeleton with the stance roles found by
    /// name, the stance clips and the locomotion clips ([`CharacterRig::of`]). `None` for a
    /// model without a canonical humanoid skin or without stance clips: a character wearing
    /// it is drawn in its bind pose, and [`ModelData::rig_missing`] says why (said when a
    /// character shows the model, as a static one needs no pose).
    pub rig: Option<CharacterRig>,
    /// Why a skinned model has no rig ([`ModelData::rig`]); `None` when it has one or no skin.
    pub rig_missing: Option<String>,
    /// The model is gear worn on the canonical skeleton: its skin has every stance role's
    /// joint ([`CharacterRig::wearable`]). A character's attachment in such a model is drawn
    /// in the wearer's frame with the wearer's palette; a character's own model in it is drawn
    /// in its bind pose unless it has its own rig.
    pub wearable: bool,
    /// What the file declares in `asset.extras.gamecraft.gear.hides`: the nodes of the wearer
    /// not drawn while it wears the model ([`gamecraft_project::skin::gear_hides`]).
    pub gear_hides: Vec<String>,
    /// Each skin checked against the canonical skeleton ([`gamecraft_project::rig_check`]):
    /// what a character wearing the model is drawn as ([`ModelData::rig_verdict`]). Empty for
    /// a model without skins.
    pub rig_checks: Vec<RigCheck>,
    /// The materials (the last one is glTF's default, for primitives without one).
    pub materials: Vec<ModelMaterial>,
    /// Encoded (PNG or JPEG) bytes per glTF image.
    pub images: Vec<Vec<u8>>,
    /// The levels of detail.
    pub lods: ModelLods,
    /// The node animations of the file and what moves with them; `None` for a model whose file
    /// has none that could be read (each said in [`ModelData::warnings`]).
    pub animation: Option<Animation>,
    /// The reticles the nodes declare in `extras.gamecraft.reticle`
    /// ([`gamecraft_project::reticle`]), read as the host reads them with the sockets: where
    /// each lens is and how it is turned, in the model's own axes. Empty for a model without.
    pub reticles: Vec<gamecraft_project::Reticle>,
    /// What could not be read of the animation, of a reticle or of what the file uses beyond
    /// the glTF core (`gamecraft_project::features`), as sentences.
    pub warnings: Vec<String>,
}

/// How a clip plays, from what the file says of it in `extras.gamecraft`
/// (`docs/design/clips.md`, *Looping clips and blends*). A value of another kind than the
/// format asks, or a number that is negative or not one, is as good as one that is absent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeClipPlay {
    /// `loop`: the clip starts over at its end, in every play that is as authored. A play
    /// fitted to the simulation's numbers ends with them, whatever the file says.
    pub looped: bool,
    /// `blend_s`: over how many seconds a play of the clip blends in over what shows under it
    /// on the same node ([`crate::playback::nodes`]); [`crate::playback::BLEND_S`] where the
    /// file says nothing, and never more than [`crate::playback::MAX_BLEND_S`].
    pub blend_s: f32,
}

impl NodeClipPlay {
    /// What a clip the file says nothing of does: it plays once, and blends over the engine's
    /// own time.
    pub const DEFAULT: Self = Self {
        looped: false,
        blend_s: crate::playback::BLEND_S as f32,
    };
}

impl NodeClipPlay {
    /// What `animations[index].extras.gamecraft` says of the clip: `loop` true or false, and
    /// `blend_s` a number from 0 (no blend) cut to [`crate::playback::MAX_BLEND_S`]. A file
    /// whose JSON could not be read, a key of another kind than the format asks and a number
    /// that is negative or not one are as good as one that says nothing.
    fn read(root: Option<&serde_json::Value>, index: usize) -> NodeClipPlay {
        let said = root
            .and_then(|r| r.get("animations"))
            .and_then(|a| a.get(index))
            .and_then(|a| a.get("extras"))
            .and_then(|e| e.get("gamecraft"));
        let field = |name: &str| said.and_then(|s| s.get(name));
        NodeClipPlay {
            looped: field("loop").and_then(|v| v.as_bool()).unwrap_or(false),
            blend_s: field("blend_s")
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map_or(crate::playback::BLEND_S, |v| {
                    v.min(crate::playback::MAX_BLEND_S)
                }) as f32,
        }
    }
}

impl Default for NodeClipPlay {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A model's keyframe animation as its file stores it: every node with its rest transform and
/// parent, the clips that move them, and for every primitive the animated node it moves with
/// ([`Prim::mover`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    /// The file's nodes.
    pub rig: keyframes::Rig,
    /// The clips, each checked ([`keyframes::Clip::validate`]).
    pub clips: Vec<keyframes::Clip>,
    /// The nodes a clip moves.
    pub animated: BTreeSet<usize>,
    /// The nodes a launcher's parts name that no clip needs to move for their triangles to be
    /// a list of their own ([`gamecraft_project`'s `parse_parts`]): a part held by a state, a
    /// part that comes loose. A primitive under one of them moves with it ([`Self::mover_of`]).
    pub separable: BTreeSet<usize>,
    /// The file's nodes' names, in the rig's order: an unnamed node is `node {i}`. What the
    /// separable nodes were looked up by, and what a host names a node by.
    pub names: Vec<String>,
    /// For each node of the file, the node it is drawn under: its parent in the file, or the
    /// finest node of its level-of-detail group when the walk draws it in that node's place.
    drawn_under: Vec<Option<usize>>,
    /// What the file says of each clip of `clips`, in its place ([`NodeClipPlay`]): whether it
    /// loops and over how long it blends. A clip with no entry plays as [`NodeClipPlay::DEFAULT`].
    pub plays: Vec<NodeClipPlay>,
    /// The clip the asset names in `asset.extras.gamecraft.autoplay` ([`Self::AUTOPLAY_KEY`]):
    /// an index into `clips`; it plays from the start of the clock on every entity that shows
    /// the model, under whatever else plays ([`crate::playback::NodePlay::autoplay`]). `None`
    /// for a file that names none, names one of another kind than a string, or names a clip it
    /// has not (said in [`ModelData::warnings`]).
    pub autoplay: Option<usize>,
    /// When the left hand holds which part of a weapon the body reloads, by clip
    /// ([`gamecraft_project::skin::clip_hands_of`]): only the clips that say so.
    pub hands: BTreeMap<String, Vec<skin::HandSpan>>,
}

impl Animation {
    /// The key of `asset.extras.gamecraft` that names the clip a model plays from the start of
    /// the world.
    pub const AUTOPLAY_KEY: &'static str = "autoplay";

    /// What the file says of the clip `clip` (an index into [`Self::clips`]) of how it plays:
    /// [`NodeClipPlay::DEFAULT`] for a clip the file says nothing of, and for one that is not.
    pub fn play_of(&self, clip: usize) -> NodeClipPlay {
        self.plays.get(clip).copied().unwrap_or_default()
    }

    /// [`Self::autoplay`] from the file's JSON: the clip `asset.extras.gamecraft.autoplay`
    /// names, when the file has it; a name the file has not is said once in `warnings`, and
    /// a word of another kind than a string says nothing.
    fn read_autoplay(&mut self, root: Option<&serde_json::Value>, warnings: &mut Vec<String>) {
        let named = root
            .and_then(|r| r.get("asset"))
            .and_then(|a| a.get("extras"))
            .and_then(|e| e.get("gamecraft"))
            .and_then(|g| g.get(Self::AUTOPLAY_KEY))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty());
        self.autoplay = match named {
            None => None,
            Some(name) => match self.clip(name) {
                Some(at) => Some(at),
                None => {
                    warnings.push(format!(
                        "asset.extras.gamecraft.{} names `{name}`, which is no clip of the \
                         file; nothing plays from the start of the world",
                        Self::AUTOPLAY_KEY
                    ));
                    None
                }
            },
        };
    }

    /// The animated node a primitive of node `node` moves with: the first one up from the node
    /// it is drawn under, or `None` when no clip moves anything above it and no separable part
    /// is there either.
    pub fn mover_of(&self, node: usize) -> Option<usize> {
        self.up_from(node)
            .find(|i| self.animated.contains(i) || self.separable.contains(i))
    }

    /// `node` and the nodes it is drawn under, the nearest first, up to the root of the file.
    pub fn up_from(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(node), |&i| self.drawn_under.get(i).copied().flatten())
            // Bounded: a file's node tree is walked once, loops included.
            .take(self.drawn_under.len().saturating_add(1))
    }

    /// The index of the clip named `name`.
    pub fn clip(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }

    /// The node of the base name `base`: the first of its levels of detail.
    pub(crate) fn node_of(&self, base: &str) -> Option<usize> {
        self.names
            .iter()
            .position(|name| crate::parts::base_name(name) == base)
    }

    /// One channel for every level of a part: each clip channel on a coarser level of a part
    /// (`stand_ins`: that level's node and the group's finest) is moved to the finest node,
    /// which every level stands in for ([`Self::drawn_under`]), so a clip authored on any
    /// level of `bolt_carrier` moves `bolt_carrier_LOD0`, `_LOD1`, ... alike
    /// (`docs/design/clips.md`). A second channel of one property on one part (one authored
    /// on each level) goes, said with the part's name.
    fn on_finest(
        &mut self,
        nodes: &[gltf::Node],
        stand_ins: impl Iterator<Item = (usize, usize)>,
        warnings: &mut Vec<String>,
    ) {
        let finest: BTreeMap<usize, usize> = stand_ins.collect();
        if finest.is_empty() {
            return;
        }
        let anchors: BTreeSet<usize> = finest.values().copied().collect();
        let name = |i: usize| {
            nodes
                .get(i)
                .and_then(|n| n.name())
                .map_or_else(|| format!("node {i}"), str::to_string)
        };
        for clip in &mut self.clips {
            let mut seen = BTreeSet::new();
            let mut kept = Vec::with_capacity(clip.channels.len());
            for mut channel in std::mem::take(&mut clip.channels) {
                // The finest node of the part the channel's node is a level of, if it is one.
                let part = finest
                    .get(&channel.node)
                    .copied()
                    .or_else(|| anchors.contains(&channel.node).then_some(channel.node));
                if let Some(anchor) = part {
                    if !seen.insert((anchor, channel.path)) {
                        warnings.push(format!(
                            "animation `{}` has a channel on {} and on {}, two levels of one \
                             part: the first plays",
                            clip.name,
                            name(anchor),
                            name(channel.node)
                        ));
                        continue;
                    }
                    channel.node = anchor;
                }
                kept.push(channel);
            }
            clip.channels = kept;
        }
        self.animated = self
            .clips
            .iter()
            .flat_map(|c| c.channels.iter().map(|ch| ch.node))
            .collect();
    }
}

/// Nodes a file may have for its animation to be read; more and it has none (said).
pub const MAX_ANIMATED_NODES: usize = 10_000;

/// The floats of a channel's output, cut at `items` of its items ([f32; N]).
fn flattened<const N: usize>(items: impl Iterator<Item = [f32; N]>, cap: usize) -> Vec<f32> {
    items.take(cap).flat_map(IntoIterator::into_iter).collect()
}

/// The node animations of `doc`: its nodes, and every animation whose channels could be read
/// (a channel that is not well-formed is dropped with a sentence, as a clip without channels
/// is), each with what the file's JSON (`root`) says of it in `extras.gamecraft`
/// ([`NodeClipPlay`]). `None` when no clip is left or no buffer could be read.
fn read_animation<'a, 's, F>(
    doc: &'a gltf::Document,
    data: F,
    root: Option<&serde_json::Value>,
    warnings: &mut Vec<String>,
    parts: bool,
) -> Option<Animation>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    use gltf::accessor::{DataType as D, Dimensions as V};
    use gltf::animation::Property as GltfPath;
    use gltf::animation::util::ReadOutputs;
    let nodes: Vec<gltf::Node> = doc.nodes().collect();
    if nodes.len() > MAX_ANIMATED_NODES {
        warnings.push(format!(
            "the animation is not read: the file has more than {MAX_ANIMATED_NODES} nodes"
        ));
        return None;
    }
    let mut parents = vec![None; nodes.len()];
    let mut rest = Vec::with_capacity(nodes.len());
    for n in &nodes {
        for c in n.children() {
            if let Some(p) = parents.get_mut(c.index()) {
                *p = Some(n.index());
            }
        }
        rest.push(node_trs(&n.transform()));
    }
    let names = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            n.name()
                .map(str::to_string)
                .unwrap_or_else(|| format!("node {i}"))
        })
        .collect();
    let mut animation = Animation {
        rig: keyframes::Rig { rest, parents },
        clips: Vec::new(),
        animated: BTreeSet::new(),
        separable: BTreeSet::new(),
        names,
        drawn_under: Vec::new(),
        plays: Vec::new(),
        autoplay: None,
        hands: BTreeMap::new(),
    };
    if let Some(root) = root {
        let (hands, said) = skin::clip_hands_of(root);
        animation.hands = hands;
        warnings.extend(said);
    }
    for (index, a) in doc.animations().enumerate() {
        let name = a.name().unwrap_or_default().trim();
        let name = if name.is_empty() {
            format!("animation {index}")
        } else {
            name.to_string()
        };
        let mut channels = Vec::new();
        let mut said = false;
        for (c, channel) in a.channels().enumerate() {
            let what = format!("animation `{name}`, channel {c}");
            let mut drop = |why: String| {
                if !said {
                    said = true;
                    warnings.push(format!(
                        "{what} is not played: {why}; the other channels play without it"
                    ));
                }
            };
            let target = channel.target();
            let (path, width, width_count) = match target.property() {
                GltfPath::Translation => (keyframes::Path::Translation, V::Vec3, 3),
                GltfPath::Rotation => (keyframes::Path::Rotation, V::Vec4, 4),
                GltfPath::Scale => (keyframes::Path::Scale, V::Vec3, 3),
                GltfPath::MorphTargetWeights => {
                    drop("it animates morph targets, which are not played".into());
                    continue;
                }
            };
            let node = target.node().index();
            if !animation.rig.has(node) {
                drop(format!("node {node} has no finite transform"));
                continue;
            }
            let sampler = channel.sampler();
            let interpolation = match sampler.interpolation() {
                gltf::animation::Interpolation::Step => keyframes::Interpolation::Step,
                gltf::animation::Interpolation::Linear => keyframes::Interpolation::Linear,
                gltf::animation::Interpolation::CubicSpline => {
                    keyframes::Interpolation::CubicSpline
                }
            };
            let (input, output) = (sampler.input(), sampler.output());
            if let Err(e) = check_accessor(&input, "animation time", &[V::Scalar], &[D::F32]) {
                drop(e);
                continue;
            }
            if let Err(e) = check_accessor(&output, "animation value", &[width], &[D::F32]) {
                drop(e);
                continue;
            }
            // More keys than a clip may have are cut: the file is anyone's.
            let stride = interpolation.stride(path);
            let items = keyframes::MAX_KEYS.saturating_mul(stride) / width_count;
            let reader = channel.reader(data.clone());
            let (Some(mut inputs), Some(outputs)) = (reader.read_inputs(), reader.read_outputs())
            else {
                drop("its buffer could not be read".into());
                continue;
            };
            let times: Vec<f32> = inputs.by_ref().take(keyframes::MAX_KEYS + 1).collect();
            let values = match outputs {
                ReadOutputs::Translations(it) | ReadOutputs::Scales(it) => flattened(it, items),
                ReadOutputs::Rotations(it) => flattened(it.into_f32(), items),
                ReadOutputs::MorphTargetWeights(_) => {
                    drop("it animates morph targets, which are not played".into());
                    continue;
                }
            };
            let channel = keyframes::Channel {
                node,
                path,
                interpolation,
                times,
                values,
            };
            if let Err(e) = channel.check(&what) {
                drop(e);
            } else {
                channels.push(channel);
            }
        }
        if channels.is_empty() {
            if !said {
                warnings.push(format!(
                    "animation `{name}` is not played: it has no channels"
                ));
            }
            continue;
        }
        let mut clip = keyframes::Clip {
            name: name.clone(),
            duration: 0.0,
            channels,
        };
        clip.duration = clip.end();
        match clip.validate() {
            Ok(()) => {
                animation.plays.push(NodeClipPlay::read(root, index));
                animation.clips.push(clip);
            }
            Err(e) => warnings.push(format!("animation `{name}` is not played: {e}")),
        }
    }
    // A file without a clip has no animation to play, but its nodes are a rig all the same
    // where parts are read as separable (`parts`): they are posed, hidden or drawn loose by
    // node ([`Animation::separable`]).
    if animation.clips.is_empty() && !parts {
        return None;
    }
    animation.animated = animation
        .clips
        .iter()
        .flat_map(|c| c.channels.iter().map(|ch| ch.node))
        .collect();
    Some(animation)
}

/// A node's local transform as glTF gives it (a node given as a matrix is taken apart); not
/// finite when the matrix has no such transform.
fn node_trs(t: &gltf::scene::Transform) -> keyframes::Trs {
    let (scale, rotation, translation) = match *t {
        gltf::scene::Transform::Decomposed {
            translation,
            rotation,
            scale,
        } => (scale, rotation, translation),
        gltf::scene::Transform::Matrix { matrix } => {
            let m = Mat4::from_cols_array_2d(&matrix);
            let (scale, rotation, translation) = m.to_scale_rotation_translation();
            (
                scale.to_array(),
                [rotation.x, rotation.y, rotation.z, rotation.w],
                translation.to_array(),
            )
        }
    };
    keyframes::Trs {
        translation,
        rotation,
        scale,
    }
}

impl ModelData {
    /// What a character wearing the model is drawn as: the worst verdict of its skins'
    /// checks ([`ModelData::rig_checks`]); `ok` for a model without skins.
    pub fn rig_verdict(&self) -> Verdict {
        rig_check::verdict_of(&self.rig_checks)
    }

    /// What the checks of its skins say is wrong, one sentence each (empty for `ok`).
    pub fn rig_problems(&self) -> Vec<String> {
        self.rig_checks
            .iter()
            .flat_map(|c| c.problems.iter().cloned())
            .collect()
    }

    /// Triangles of the finest level that draws (every triangle of a model without levels).
    pub fn triangles(&self) -> usize {
        self.triangles_at(0).unwrap_or(0)
    }

    /// Triangles drawn level `level` draws (in the order of [`Levels::drawn`]); `None` when
    /// the model has no such level.
    pub fn triangles_at(&self, level: usize) -> Option<usize> {
        self.lods
            .read
            .triangles
            .get(level)
            .map(|&t| usize::try_from(t).unwrap_or(usize::MAX))
    }
}

/// The levels of detail of a model, as its file says ([`gamecraft_project::lod`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelLods {
    /// The levels that draw with their triangles, what the file says of the distances and
    /// what is broken in it.
    pub read: Levels,
    /// For each prim of [`ModelData::prims`], in the same order: bit `k` set when the prim
    /// is drawn at level `k` of the file (the levels that draw are [`Levels::drawn`]).
    pub drawn_at: Vec<u8>,
    /// The extent of the finest level that draws across its box, metres, over every vertex
    /// the file has there (strips and fans included): the size the screen-size rule follows,
    /// as the host measures it. Not a finite number when the model has no vertices.
    pub size_m: f64,
    /// How the levels were found; `None` for a model with one level.
    pub source: Option<LodSource>,
}

fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut n = vec![Vec3::ZERO; positions.len()];
    let p = |i: u32| {
        positions
            .get(i as usize)
            .map_or(Vec3::ZERO, |v| Vec3::from(*v))
    };
    for &[a, b, c] in indices.as_chunks::<3>().0 {
        let f = (p(b) - p(a)).cross(p(c) - p(a));
        for i in [a, b, c] {
            if let Some(v) = n.get_mut(i as usize) {
                *v += f;
            }
        }
    }
    n.into_iter()
        .map(|v| v.normalize_or(Vec3::Y).to_array())
        .collect()
}

/// The texture slot of a glTF texture.
fn tex_ref(t: gltf::Texture) -> TexRef {
    use gltf::texture::WrappingMode::ClampToEdge;
    let s = t.sampler();
    TexRef {
        image: t.source().index(),
        repeat: !(s.wrap_s() == ClampToEdge && s.wrap_t() == ClampToEdge),
    }
}

/// Reads a `.glb` or `.gltf` model. `resource(path)` gives a file it refers to, by its path
/// relative to the model's folder. An error, never a panic, for anything broken.
pub fn parse(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<ModelData, String> {
    parse_hidden(bytes, resource, &[])
}

/// [`parse`] with the nodes `hidden` left out
/// ([`gamecraft_world::attachments::hidden_nodes`]): a node whose name, else whose mesh's
/// name, is one of them or one of them with a `_LOD<n>` suffix is not read at any level of
/// detail, and nothing below it is either. The materials and images are the model's own.
pub fn parse_hidden(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    hidden: &[String],
) -> Result<ModelData, String> {
    parse_parts(bytes, resource, hidden, &[])
}

/// [`parse_hidden`] with the nodes `parts` read as *separable*: the parts a launcher holds
/// by state and the parts that come loose ([`Animation::separable`]), by base name. Whether
/// or not a clip moves them, their triangles are a list of their own ([`Prim::mover`]), so a
/// picture can pose, hide or draw one entity's apart from the rest of the model.
pub fn parse_parts(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    hidden: &[String],
    parts: &[String],
) -> Result<ModelData, String> {
    parse_mapped(bytes, resource, hidden, parts, None)
}

/// [`parse_parts`] with the bytes of the joint map file beside the model, when there is one
/// ([`gamecraft_project::rig_check::JOINT_MAP_SUFFIX`]): its entries are applied before the
/// skins are checked against the canonical skeleton ([`ModelData::rig_checks`]) and the rig
/// is read by name. A joint map that cannot be read is a problem of the check.
pub fn parse_mapped(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    hidden: &[String],
    parts: &[String],
    joint_map: Option<&[u8]>,
) -> Result<ModelData, String> {
    parse_with_graphs(bytes, resource, hidden, parts, joint_map, &|_: &str| None)
}

/// [`parse_mapped`] with the state machine graphs the host handed over, by id
/// ([`gamecraft_project::graphs::graph_path`]): a character's model that names one in
/// `asset.extras.gamecraft.locomotion_graph` runs its locomotion on it
/// ([`LocomotionGraph`]); one it names that was not handed, or that is not valid, plays the
/// engine's own graph, said in [`ModelData::warnings`].
pub fn parse_with_graphs(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    hidden: &[String],
    parts: &[String],
    joint_map: Option<&[u8]>,
    graphs: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<ModelData, String> {
    parse_with_clips(bytes, resource, hidden, parts, joint_map, None, graphs)
}

/// [`parse_with_graphs`] with the bytes of the clip list beside the model, when there is one
/// ([`gamecraft_project::retarget::LIST_SUFFIX`]): each of its recipes is built onto the
/// model's own skeleton (a motion file beside the model, read through `resource`), and the
/// clips come in front of the file's own, so a clip of the same name is played in its place
/// and another supplements them ([`CharacterRig::of`]). What could not be built is a sentence
/// in [`ModelData::warnings`]: the file's own clip of that name plays then. The list needs
/// the file's own animation, as the rig does.
#[allow(clippy::too_many_arguments)] // what the host hands over, each by name
pub fn parse_with_clips(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    hidden: &[String],
    parts: &[String],
    joint_map: Option<&[u8]>,
    clip_list: Option<&[u8]>,
    graphs: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<ModelData, String> {
    use gltf::accessor::{DataType as D, Dimensions as V};
    let (doc, blob) = open(bytes)?;
    // What the file uses beyond the core, read as every reader reads it: a file the engine
    // cannot draw is refused here with the reason a character is the magenta box for.
    let root: Option<serde_json::Value> =
        serde_json::from_slice(gamecraft_project::model::split_glb(bytes)?.0).ok();
    if let Some(root) = &root
        && let Some(why) = features::refusal(&doc, root, DataImages::Refuse)
    {
        return Err(why);
    }
    let mut buffers: Vec<Option<Vec<u8>>> = Vec::new();
    for b in doc.buffers() {
        buffers.push(match b.source() {
            gltf::buffer::Source::Bin => blob.clone(),
            gltf::buffer::Source::Uri(uri) => {
                if uri.starts_with("data:") {
                    return Err("a buffer is a data: URI, which is not supported".into());
                }
                let file = decode_uri(uri)?;
                Some(
                    resource(&file)
                        .ok_or_else(|| format!("the buffer file {file:?} is missing"))?,
                )
            }
        });
    }
    let data = |b: gltf::Buffer| buffers.get(b.index()).and_then(|d| d.as_deref());

    let mut out = ModelData::default();
    for img in doc.images() {
        let bytes = match img.source() {
            gltf::image::Source::View { view, .. } => {
                let buf = data(view.buffer()).ok_or("an image has no data")?;
                let end = view
                    .offset()
                    .checked_add(view.length())
                    .ok_or("an image lies outside its buffer")?;
                buf.get(view.offset()..end)
                    .ok_or("an image lies outside its buffer")?
                    .to_vec()
            }
            gltf::image::Source::Uri { uri, .. } => {
                let file = decode_uri(uri)?;
                resource(&file).ok_or_else(|| format!("the image file {file:?} is missing"))?
            }
        };
        out.images.push(bytes);
    }
    // What the file uses beyond the core, and what is left out of it: said with the
    // animation's and the reticles' sentences, in the picture's `problems`.
    let found = match &root {
        Some(root) => features::read(&doc, root),
        None => Default::default(),
    };
    for (i, m) in doc.materials().enumerate() {
        let pbr = m.pbr_metallic_roughness();
        let name = m.name().unwrap_or_default();
        out.materials.push(ModelMaterial {
            base_color: pbr.base_color_factor(),
            metallic: pbr.metallic_factor(),
            roughness: pbr.roughness_factor(),
            base_image: pbr.base_color_texture().map(|i| tex_ref(i.texture())),
            normal_image: m.normal_texture().map(|i| tex_ref(i.texture())),
            normal_scale: m.normal_texture().map_or(1.0, |n| n.scale()),
            metal_rough_image: pbr
                .metallic_roughness_texture()
                .map(|i| tex_ref(i.texture())),
            occlusion_image: m.occlusion_texture().map(|i| tex_ref(i.texture())),
            emissive: m.emissive_factor(),
            emissive_strength: m.emissive_strength().unwrap_or(1.0),
            emissive_image: m.emissive_texture().map(|i| tex_ref(i.texture())),
            occlusion_strength: m.occlusion_texture().map_or(1.0, |t| t.strength()),
            alpha: match m.alpha_mode() {
                gltf::material::AlphaMode::Opaque => Alpha::Opaque,
                gltf::material::AlphaMode::Mask => Alpha::Mask(m.alpha_cutoff().unwrap_or(0.5)),
                gltf::material::AlphaMode::Blend => Alpha::Blend,
            },
            double_sided: m.double_sided(),
            glass: features::is_glass(name),
            transmission: found.transmission.get(i).copied().unwrap_or(0.0),
        });
    }
    // A primitive without a material uses this one.
    let default_material = out.materials.len();
    out.materials.push(ModelMaterial::default());

    // The levels of detail: which node stands for the levels of its object and which
    // primitive is drawn at which level.
    let json = gamecraft_project::model::split_glb(bytes)?.0;
    let mut plan = lod::plan(&doc, json);
    plan.hide(&doc, hidden);
    let mut warnings = found.problems.clone();
    // The reticles, read in the walk that measures the sockets (as the host reads them for
    // `asset.list`); a file whose JSON cannot be read has none, as it has no levels.
    let reticles = lod::declared_in_json(&doc, json, &mut warnings)
        .map(|declared| declared.reticles)
        .unwrap_or_default();
    let nodes: Vec<gltf::Node> = doc.nodes().collect();
    let mut animation = read_animation(&doc, data, root.as_ref(), &mut warnings, !parts.is_empty())
        .map(|mut animation| {
            // A coarser level stands in the place of its group's finest node: it is drawn under it.
            animation.drawn_under = animation.rig.parents.clone();
            for (member, anchor) in plan.stand_ins() {
                if let Some(under) = animation.drawn_under.get_mut(member) {
                    *under = Some(anchor);
                }
            }
            animation.on_finest(&nodes, plan.stand_ins(), &mut warnings);
            // The separable nodes, by base name: drawn apart whether a clip moves them or not. A
            // coarser level of such a part is not one itself: it stands in for the group's finest
            // node and moves with it, as it does with a clip.
            let finest: BTreeMap<usize, usize> = plan.stand_ins().collect();
            animation.separable = (0..animation.names.len())
                .filter(|&i| {
                    let name = animation.names.get(i).map_or("", String::as_str);
                    let base = lod::lod_name(name).map_or(name, |(base, _)| base);
                    parts.iter().any(|part| part == base)
                })
                .map(|i| finest.get(&i).copied().unwrap_or(i))
                .collect();
            animation
        });
    // The skins, read once over every primitive the walk reaches ([`skin::read`]), as the host
    // reads them: a skinned primitive keeps the positions of the file and its joints and
    // weights. A skin that was refused is said ([`ModelData::warnings`]) and its primitives
    // are rigid ones, as before.
    let visits = lod::walk(&doc, &plan)?;
    let skeleton = doc
        .skins()
        .next()
        .is_some()
        .then(|| skin::read(&doc, &visits, &data));
    // Per skin of the file, where it is in `out.skins` (`None`: refused, or none).
    let mut skin_at: Vec<Option<usize>> = Vec::new();
    // Each skin checked against the canonical skeleton, after the joint maps: the file's own
    // and the one beside it ([`rig_check`]); the same check `model.check` makes.
    let mut map_problems = Vec::new();
    let joint_map = match joint_map.map(|b| rig_check::read_joint_map(b, &mut map_problems)) {
        Some(Ok(map)) => map,
        Some(Err(why)) => {
            map_problems.push(format!("the joint map beside it is not applied: {why}"));
            BTreeMap::new()
        }
        None => BTreeMap::new(),
    };
    let checks: Vec<RigCheck> = skeleton
        .as_ref()
        .map(|s| {
            let mut checks = rig_check::check(&doc, s, json, &joint_map, "the model");
            if let Some(first) = checks.first_mut()
                && !map_problems.is_empty()
            {
                first.problems.extend(map_problems.iter().cloned());
                if first.verdict == Verdict::Ok {
                    first.verdict = Verdict::DrawnWithProblems;
                }
            }
            checks
        })
        .unwrap_or_default();
    if let Some(skeleton) = &skeleton {
        warnings.extend(skeleton.warnings.iter().cloned());
        warnings.extend(skeleton.refused.values().cloned());
        let count = doc.skins().count();
        skin_at.resize(count, None);
        let name_of = |node: usize| {
            nodes
                .get(node)
                .and_then(|n| n.name())
                .unwrap_or_default()
                .to_string()
        };
        for mine in &skeleton.skins {
            if let Some(at) = skin_at.get_mut(mine.index) {
                *at = Some(out.skins.len());
            }
            let check = checks.iter().find(|c| c.skin == mine.index);
            let follows = mine
                .joints
                .iter()
                .enumerate()
                .map(|(row, &n)| {
                    check
                        .and_then(|c| c.follows.get(row).cloned().flatten())
                        .unwrap_or_else(|| name_of(n))
                })
                .collect();
            out.skins.push(SkinData {
                follows,
                index: mine.index,
                name: mine.name.clone(),
                joints: mine.joints.clone(),
                names: mine.joints.iter().map(|&n| name_of(n)).collect(),
                inverse_bind: mine
                    .inverse_bind
                    .iter()
                    .map(|m| Mat4::from_cols_array(&m.map(|x| x as f32)))
                    .collect(),
                bind_is_rest: mine.bind_is_rest(),
            });
        }
    }
    let mut vertices = 0usize;
    let mut level_lo = vec![[f64::INFINITY; 3]; plan.levels];
    let mut level_hi = vec![[f64::NEG_INFINITY; 3]; plan.levels];
    let mut drawn_at: Vec<u8> = Vec::new();
    for visit in &visits {
        let p = visit.primitive.clone();
        check_primitive(&p)?;
        let r = p.reader(data);
        let Some(pos) = r.read_positions() else {
            continue;
        };
        let pos: Vec<[f32; 3]> = pos.collect();
        vertices = vertices.saturating_add(pos.len());
        if vertices > MAX_VERTICES {
            return Err(format!("the model has more than {MAX_VERTICES} vertices"));
        }
        // A primitive of a node with a skin that was read, with its joints and weights: drawn
        // through its skin, its positions as the file has them.
        let skinned = skeleton.as_ref().and_then(|s| {
            let (skin, vertices) = s.vertices_of(visit.node, p.index())?;
            skin_at.get(skin.index)?.map(|at| (at, vertices))
        });
        // Where the bind pose puts a skinned primitive's vertices (one pass over them, as the
        // host measures the model); `None` for a rigid primitive, which its node places.
        let bind: Option<Vec<[f64; 3]>> = skinned.and_then(|(_, _)| {
            skeleton
                .as_ref()
                .and_then(|s| s.points_of(visit.node, p.index(), &pos))
                .map(Iterator::collect)
        });
        // The size is measured over every vertex of a level, as the host measures the model.
        for k in lod::levels_of(visit.drawn_at) {
            if let (Some(lo), Some(hi)) = (level_lo.get_mut(k), level_hi.get_mut(k)) {
                match bind.as_deref() {
                    Some(points) => lod::extend_with(points.iter().copied(), lo, hi),
                    None => lod::extend_bounds(&visit.world, &pos, lo, hi),
                }
            }
        }
        let count = u32::try_from(pos.len()).map_err(|_| "too many vertices")?;
        let sequence: Vec<u32> = match r.read_indices() {
            Some(i) => i.into_u32().collect(),
            None => (0..count).collect(),
        };
        if sequence.iter().any(|&i| i >= count) {
            return Err("an index points past the vertices".into());
        }
        // The triangles of the primitive: a list as it comes (whole triangles); a strip or a
        // fan as the triangles it stands for, every second triangle of a strip wound the other
        // way, as the format says. The host counts the same triangles (`inspect`).
        let mut indices: Vec<u32> = match p.mode() {
            gltf::mesh::Mode::Triangles => {
                let mut list = sequence;
                list.truncate(list.len() / 3 * 3);
                list
            }
            gltf::mesh::Mode::TriangleStrip => sequence
                .windows(3)
                .enumerate()
                .filter_map(|(i, t)| {
                    let [a, b, c] = [t.first().copied()?, t.get(1).copied()?, t.get(2).copied()?];
                    Some(if i % 2 == 0 { [a, b, c] } else { [b, a, c] })
                })
                .flatten()
                .collect(),
            gltf::mesh::Mode::TriangleFan => {
                let Some(&centre) = sequence.first() else {
                    continue;
                };
                let mut list = Vec::with_capacity(sequence.len().saturating_sub(2) * 3);
                for (before, now) in sequence.iter().skip(1).zip(sequence.iter().skip(2)) {
                    list.extend_from_slice(&[centre, *before, *now]);
                }
                list
            }
            _ => continue,
        };
        if indices.is_empty() {
            continue;
        }
        let normals: Vec<[f32; 3]> = match r.read_normals() {
            Some(n) => n.collect(),
            None => smooth_normals(&pos, &indices),
        };
        let uvs: Vec<[f32; 2]> = match r.read_tex_coords(0) {
            Some(t) => t.into_f32().collect(),
            None => vec![[0.0; 2]; pos.len()],
        };
        if normals.len() != pos.len() || uvs.len() != pos.len() {
            return Err("vertex attributes differ in length".into());
        }
        let material = p
            .material()
            .index()
            .unwrap_or(default_material)
            .min(default_material);
        // The material's texture transform (`KHR_texture_transform`), applied to the texture
        // coordinates once: one set per vertex serves every texture of the material, and an
        // affine map is the same before and after interpolation.
        let uvs: Vec<[f32; 2]> = match found.uv_transforms.get(material).copied().flatten() {
            Some(transform) => {
                let sin_cos = transform.sin_cos();
                uvs.iter().map(|&uv| transform.apply(uv, sin_cos)).collect()
            }
            None => uvs,
        };
        let xf = Mat4::from_cols_array(&visit.world.map(|v| v as f32));
        let normal_xf = Mat3::from_mat4(xf).inverse().transpose();
        let flip = xf.determinant() < 0.0;
        // The file's tangents (glTF 2.0 `TANGENT`) when they are whole: a vertex each and
        // finite. Without them the normal map's frame is built per pixel from screen-space
        // derivatives, so a broken set is left out as an absent one, said, and the file still
        // loads. The mesh's name is as `gamecraft_project::features` names it, so a picture's
        // sentence reads like `model.check`'s.
        let mesh_label = nodes.get(visit.node).and_then(|n| n.mesh()).map_or_else(
            || format!("mesh of node {}", visit.node),
            |m| {
                m.name()
                    .map_or_else(|| format!("mesh {}", m.index()), str::to_string)
            },
        );
        let mut no_tangents = |why: String| {
            warnings.push(format!(
                "mesh `{mesh_label}`: {why}; the `TANGENT` is not read, and its normal map is \
                 shaded in a frame built per pixel from screen-space derivatives"
            ))
        };
        let mut tangents: Vec<[f32; 4]> = match p.get(&gltf::Semantic::Tangents) {
            None => Vec::new(),
            Some(accessor) => match check_accessor(&accessor, "TANGENT", &[V::Vec4], &[D::F32]) {
                Ok(()) => r.read_tangents().map_or_else(Vec::new, Iterator::collect),
                Err(why) => {
                    no_tangents(why);
                    Vec::new()
                }
            },
        };
        if !tangents.is_empty() {
            let broken = if tangents.len() != pos.len() {
                Some(format!(
                    "its `TANGENT` has {} values for {} vertices",
                    tangents.len(),
                    pos.len()
                ))
            } else {
                tangents
                    .iter()
                    .position(|t| t.iter().any(|x| !x.is_finite()))
                    .map(|at| format!("the `TANGENT` of vertex {at} is not finite"))
            };
            if let Some(why) = broken {
                no_tangents(why);
                tangents.clear();
            }
        }
        // Geometry of the same material and the same levels joins one list; a skinned
        // primitive only with one of its own skin; the triangles of an animated node (or of
        // anything below one) are a list of their own: they move together, apart from the
        // model. A skinned primitive moves with its joints, never with an animated node.
        let mover = if skinned.is_some() {
            None
        } else {
            animation.as_ref().and_then(|a| a.mover_of(visit.node))
        };
        let skin = skinned.map(|(at, _)| at);
        let at = match out.prims.iter().enumerate().position(|(i, q)| {
            q.material == material
                && q.mover == mover
                && q.skin == skin
                && drawn_at.get(i) == Some(&visit.drawn_at)
        }) {
            Some(i) => i,
            None => {
                out.prims.push(Prim {
                    material,
                    mover,
                    skin,
                    ..Default::default()
                });
                drawn_at.push(visit.drawn_at);
                out.prims.len() - 1
            }
        };
        let Some(dst) = out.prims.get_mut(at) else {
            continue;
        };
        let base = u32::try_from(dst.positions.len()).map_err(|_| "too many vertices")?;
        // The tangents go along while every merged primitive has them: what the list has so
        // far covers the vertices it has so far.
        let whole = tangents.len() == pos.len()
            && dst.tangents.len() == usize::try_from(base).unwrap_or(usize::MAX);
        if !whole {
            dst.tangents.clear();
        }
        match skinned {
            // The bind pose is where the file has the vertices; a palette of identity matrices
            // (the bind pose) leaves them there, as a rigid twin of the file draws them.
            Some((_, vertices)) => {
                dst.joints.extend(vertices.joints.iter().copied());
                dst.weights
                    .extend(vertices.weights.iter().map(|w| w.map(|x| x as f32)));
                dst.positions.extend(pos.iter().copied());
                dst.normals.extend(normals.iter().copied());
                if whole {
                    // In bind space, as the file has them.
                    dst.tangents.extend(tangents.iter().copied());
                }
            }
            None => {
                dst.positions.extend(
                    pos.iter()
                        .map(|&q| xf.transform_point3(Vec3::from(q)).to_array()),
                );
                dst.normals.extend(
                    normals
                        .iter()
                        .map(|&n| (normal_xf * Vec3::from(n)).normalize_or(Vec3::Y).to_array()),
                );
                if flip {
                    for t in indices.as_chunks_mut::<3>().0 {
                        t.swap(1, 2);
                    }
                }
                if whole {
                    // A tangent lies on the surface, so it takes the node's matrix as a
                    // position difference does (where a normal takes the inverse transpose); its
                    // bitangent's sign turns where the node mirrors, as the winding does.
                    let tangent_xf = Mat3::from_mat4(xf);
                    dst.tangents.extend(tangents.iter().map(|&t| {
                        let v = tangent_xf * Vec3::from([t[0], t[1], t[2]]);
                        [v.x, v.y, v.z, if flip { -t[3] } else { t[3] }]
                    }));
                }
            }
        }
        dst.uvs.extend(uvs);
        dst.indices.extend(indices.iter().map(|i| i + base));
    }
    if out.prims.is_empty() && hidden.is_empty() {
        return Err("the file has no triangles".into());
    }
    let mut triangles = vec![0u64; plan.levels];
    for (prim, &mask) in out.prims.iter().zip(&drawn_at) {
        for k in lod::levels_of(mask) {
            if let Some(slot) = triangles.get_mut(k) {
                *slot = slot.saturating_add((prim.indices.len() / 3) as u64);
            }
        }
    }
    let read = plan.finish(&triangles);
    let box_of_finest = read
        .drawn
        .first()
        .and_then(|&k| Some((level_lo.get(k)?, level_hi.get(k)?)));
    let Some((min, max)) = box_of_finest else {
        return match (out.prims.is_empty(), hidden.is_empty()) {
            // With nodes hidden, a file of which nothing is left draws nothing: no level of
            // it has geometry then. Its levels are read all the same, as an item's distances
            // follow the model's own.
            (true, false) => {
                out.lods = ModelLods {
                    read,
                    drawn_at,
                    size_m: 0.0,
                    source: plan.source,
                };
                Ok(out)
            }
            // A file without triangles, as it is.
            _ => Err("the file has no triangles".into()),
        };
    };
    let size_m = lod::size_across(*min, *max);
    out.lods = ModelLods {
        read,
        drawn_at,
        size_m,
        source: plan.source,
    };
    // A character's rig: the first skin of the file over its nodes, when it is the canonical
    // humanoid's ([`CharacterRig::of`]) and the file has its stance clips; what the file says
    // of its clips is in the JSON. A skinned model without one is drawn in its bind pose, said.
    if let Some(skin) = out.skins.first() {
        if animation.is_none() && clip_list.is_some() {
            warnings.push(
                "the clip list beside it is not applied: the file has no animation of its \
                 own, and a rig is read from its nodes"
                    .to_string(),
            );
        }
        let made = match animation.as_mut() {
            None => Err(
                "the file has no animation, so no stance clips; it is drawn in its bind pose, \
                 whatever the simulation has its body do"
                    .to_string(),
            ),
            Some(animation) => {
                let names = rig_names(json, skin.index, &checks);
                // The clips the list beside the model gives, in front of the file's own.
                let (captured, said) = clips_from_list(clip_list, &doc, skin, &names, resource);
                warnings.extend(said);
                let info: Vec<(String, ClipInfo)> = captured
                    .iter()
                    .map(|(clip, said, _)| (clip.name.clone(), *said))
                    .chain(skin::clip_extras(json).into_iter().map(|(name, said)| {
                        (
                            name,
                            ClipInfo {
                                speed_mps: said.speed_mps.map(|v| v as f32),
                                looped: said.looped,
                                get_up: said.get_up,
                            },
                        )
                    }))
                    .collect();
                // The state machine the model names (`asset.extras.gamecraft.locomotion_graph`):
                // a pack's graph the host handed over, read again here; the engine's own when
                // it names none, or names `locomotion` and no pack replaced it.
                let named = skin::locomotion_graph(json);
                let handed = named.as_ref().and_then(|id| graphs(id));
                let mut machine: Option<gamecraft_world::statemachine::Machine> = None;
                if let (Some(id), Some(bytes)) = (&named, &handed) {
                    machine = read_graph(id, bytes, &mut warnings);
                }
                let graph = match (&named, handed.is_some(), machine.as_ref()) {
                    (None, _, _) => LocomotionGraph::Builtin,
                    (Some(_), true, Some(machine)) => LocomotionGraph::Pack(machine),
                    (Some(_), true, None) => LocomotionGraph::Builtin,
                    (Some(id), false, _) if id == gamecraft_project::graphs::LOCOMOTION_ID => {
                        LocomotionGraph::Builtin
                    }
                    (Some(id), false, _) => LocomotionGraph::Missing(id.as_str()),
                };
                let clips: Vec<keyframes::Clip> = captured
                    .iter()
                    .map(|(clip, ..)| clip.clone())
                    .chain(animation.clips.iter().cloned())
                    .collect();
                // The list's clips in front of the file's own, here too: what a host plays by
                // name is the first of a name ([`Animation::clip`]), as it is for the rig.
                animation.clips = clips.clone();
                // The first of a name says what its hand holds, as it is the one that plays.
                for (clip, _, spans) in captured.iter().rev() {
                    animation.hands.insert(clip.name.clone(), spans.clone());
                }
                // The list's clips say nothing of how they play: as a clip of the file says
                // nothing, by default.
                animation.plays.splice(
                    0..0,
                    std::iter::repeat_n(NodeClipPlay::DEFAULT, captured.len()),
                );
                CharacterRig::of(
                    skin,
                    &animation.rig,
                    &clips,
                    &names,
                    *max.get(1).unwrap_or(&0.0) as f32,
                    &info,
                    graph,
                    &mut warnings,
                )
            }
        };
        match made {
            Ok(rig) => out.rig = Some(rig),
            Err(why) => out.rig_missing = Some(why),
        }
        out.wearable = wearable(skin, &rig_names(json, skin.index, &checks));
    }
    out.rig_checks = checks;
    out.gear_hides = skin::gear_hides(json);
    if let Some(animation) = animation.as_mut() {
        animation.read_autoplay(root.as_ref(), &mut warnings);
    }
    out.animation = animation;
    out.reticles = reticles;
    out.warnings = warnings;
    Ok(out)
}

/// A clip of the list beside a model, what the list says of it, and when its left hand holds
/// which part of a weapon.
type ListedClip = (keyframes::Clip, ClipInfo, Vec<skin::HandSpan>);

/// The clips the clip list beside the model gives, retargeted onto the model's own skeleton
/// and keyed by the file's nodes: each with what it says of itself, in the list's order; and
/// a sentence for what was not built. The skeleton is the file's nodes with the names the
/// rig is read by (`names`: a canonical name and the file's own), the other way round.
fn clips_from_list(
    list: Option<&[u8]>,
    doc: &gltf::Document,
    skin: &SkinData,
    names: &BTreeMap<String, String>,
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> (Vec<ListedClip>, Vec<String>) {
    let Some(list) = list else {
        return (Vec::new(), Vec::new());
    };
    let mut said = Vec::new();
    let own_to_canonical: BTreeMap<String, String> = names
        .iter()
        .map(|(canonical, own)| (own.clone(), canonical.clone()))
        .collect();
    let target = match gamecraft_project::retarget::Target::of_gltf(doc, Some(&own_to_canonical)) {
        Ok(target) => target,
        Err(why) => {
            said.push(format!("the clip list beside it is not applied: {why}"));
            return (Vec::new(), said);
        }
    };
    let built = match gamecraft_project::retarget::build_all(list, &target, &mut |path| {
        resource(path).ok_or_else(|| {
            format!(
                "`{path}` was not handed to the renderer (the host reads the files a clip \
                 list names from the pack the model belongs to)"
            )
        })
    }) {
        Ok(built) => built,
        Err(why) => {
            said.push(format!("the clip list beside it is not applied: {why}"));
            return (Vec::new(), said);
        }
    };
    let mut out = Vec::new();
    for (recipe, built) in built {
        match built {
            Ok((clip, report)) => {
                for note in &report.notes {
                    said.push(format!("clip `{}`: {note}", clip.name));
                }
                let (keyed, dropped) = keyed_clip(&clip, skin, names);
                if dropped > 0 {
                    said.push(format!(
                        "clip `{}`: {dropped} of its tracks name no joint of the skin and are \
                         left out",
                        clip.name
                    ));
                }
                out.push((
                    keyed,
                    ClipInfo {
                        speed_mps: Some(clip.speed_mps as f32),
                        looped: Some(clip.loop_),
                        get_up: recipe.get_up,
                    },
                    recipe.left_hand,
                ));
            }
            Err(why) => said.push(format!(
                "the clip list beside it: {why}; the file's own clip of that name plays, if it \
                 has one (clip `{}` from {})",
                recipe.name,
                recipe
                    .source
                    .as_deref()
                    .or(recipe.clip.as_deref())
                    .unwrap_or("nothing")
            )),
        }
    }
    (out, said)
}

/// A retargeted clip as the file's own clips are: a channel per track, keyed by the node of
/// the skin's joint of that name (the file's own name through `names`), linear between its
/// keys. A track naming no joint of the skin is left out; how many says the second.
fn keyed_clip(
    clip: &gamecraft_project::retarget::Clip,
    skin: &SkinData,
    names: &BTreeMap<String, String>,
) -> (keyframes::Clip, usize) {
    let mut channels = Vec::new();
    let mut dropped = 0;
    for track in &clip.tracks {
        let own = names
            .get(&track.joint)
            .cloned()
            .unwrap_or_else(|| track.joint.clone());
        let node = skin
            .names
            .iter()
            .position(|name| *name == own)
            .and_then(|at| skin.joints.get(at).copied());
        let Some(node) = node else {
            dropped += 1;
            continue;
        };
        if !track.rotation.is_empty() {
            channels.push(keyframes::Channel {
                node,
                path: keyframes::Path::Rotation,
                interpolation: keyframes::Interpolation::Linear,
                times: clip.times.clone(),
                values: track
                    .rotation
                    .iter()
                    .flat_map(|q| q.iter().copied())
                    .collect(),
            });
        }
        if !track.translation.is_empty() {
            channels.push(keyframes::Channel {
                node,
                path: keyframes::Path::Translation,
                interpolation: keyframes::Interpolation::Linear,
                times: clip.times.clone(),
                values: track
                    .translation
                    .iter()
                    .flat_map(|p| p.iter().copied())
                    .collect(),
            });
        }
    }
    let duration = clip.times.last().copied().unwrap_or(0.0);
    (
        keyframes::Clip {
            name: clip.name.clone(),
            duration,
            channels,
        },
        dropped,
    )
}

/// The graph `id` the host handed over (`graphs/<id>.json`), read; `None`, with a sentence
/// in `warnings`, when its bytes are not text or not a valid graph.
fn read_graph(
    id: &str,
    bytes: &[u8],
    warnings: &mut Vec<String>,
) -> Option<gamecraft_world::statemachine::Machine> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(why) => {
            warnings.push(format!(
                "its `asset.extras.gamecraft.locomotion_graph` names `{id}`, and that graph \
                 is not UTF-8 text ({why}); the engine's own locomotion graph plays"
            ));
            return None;
        }
    };
    match gamecraft_world::statemachine::Machine::parse(
        text,
        &gamecraft_project::graphs::graph_path(id),
    ) {
        Ok(machine) => Some(machine),
        Err(e) => {
            warnings.push(format!(
                "its `asset.extras.gamecraft.locomotion_graph` names `{id}`, and that graph \
                 is not valid: {e}; the engine's own locomotion graph plays"
            ));
            None
        }
    }
}

/// The name map a rig is read by ([`CharacterRig::of`]): the skin's own
/// `extras.gamecraft.humanoid`, with what the check found through the joint map beside the
/// model added where the file's says nothing.
fn rig_names(json: &[u8], skin: usize, checks: &[RigCheck]) -> BTreeMap<String, String> {
    let mut names = skin::name_map(json, skin);
    if let Some(check) = checks.iter().find(|c| c.skin == skin) {
        for (canonical, own) in rig_check::canonical_to_own(check) {
            names.entry(canonical).or_insert(own);
        }
    }
    names
}

/// A decoded image: RGBA8, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    /// Width, pixels.
    pub width: u32,
    /// Height, pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub pixels: Vec<u8>,
}

/// Read a sprite's dimensions without decoding its pixel buffer.
pub(crate) fn image_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| format!("the image cannot be read: {error}"))?
        .into_dimensions()
        .map_err(|error| format!("the image header cannot be read: {error}"))
}

/// Decodes a PNG or JPEG image to RGBA8, at most [`MAX_TEXTURE_SIDE`] pixels per side.
pub fn decode_image(bytes: &[u8]) -> Result<Rgba, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("the image cannot be read: {e}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_TEXTURE_SIDE);
    limits.max_image_height = Some(MAX_TEXTURE_SIDE);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|e| format!("the image cannot be decoded (PNG and JPEG are read): {e}"))?
        .to_rgba8();
    Ok(Rgba {
        width: img.width(),
        height: img.height(),
        pixels: img.into_raw(),
    })
}

/// The renderer's packed occlusion-roughness-metallic image from a glTF metallic-roughness
/// image (roughness in green, metallic in blue): the red channel, which glTF leaves to the
/// occlusion texture, becomes 1 unless the occlusion image is this same image.
pub fn orm_from_metal_rough(mut image: Rgba, occlusion_in_red: bool) -> Rgba {
    if !occlusion_in_red {
        for px in image.pixels.as_chunks_mut::<4>().0 {
            px[0] = 255;
        }
    }
    image
}
