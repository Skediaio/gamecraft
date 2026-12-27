//! Models: an entity that shows a glTF asset of a pack, and the bounding boxes and collision
//! parts of the assets that the host derives for the simulation.
//!
//! A `model` component names an asset by its path inside the pack's `assets/` folder
//! (`models/crate.glb`). The world document never reads the asset: what the simulation needs of
//! it (its local bounding box, for a solid model and for rays, and with the `mesh` collider its
//! parts: a box per `*_collider` node or per mesh of the file) is derived data that the host
//! computes from the asset's bytes and hands to the world with [`crate::World::set_model_bounds`]
//! and [`crate::World::set_model_parts`]. It is not written to the file; a model whose asset has
//! no bounds is not solid and is not hit by rays; one with the `mesh` collider collides as its
//! bounding box until its parts are handed over. An entity's `emissive` makes every material of
//! that one instance glow ([`Emissive`]), where the asset's own materials say nothing of the
//! kind.

use crate::attachments::Attachment;
use crate::component::{default_true, is_true};
use crate::decompose::Decompose;
use crate::error::Ctx;
use crate::hull::ConvexHull;
use crate::limits::{
    DECOMPOSE_PARTS_MAX, DECOMPOSE_RESOLUTION_MAX, DECOMPOSE_RESOLUTION_MIN, SCALE_MAX, SCALE_MIN,
};
use crate::trimesh::TriMesh;
use crate::{Entity, WorldError};
use gamecraft_math::Orientation;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// Longest asset path, in bytes.
pub const MAX_ASSET_PATH_CHARS: usize = 200;

/// The file extensions of a model asset.
pub const MODEL_EXTENSIONS: [&str; 2] = ["glb", "gltf"];

/// Most levels of detail a model draws: the levels its asset has, or those its switch
/// distances name (one fewer than this).
pub const MAX_MODEL_LOD_LEVELS: usize = 8;
/// Most collision parts an asset has (the host hands over no more; beyond, the asset's
/// bounding box is its collider).
pub const MAX_MODEL_PARTS: usize = 256;
/// Most an emissive override's strength may be ([`Emissive::strength`]).
pub const EMISSIVE_STRENGTH_MAX: f64 = 1000.0;

/// Whether `path` is a valid asset path: 1 to [`MAX_ASSET_PATH_CHARS`] ASCII letters, digits,
/// `-`, `_`, `.` and `/`, parts separated by single `/` (none empty, none `.` or `..`, no `/`
/// at either end). It names a file inside a pack's `assets/` folder.
pub fn is_asset_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_ASSET_PATH_CHARS
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Whether `path` is a valid asset path ending in `.glb` or `.gltf`.
pub fn is_model_path(path: &str) -> bool {
    is_asset_path(path)
        && path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| MODEL_EXTENSIONS.contains(&ext))
}

/// The file extensions of an image asset (a road material's image, a decal's image): PNG and
/// JPEG, the images the renderer reads.
pub const IMAGE_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

/// Whether `path` is a valid asset path ending in `.png`, `.jpg` or `.jpeg`.
pub fn is_image_path(path: &str) -> bool {
    is_asset_path(path)
        && path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| IMAGE_EXTENSIONS.contains(&ext))
}

/// What a model collides as.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ModelCollider {
    /// Its asset's bounding box, turned by the entity's yaw: rays hit it, and with `solid`
    /// characters are blocked by it.
    Box,
    /// Its asset's own geometry, as the host measured it ([`crate::World::set_model_parts`]):
    /// one box per `*_collider` node of the file, else one per mesh, in the entity's frame. So
    /// a doorway in a wall is walked through and a balcony stood on. Rays hit each part and a
    /// solid model blocks with each; until the parts arrive (or when the asset has more than
    /// [`MAX_MODEL_PARTS`]) the model collides as its bounding box, as `box` does.
    Mesh,
    /// The convex hull of a mesh of its file ([`crate::hull`]): every collision part the `mesh`
    /// collider has (a `*_collider` node, else a mesh of the finest level that draws) as one
    /// hull, or with `from` the one mesh (or node) of that name alone. A rock, a turned wedge
    /// or a car body is met by its shape, not by the box around it; what is hollow in the mesh
    /// is solid in its hull. Until the hulls arrive (or when a mesh has none: it is flat, or
    /// its hull has too many corners) the model collides as its bounding box, and the
    /// simulation says why. Written `"convex"`, or `{"shape": "convex", "from": "<mesh>"}`.
    Convex {
        /// The name of the mesh (its node's name, else its mesh's) the hull is of; `None` for
        /// every collision part of the file.
        from: Option<String>,
    },
    /// The convex parts of each collision mesh of its file ([`crate::decompose`]): every
    /// collision part the `mesh` collider has (a `*_collider` node, else a mesh of the finest
    /// level that draws) split into convex parts where it is not convex. For a model that
    /// moves: a crate with an open top, an L-shaped beam or a chair is a body whose hollow
    /// stays open, where the hull of its mesh (`convex`) had a lid over it. The simulation
    /// computes the parts from the triangles the host hands over for the `trimesh` collider,
    /// the first time a model of the asset takes the collider
    /// ([`crate::World::set_model_decompositions`]); the same triangles give the same parts
    /// on every platform. Until the parts are made, or for a mesh that has none (it has no
    /// triangle, it is flat or on a line, it has too many triangles), the model collides as
    /// its bounding box and the simulation says why. Written `"decomposed"`, or
    /// `{"shape": "decomposed", "resolution": 48, "max_parts": 8}` (`resolution`: voxels
    /// along the longest side of the mesh, [`crate::limits::DECOMPOSE_RESOLUTION`] left out;
    /// `max_parts`: the most parts a mesh is split into,
    /// [`crate::limits::DECOMPOSE_MAX_PARTS`] left out).
    Decomposed(Decompose),
    /// The triangles of each collision mesh of its file ([`crate::trimesh`]): every collision
    /// part the `mesh` collider has (a `*_collider` node, else a mesh of the finest level that
    /// draws), as the triangles they are, placed where the node places them. A ruin, an arch,
    /// a cave mouth or an L-shaped wall is met at its own triangles, and the corner of the L
    /// stays free where a hull or a box filled it. A fixed collider only: a model with a
    /// `body` and this collider is refused, as its triangles have no inside for a body to be
    /// (`convex` gives a body the hull of its mesh). Until the host hands the meshes over (or
    /// when the asset has none) the model collides as its bounding box, and the simulation
    /// says why. Written `"trimesh"`.
    Trimesh,
    /// Nothing: rays pass and characters walk through, solid or not.
    None,
    /// The asset's own default, as its file says it in `asset.extras.gamecraft.collider` (the
    /// host hands it over with [`crate::World::set_model_defaults`]); [`ModelCollider::Box`]
    /// when the file says nothing. The default of a model: what a component written without a
    /// `collider` takes. The file may say `box`, `mesh`, `convex`, `decomposed`, `trimesh` or
    /// `none`, not `auto`.
    Auto,
}

/// `ModelCollider::Box`, as a place to point at.
static THE_BOX: ModelCollider = ModelCollider::Box;

impl Default for ModelCollider {
    /// [`ModelCollider::Auto`]: the asset's own default, else its bounding box.
    fn default() -> Self {
        ModelCollider::Auto
    }
}

impl ModelCollider {
    /// Its name in JSON, for the ones that are a string.
    pub fn name(&self) -> &'static str {
        match self {
            ModelCollider::Box => "box",
            ModelCollider::Mesh => "mesh",
            ModelCollider::Convex { .. } => "convex",
            ModelCollider::Decomposed(_) => "decomposed",
            ModelCollider::Trimesh => "trimesh",
            ModelCollider::None => "none",
            ModelCollider::Auto => "auto",
        }
    }

    /// Whether the model collides with anything at all (rays or characters). `true` for
    /// [`ModelCollider::Auto`]: what its asset says is the world's to know
    /// ([`crate::World::model_collider`]).
    pub fn collides(&self) -> bool {
        !matches!(self, ModelCollider::None)
    }

    /// The mesh a `convex` collider is the hull of, when it names one.
    pub fn convex_from(&self) -> Option<&str> {
        match self {
            ModelCollider::Convex { from } => from.as_deref(),
            _ => None,
        }
    }

    /// The settings of a `decomposed` collider, when it is one.
    pub fn decompose(&self) -> Option<Decompose> {
        match self {
            ModelCollider::Decomposed(decompose) => Some(*decompose),
            _ => None,
        }
    }
}

impl Serialize for ModelCollider {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ModelCollider::Box => serializer.serialize_str("box"),
            ModelCollider::Mesh => serializer.serialize_str("mesh"),
            ModelCollider::Trimesh => serializer.serialize_str("trimesh"),
            ModelCollider::None => serializer.serialize_str("none"),
            ModelCollider::Auto => serializer.serialize_str("auto"),
            ModelCollider::Convex { from: None } => serializer.serialize_str("convex"),
            ModelCollider::Convex { from: Some(name) } => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("shape", "convex")?;
                map.serialize_entry("from", name)?;
                map.end()
            }
            ModelCollider::Decomposed(Decompose {
                resolution: None,
                max_parts: None,
            }) => serializer.serialize_str("decomposed"),
            ModelCollider::Decomposed(Decompose {
                resolution,
                max_parts,
            }) => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(
                    1 + usize::from(resolution.is_some()) + usize::from(max_parts.is_some()),
                ))?;
                map.serialize_entry("shape", "decomposed")?;
                if let Some(resolution) = resolution {
                    map.serialize_entry("resolution", resolution)?;
                }
                if let Some(max_parts) = max_parts {
                    map.serialize_entry("max_parts", max_parts)?;
                }
                map.end()
            }
        }
    }
}

/// The name of the mesh a `convex` collider is the hull of, as the object form gives it
/// (read through [`serde::de::MapAccess::next_value_seed`], so that a wrong type is said to
/// be the collider's `from`).
struct MeshName;

impl<'de> serde::de::DeserializeSeed<'de> for MeshName {
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Option<String>, D::Error> {
        deserializer.deserialize_option(self)
    }
}

impl<'de> serde::de::Visitor<'de> for MeshName {
    type Value = Option<String>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the collider's `from`: the name of a mesh of the asset, a string"
        )
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Option<String>, E> {
        Ok(Some(value.to_string()))
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<Option<String>, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Option<String>, D::Error> {
        deserializer.deserialize_str(self)
    }
}

/// A whole number a `decomposed` collider gives: its `resolution` or its `max_parts` (read
/// through [`serde::de::MapAccess::next_value_seed`], so that a wrong value is said to be
/// that field of the collider).
struct Setting(&'static str);

impl<'de> serde::de::DeserializeSeed<'de> for Setting {
    type Value = Option<u32>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Option<u32>, D::Error> {
        deserializer.deserialize_option(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Setting {
    type Value = Option<u32>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the collider's `{}`: a whole number, left out for the default",
            self.0
        )
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<Option<u32>, E> {
        Ok(None)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Option<u32>, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Option<u32>, D::Error> {
        deserializer.deserialize_u32(self)
    }

    fn visit_u32<E: serde::de::Error>(self, value: u32) -> Result<Option<u32>, E> {
        Ok(Some(value))
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Option<u32>, E> {
        u32::try_from(value)
            .map(Some)
            .map_err(|_| E::custom(self.not_a_count(value.to_string())))
    }

    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Option<u32>, E> {
        Err(E::custom(self.not_a_count(value.to_string())))
    }

    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Option<u32>, E> {
        Err(E::custom(self.not_a_count(value.to_string())))
    }
}

impl Setting {
    /// The sentence for a value that is no count from 1 up.
    fn not_a_count(&self, value: String) -> String {
        format!(
            "the collider's `{}` is {value}; it must be a whole number from 1 up, left out for \
             the default",
            self.0
        )
    }
}

/// Reads a collider: a string, or the object form of a `convex` or a `decomposed` one.
struct ColliderVisitor;

impl<'de> serde::de::Visitor<'de> for ColliderVisitor {
    type Value = ModelCollider;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "a collider: \"box\", \"mesh\", \"convex\", \"decomposed\", \"trimesh\", \"none\" \
             or \"auto\", or {{\"shape\": \"convex\", \"from\": \"<a mesh of the asset>\"}}, or \
             {{\"shape\": \"decomposed\", \"resolution\": 48, \"max_parts\": 8}}"
        )
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<ModelCollider, E> {
        match value {
            "box" => Ok(ModelCollider::Box),
            "mesh" => Ok(ModelCollider::Mesh),
            "convex" => Ok(ModelCollider::Convex { from: None }),
            "decomposed" => Ok(ModelCollider::Decomposed(Decompose::DEFAULT)),
            "trimesh" => Ok(ModelCollider::Trimesh),
            "none" => Ok(ModelCollider::None),
            "auto" => Ok(ModelCollider::Auto),
            // Not serde's own `unknown variant`, which would not say what was wrong.
            other => Err(E::custom(format!(
                "unknown collider `{other}`: a collider is \"box\", \"mesh\", \"convex\", \
                 \"decomposed\", \"trimesh\", \"none\" or \"auto\", or an object such as \
                 {{\"shape\": \"convex\", \"from\": \"<a mesh of the asset>\"}}"
            ))),
        }
    }

    // Read field by field, so that a sentence names the collider: the error of a component
    // says which component it is, and this says what is wrong with its collider.
    fn visit_map<A: serde::de::MapAccess<'de>>(
        self,
        mut map: A,
    ) -> Result<ModelCollider, A::Error> {
        let mut shape: Option<String> = None;
        let mut from: Option<Option<String>> = None;
        let mut resolution: Option<Option<u32>> = None;
        let mut max_parts: Option<Option<u32>> = None;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "shape" => {
                    if shape.is_some() {
                        return Err(<A::Error as serde::de::Error>::custom(
                            "the collider says `shape` twice",
                        ));
                    }
                    shape = Some(map.next_value()?);
                }
                "from" => {
                    if from.is_some() {
                        return Err(<A::Error as serde::de::Error>::custom(
                            "the collider says `from` twice",
                        ));
                    }
                    from = Some(map.next_value_seed(MeshName)?);
                }
                "resolution" => {
                    if resolution.is_some() {
                        return Err(<A::Error as serde::de::Error>::custom(
                            "the collider says `resolution` twice",
                        ));
                    }
                    resolution = Some(map.next_value_seed(Setting("resolution"))?);
                }
                "max_parts" => {
                    if max_parts.is_some() {
                        return Err(<A::Error as serde::de::Error>::custom(
                            "the collider says `max_parts` twice",
                        ));
                    }
                    max_parts = Some(map.next_value_seed(Setting("max_parts"))?);
                }
                other => {
                    return Err(<A::Error as serde::de::Error>::custom(format!(
                        "unknown field `{other}` in the collider, expected `shape`, `from`, \
                         `resolution` or `max_parts`"
                    )));
                }
            }
        }
        let Some(shape) = shape else {
            return Err(<A::Error as serde::de::Error>::custom(
                "the collider says no `shape`: expected `{\"shape\": \"convex\"}`",
            ));
        };
        let (resolution, max_parts) = (resolution.flatten(), max_parts.flatten());
        match shape.as_str() {
            "convex" => {
                if resolution.is_some() || max_parts.is_some() {
                    return Err(<A::Error as serde::de::Error>::custom(
                        "the collider is `convex`, which takes a `from` and no `resolution` or \
                         `max_parts`: those are the `decomposed` collider's",
                    ));
                }
                Ok(ModelCollider::Convex {
                    from: from.flatten(),
                })
            }
            "decomposed" => {
                if from.is_some() {
                    return Err(<A::Error as serde::de::Error>::custom(
                        "the collider is `decomposed`, which takes every collision mesh of the \
                         asset and no `from`: that is the `convex` collider's",
                    ));
                }
                Ok(ModelCollider::Decomposed(Decompose {
                    resolution,
                    max_parts,
                }))
            }
            other => Err(<A::Error as serde::de::Error>::custom(format!(
                "unknown shape `{other}` in the collider, expected `convex` or `decomposed`; a \
                 box, a mesh, a trimesh, `none` or `auto` is written as a string, as \
                 `\"collider\": \"box\"`"
            ))),
        }
    }
}

impl<'de> Deserialize<'de> for ModelCollider {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ColliderVisitor)
    }
}

fn default_model_scale() -> f64 {
    1.0
}

/// What a model entity glows with: an emissive colour and strength for every material of that
/// one instance, in place of what the asset's materials say (the glTF `emissiveFactor` and
/// `KHR_materials_emissive_strength` of each). A window lit warm behind the shutters, a lamp,
/// a lit shopfront: no variant asset needed. Not light for the scene around it: that is a
/// `light` component.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Emissive {
    /// The emissive colour, linear RGB, 0 to 1 on every axis.
    pub color: [f32; 3],
    /// How strongly it glows: the strength of every material of this instance, 0 to
    /// [`EMISSIVE_STRENGTH_MAX`]. As in the file, a colour of 1 at 1 is a surface of
    /// 1000 cd/m2: a window a few units, a lamp tens.
    pub strength: f64,
}

/// A glTF model of a pack (`assets/<asset>`), drawn with its materials and textures, standing
/// on the entity's position (the asset's origin is the entity's base), turned by its yaw and
/// sized by `scale` times the entity's scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// The asset's path inside the pack's `assets/` folder, ending in `.glb` or `.gltf`
    /// (`models/crate.glb`).
    pub asset: String,
    /// Uniform scale of the asset, on top of the entity's scale, 0.001 to 1000. Default 1.
    #[serde(default = "default_model_scale")]
    pub scale: f64,
    /// Whether characters are blocked by its collider. Default false.
    #[serde(default)]
    pub solid: bool,
    /// `box` (the asset's bounding box), `mesh` (the asset's own geometry, a box per
    /// `*_collider` node or per mesh of the file), `convex` (the convex hull of a mesh:
    /// `"convex"`, or `{"shape": "convex", "from": "<mesh>"}` for one mesh by name),
    /// `decomposed` (the convex parts of each collision mesh, for a model that moves:
    /// `"decomposed"`, or `{"shape": "decomposed", "resolution": 48, "max_parts": 8}`),
    /// `trimesh` (the triangles of each collision mesh: a ruin, an arch or an L-shaped wall;
    /// a fixed model only), `none`,
    /// or `auto` (the asset's own default, as its file says in `asset.extras.gamecraft.collider`;
    /// `box` when the file says nothing). Default `auto`.
    #[serde(default)]
    pub collider: ModelCollider,
    /// Whether it is drawn, with its attachments. `false`: drawn nowhere (not by the
    /// renderer, not in the far levels of a cell), while it still collides and still counts
    /// for rays, lines of sight and projectiles. Default true; written only when it is false.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub visible: bool,
    /// Where the asset's levels of detail give way to the next one, metres from the camera:
    /// the first ends level 0 (the finest), the second level 1, and so on, each farther than
    /// the one before. At most one fewer than the asset has levels; the ones left out follow
    /// the asset itself (its `extras.gamecraft`, else a rule from its size), which is also
    /// what applies when this is left out. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lod_distances_m: Option<Vec<f64>>,
    /// How far away the model is drawn, metres from the camera; beyond it nothing of it is
    /// drawn. Left out: the asset's own, else from its size. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw_distance_m: Option<f64>,
    /// Models mounted on this model's named sockets (glTF nodes `socket_<name>`), in the order
    /// given, each with what is mounted on its own sockets ([`crate::attachments`]): a mount
    /// tree at most [`MAX_ATTACHMENT_DEPTH`] deep. Default none; written only when there is one,
    /// so a world without attachments keeps its text and its hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// The gear a character wears, in the order it was put on ([`crate::gear`]): a plain list of
    /// items (`mesh`, `slot`, `layer`, `mount`, `hides`, `covers`, `wants_variant`,
    /// `first_person`, ...) that the picture dresses the character in: a skinned item follows
    /// every pose, a rigid one its mount socket's joint. Default none; written only when
    /// there is one, so a world without gear keeps its text and its hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wears: Vec<crate::gear::Worn>,
    /// What this one entity glows with, in place of the emissive colour and strength of its
    /// asset's materials ([`Emissive`]); its attachments keep their own. Left out: the asset's
    /// own. Not written when left out, so a world that does not use it keeps its text and its
    /// hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive: Option<Emissive>,
}

impl Model {
    /// The component that shows `asset` (a path inside a pack's `assets/` folder) as it comes:
    /// scale 1, not solid, its bounding box as the collider, drawn, the asset's own distances,
    /// no attachments.
    pub fn of(asset: impl Into<String>) -> Model {
        Model {
            asset: asset.into(),
            scale: 1.0,
            solid: false,
            collider: ModelCollider::Box,
            visible: true,
            lod_distances_m: None,
            draw_distance_m: None,
            attachments: Vec::new(),
            wears: Vec::new(),
            emissive: None,
        }
    }

    /// The attachment at `path` below this model (each name a socket of the attachment it is
    /// on; the first one of this model's own attachments).
    pub fn attachment(&self, path: &[String]) -> Option<&Attachment> {
        crate::attachments::walk(self, path).and_then(|chain| chain.last().copied())
    }

    /// The attachment at `path` below this model, to change.
    pub fn attachment_mut(&mut self, path: &[String]) -> Option<&mut Attachment> {
        // Where each step lies in its list, found by a shared read; then one mutable walk.
        let mut steps = Vec::with_capacity(path.len());
        let mut list: &[Attachment] = &self.attachments;
        for socket in path {
            let i = list.iter().position(|a| a.socket == *socket)?;
            steps.push(i);
            list = &list.get(i)?.attachments;
        }
        let (&first, rest) = steps.split_first()?;
        let mut at = self.attachments.get_mut(first)?;
        for &i in rest {
            at = at.attachments.get_mut(i)?;
        }
        Some(at)
    }

    /// What the attachments of this model weigh together, kilograms: every `mass_kg` the
    /// mount tree declares ([`Attachment::mass_kg`]), depth first in the order the file
    /// lists them. 0 for a model without attachments, and for one whose attachments declare
    /// no mass. What a character carrying the entity counts, through its `load` curve.
    pub fn carried_mass_kg(&self) -> f64 {
        fn below(list: &[Attachment]) -> f64 {
            list.iter()
                .map(|a| a.mass_kg.unwrap_or(0.0) + below(&a.attachments))
                .sum()
        }
        below(&self.attachments)
    }

    /// The list of attachments that holds the one at `path`: the list of the attachment at
    /// `path` itself (what is mounted on it), the model's own list for an empty `path`.
    pub fn attachments_at_mut(&mut self, path: &[String]) -> Option<&mut Vec<Attachment>> {
        if path.is_empty() {
            return Some(&mut self.attachments);
        }
        Some(&mut self.attachment_mut(path)?.attachments)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if !is_model_path(&self.asset) {
            let shown: String = self.asset.chars().take(MAX_ASSET_PATH_CHARS + 8).collect();
            return Err(ctx.invalid(
                "model.asset",
                format!("{shown:?}"),
                format!(
                    "it must be a path inside the pack's assets/ folder ending in .glb or \
                     .gltf, 1 to {MAX_ASSET_PATH_CHARS} ASCII letters, digits, `-`, `_`, `.` \
                     and `/`, without `..`, such as \"models/crate.glb\""
                ),
            ));
        }
        ctx.range("model.scale", self.scale, SCALE_MIN, SCALE_MAX, "")?;
        if let ModelCollider::Decomposed(Decompose {
            resolution,
            max_parts,
        }) = self.collider
        {
            if let Some(resolution) = resolution {
                ctx.range(
                    "model.collider.resolution",
                    f64::from(resolution),
                    f64::from(DECOMPOSE_RESOLUTION_MIN),
                    f64::from(DECOMPOSE_RESOLUTION_MAX),
                    " (voxels along the longest side of the mesh)",
                )?;
            }
            if let Some(max_parts) = max_parts {
                ctx.range(
                    "model.collider.max_parts",
                    f64::from(max_parts),
                    1.0,
                    f64::from(DECOMPOSE_PARTS_MAX),
                    " (convex parts a mesh is split into)",
                )?;
            }
        }
        if let ModelCollider::Convex { from: Some(from) } = &self.collider
            && (from.trim().is_empty() || from.chars().count() > MAX_COLLIDER_NAME_CHARS)
        {
            return Err(ctx.invalid(
                "model.collider.from",
                from.chars()
                    .take(MAX_COLLIDER_NAME_CHARS + 8)
                    .collect::<String>(),
                format!(
                    "it must name a mesh (or a node) of the asset, 1 to {MAX_COLLIDER_NAME_CHARS} \
                     characters, such as \"rock\"; leave it out for every collision mesh of the \
                     asset"
                ),
            ));
        }
        self.validate_lod(ctx)?;
        self.validate_emissive(ctx)?;
        crate::gear::validate(&self.wears, ctx)?;
        self.validate_attachments(ctx)
    }

    /// The emissive override: every channel from 0 to 1, the strength from 0 to
    /// [`EMISSIVE_STRENGTH_MAX`].
    fn validate_emissive(&self, ctx: Ctx) -> Result<(), WorldError> {
        let Some(emissive) = &self.emissive else {
            return Ok(());
        };
        for (channel, &c) in emissive.color.iter().enumerate() {
            ctx.range(
                || format!("model.emissive.color[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        ctx.range(
            "model.emissive.strength",
            emissive.strength,
            0.0,
            EMISSIVE_STRENGTH_MAX,
            "",
        )
    }

    /// The attachments: at most [`MAX_ATTACHMENTS`] on one entity, every socket of one list of
    /// siblings used once (a socket holds one attachment, so a path names one).
    fn validate_attachments(&self, ctx: Ctx) -> Result<(), WorldError> {
        let mut count = 0usize;
        for (i, a) in self.attachments.iter().enumerate() {
            a.validate(ctx, 1, &format!("model.attachments[{i}]"), &mut count)?;
        }
        check_siblings(ctx, "model.attachments", &self.attachments)?;
        Ok(())
    }
    /// The level-of-detail distances: at most one fewer than a model may have levels, each
    /// finite and above 0, each farther than the one before, and the last nearer than the draw
    /// distance when the component gives one (a level past it would never be drawn).
    fn validate_lod(&self, ctx: Ctx) -> Result<(), WorldError> {
        let Some(distances) = &self.lod_distances_m else {
            if let Some(draw) = &self.draw_distance_m {
                ctx.positive("model.draw_distance_m", *draw, " m")?;
            }
            return Ok(());
        };
        if distances.len() >= MAX_MODEL_LOD_LEVELS {
            return Err(ctx.invalid(
                "model.lod_distances_m",
                format!("{} distances", distances.len()),
                format!(
                    "it must hold at most {} (one fewer than the {} levels a model may have)",
                    MAX_MODEL_LOD_LEVELS - 1,
                    MAX_MODEL_LOD_LEVELS
                ),
            ));
        }
        let mut previous: Option<f64> = None;
        for (k, &d) in distances.iter().enumerate() {
            ctx.positive(|| format!("model.lod_distances_m[{k}]"), d, " m")?;
            if let Some(before) = previous
                && d <= before
            {
                return Err(ctx.invalid(
                    || format!("model.lod_distances_m[{k}]"),
                    d,
                    format!(
                        "it must be farther than the one before ({before} m): each coarser level \
                         takes over farther away"
                    ),
                ));
            }
            previous = Some(d);
        }
        if let (Some(&last), Some(&draw)) = (distances.last(), self.draw_distance_m.as_ref())
            && last >= draw
        {
            return Err(ctx.invalid(
                "model.lod_distances_m",
                last,
                format!(
                    "its last distance must be nearer than model.draw_distance_m ({draw} m), or \
                     the coarsest level is never drawn"
                ),
            ));
        }
        if let Some(draw) = &self.draw_distance_m {
            ctx.positive("model.draw_distance_m", *draw, " m")?;
        }
        Ok(())
    }
}

/// No two attachments of one list share a socket: `attachment.add` to a mounted socket is
/// refused, and a file that does it is refused too, so a path names one attachment.
pub(crate) fn check_siblings(ctx: Ctx, field: &str, list: &[Attachment]) -> Result<(), WorldError> {
    for (i, a) in list.iter().enumerate() {
        if list.iter().take(i).any(|b| b.socket == a.socket) {
            return Err(ctx.invalid(
                || format!("{field}[{i}].socket"),
                format!("{:?}", a.socket),
                format!(
                    "the socket `{}` already holds an attachment of this list; a socket holds one \
                     attachment (swap it with attachment.set)",
                    a.socket
                ),
            ));
        }
        check_siblings(ctx, &format!("{field}[{i}].attachments"), &a.attachments)?;
    }
    Ok(())
}

/// Longest name of the mesh a `convex` collider's `from` gives, in characters: a node's or a
/// mesh's name in the file.
pub const MAX_COLLIDER_NAME_CHARS: usize = 200;

/// A collider part of an entity's model, placed for the entity in the world
/// ([`crate::World::model_parts_placed`]).
#[derive(Clone, Debug, PartialEq)]
pub enum ModelPart {
    /// A box: the asset's bounding box, or one of its collision parts.
    Box(ModelBox),
    /// The convex hull of a collision mesh of the asset, its corners on the world axes
    /// ([`ConvexHull::placed`]).
    Hull(ConvexHull),
    /// The triangles of a collision mesh of the asset on the world axes ([`TriMesh::placed`]).
    Mesh(TriMesh),
}

impl ModelPart {
    /// The box as it is, or for a hull or a mesh the box around it in the entity's frame
    /// (turned as the entity is): a conservative box, for what only meets boxes. `None` when
    /// the entity has no model or a number is not finite.
    pub fn box_around(&self, entity: &Entity) -> Option<ModelBox> {
        match self {
            ModelPart::Box(b) => Some(*b),
            ModelPart::Hull(hull) => box_around_points(entity, hull.points().iter().copied()),
            ModelPart::Mesh(mesh) => box_around_points(entity, mesh.positions.iter().copied()),
        }
    }
}

/// The box around `points` on the world axes, in the frame of `entity` (turned as it is),
/// placed back for it: what a hull or a mesh is to what only meets boxes. `None` when the
/// entity has no model or a number is not finite.
fn box_around_points(entity: &Entity, points: impl Iterator<Item = [f64; 3]>) -> Option<ModelBox> {
    entity.model()?;
    let orientation = entity.orientation();
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for point in points {
        let [px, py, pz] = entity.position;
        let local = orientation.unturn([point[0] - px, point[1] - py, point[2] - pz]);
        for k in 0..3 {
            if let (Some(low), Some(high), Some(value)) =
                (lo.get_mut(k), hi.get_mut(k), local.get(k).copied())
            {
                *low = low.min(value);
                *high = high.max(value);
            }
        }
    }
    let mut center = [0.0; 3];
    let mut half = [0.0; 3];
    for k in 0..3 {
        if let (Some(c), Some(h), Some(l), Some(hi_k)) =
            (center.get_mut(k), half.get_mut(k), lo.get(k), hi.get(k))
        {
            *c = (l + hi_k) / 2.0;
            *h = (hi_k - l) / 2.0;
        }
    }
    let [cx, cy, cz] = center;
    let [wx, wy, wz] = orientation.turn([cx, cy, cz]);
    let [px, py, pz] = entity.position;
    let out = ModelBox {
        center: [px + wx, py + wy, pz + wz],
        half,
        yaw_deg: entity.rotation_y_deg,
        pitch_deg: entity.pitch_deg,
        roll_deg: entity.roll_deg,
    };
    let finite = out.center.iter().chain(&out.half).all(|v| v.is_finite());
    finite.then_some(out)
}

/// [`ModelCollider::Box`], as a place to point at when a model has no default of its own.
pub(crate) fn the_box() -> &'static ModelCollider {
    &THE_BOX
}

/// The convex hull of one collision mesh of a model asset, in the asset's own axes (Y up; the
/// origin is the entity's base): what the `convex` collider collides as
/// ([`ModelCollider::Convex`]). Derived from the asset by the host ([`crate::hull`]), handed
/// over with [`crate::World::set_model_hulls`], never written to the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelHull {
    /// The name of the mesh it is the hull of: its node's name, else its mesh's (what
    /// `from` names).
    pub name: String,
    /// What it is made of: the name its node declares in `extras.gamecraft.material` (an
    /// entry of a world's `materials`); `None` where it declares none.
    pub material: Option<String>,
    /// The hull: its corners and its triangles.
    pub hull: ConvexHull,
}

impl ModelHull {
    /// Whether it can be used: a name of 1 to [`MAX_COLLIDER_NAME_CHARS`] characters and a
    /// valid hull ([`ConvexHull::is_valid`]).
    pub fn is_valid(&self) -> bool {
        let name = self.name.trim();
        !name.is_empty() && name.chars().count() <= MAX_COLLIDER_NAME_CHARS && self.hull.is_valid()
    }
}

/// What the host measured of a model asset for the `convex` collider: a hull per collision
/// mesh, and why a mesh has none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelHulls {
    /// The hulls, in the file's node order; at most [`MAX_MODEL_PARTS`].
    pub hulls: Vec<ModelHull>,
    /// Why a collision mesh has no hull, one sentence each, naming the mesh (it is flat, on a
    /// line, or its hull has too many corners). Empty when nothing is wrong.
    pub notes: Vec<String>,
}

/// The triangles of one collision mesh of a model asset, in the asset's own axes (Y up; the
/// origin is the entity's base): what the `trimesh` collider collides as
/// ([`ModelCollider::Trimesh`]). Derived from the asset by the host
/// ([`gamecraft_project::inspect`]), handed over with [`crate::World::set_model_meshes`],
/// never written to the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelMesh {
    /// The name of the mesh: its node's name, else its mesh's (as a `convex` collider's `from`
    /// would name it).
    pub name: String,
    /// What it is made of: the name its node declares in `extras.gamecraft.material` (an
    /// entry of a world's `materials`); `None` where it declares none.
    pub material: Option<String>,
    /// The triangles, where the node places them.
    pub mesh: TriMesh,
}

impl ModelMesh {
    /// Whether it can be used: a name of 1 to [`MAX_COLLIDER_NAME_CHARS`] characters and a
    /// valid mesh ([`TriMesh::is_valid`]).
    pub fn is_valid(&self) -> bool {
        let name = self.name.trim();
        !name.is_empty() && name.chars().count() <= MAX_COLLIDER_NAME_CHARS && self.mesh.is_valid()
    }
}

/// What the host measured of a model asset for the `trimesh` collider: the triangles of each
/// collision mesh, and why a mesh has none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelMeshes {
    /// The meshes, in the file's node order; at most [`MAX_MODEL_PARTS`], and
    /// [`crate::trimesh::MAX_MODEL_TRIANGLES`] triangles together.
    pub meshes: Vec<ModelMesh>,
    /// Why a collision mesh is left out, one sentence each naming the mesh (it has no
    /// triangle, or more than a collision mesh may hold). Empty when nothing is wrong.
    pub notes: Vec<String>,
}

/// The local bounding box of a model asset, metres, in the asset's own axes (Y up; the origin
/// is the entity's base). Derived from the asset by the host.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelBounds {
    /// The smallest x, y and z of the asset's triangles.
    pub min: [f64; 3],
    /// The largest x, y and z of the asset's triangles.
    pub max: [f64; 3],
}

impl ModelBounds {
    /// Whether every number is finite and `min <= max` on every axis.
    pub fn is_valid(&self) -> bool {
        self.min
            .iter()
            .zip(&self.max)
            .all(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo <= hi)
    }
}

/// The box around the triangles of a model's named node, where the rest pose has them: in
/// the asset's own axes, over every level of detail of the node. What a loose part's collider
/// is derived from ([`gamecraft_world::combat::Ejects`], `docs/design/clips.md`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeBounds {
    /// The smallest x, y and z of the node's triangles.
    pub min: [f64; 3],
    /// The largest x, y and z of the node's triangles.
    pub max: [f64; 3],
}

impl NodeBounds {
    /// Whether every number is finite and `min <= max` on every axis.
    pub fn is_valid(&self) -> bool {
        self.min
            .iter()
            .zip(&self.max)
            .all(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo <= hi)
    }

    /// The middle of the box.
    pub fn center(&self) -> [f64; 3] {
        let mut out = [0.0; 3];
        for k in 0..3 {
            if let (Some(lo), Some(hi), Some(c)) =
                (self.min.get(k), self.max.get(k), out.get_mut(k))
            {
                *c = (lo + hi) / 2.0;
            }
        }
        out
    }

    /// Half the box's size on each axis.
    pub fn half(&self) -> [f64; 3] {
        let mut out = [0.0; 3];
        for k in 0..3 {
            if let (Some(lo), Some(hi), Some(h)) =
                (self.min.get(k), self.max.get(k), out.get_mut(k))
            {
                *h = (hi - lo) / 2.0;
            }
        }
        out
    }
}

/// A named node of a model asset, as the host measured it in the asset's own axes: where the
/// rest pose puts its origin and how it is turned there, and the box around its triangles
/// ([`NodeBounds`]) when it has any (`None` for an empty node, a socket). A node with levels
/// of detail (`case_LOD0`, `case_LOD1`, ...) is one entry under its base name, at its finest
/// level's frame. What a launcher's loose parts start from and collide as
/// ([`crate::World::set_model_nodes`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodePart {
    /// The node's origin, metres.
    pub position: [f64; 3],
    /// Its turn, a unit quaternion `[x, y, z, w]`.
    pub rotation: [f64; 4],
    /// The box around its triangles; `None` for a node without geometry.
    pub bounds: Option<NodeBounds>,
}

impl NodePart {
    /// Whether its frame is finite and its box, when it has one, is valid.
    pub fn is_valid(&self) -> bool {
        self.position
            .iter()
            .chain(&self.rotation)
            .all(|v| v.is_finite())
            && self.bounds.is_none_or(|b| b.is_valid())
    }
}

/// The named nodes of one model asset, by base name.
pub type NodeParts = BTreeMap<String, NodePart>;

/// Every named node the host measured of every model asset: by asset path, then by base name.
pub type Nodes = BTreeMap<String, NodeParts>;

/// Most named nodes measured of one asset; more are not kept (a model of thousands of named
/// nodes has none beyond the first, said by the host).
pub const MAX_MODEL_NODES: usize = 4096;

/// A clip a model's file holds, as the host read it: what `anim.play` needs to time a play of
/// it (how long it is, whether it was made to loop). Derived data, handed over with
/// [`crate::World::set_model_clips`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelClip {
    /// Its name, as the file names the animation.
    pub name: String,
    /// Its length in seconds, 0 to [`MAX_CLIP_DURATION_S`].
    pub duration_s: f64,
    /// Whether it was made to loop (`extras.gamecraft.loop`).
    pub loops: bool,
    /// What the file says of it as a fall, with the box the host measured in its last key;
    /// `None` for a clip that is none.
    pub fall: Option<Box<crate::collapse::ClipFall>>,
}

impl ModelClip {
    /// Whether its name is not empty, its length is finite and in range: what is kept of what
    /// the host handed over.
    pub fn is_valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.duration_s.is_finite()
            && (0.0..=MAX_CLIP_DURATION_S).contains(&self.duration_s)
            && self.fall.as_ref().is_none_or(|fall| fall.is_valid())
    }
}

/// The clips of one model asset, in the file's order.
pub type ModelClipsOfAsset = Vec<ModelClip>;

/// Every clip of every model asset the host read: by asset path.
pub type ModelClips = BTreeMap<String, ModelClipsOfAsset>;

/// Most clips kept of one asset.
pub const MAX_MODEL_CLIPS: usize = 512;

/// The longest clip the host hands over, seconds: a longer one is left out.
pub const MAX_CLIP_DURATION_S: f64 = 3600.0;

/// A model's collider in the world: a box turned like its entity. The parts of an asset are
/// boxes in the asset's own axes, unturned (every angle 0).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelBox {
    /// World centre of the box.
    pub center: [f64; 3],
    /// Half extents along the box's own x, y and z.
    pub half: [f64; 3],
    /// The turn about +Y, degrees (the entity's `rotation_y_deg`).
    pub yaw_deg: f64,
    /// The pitch about the box's own +X after the yaw, degrees (the entity's `pitch_deg`).
    pub pitch_deg: f64,
    /// The roll about the box's own +Z after the pitch, degrees (the entity's `roll_deg`).
    pub roll_deg: f64,
}

impl ModelBox {
    /// How the box is turned, as its entity is.
    pub fn orientation(&self) -> Orientation {
        Orientation {
            yaw_deg: self.yaw_deg,
            pitch_deg: self.pitch_deg,
            roll_deg: self.roll_deg,
        }
    }
}

impl ModelBox {
    /// The collider box of `entity`'s model with the asset's `bounds`: the bounds times
    /// `model.scale` and the entity's scale, axis by axis, turned by the entity's yaw about its
    /// position. `None` when the entity has no model, its collider is `none` or a number is not
    /// finite.
    pub fn of(entity: &Entity, bounds: &ModelBounds) -> Option<ModelBox> {
        let model = entity.model()?;
        if model.collider == ModelCollider::None || !bounds.is_valid() {
            return None;
        }
        let [x0, y0, z0] = bounds.min;
        let [x1, y1, z1] = bounds.max;
        let [sx, sy, sz] = entity.scale.times([model.scale; 3]);
        // The same products in the same order as before the parts existed: a model with the
        // `box` collider hashes as it did.
        let (cx, cy, cz) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (z0 + z1) / 2.0);
        let (hx, hy, hz) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0, (z1 - z0) / 2.0);
        Self::placed(entity, [cx, cy, cz], [hx, hy, hz], [sx, sy, sz])
    }

    /// A box of the asset's own axes, centred on `center` with half extents `half`, placed for
    /// `entity`'s model: times `model.scale` and the entity's scale, axis by axis, turned by
    /// the entity's yaw about its position. `None` when the entity has no model or a number is
    /// not finite.
    pub fn part(entity: &Entity, center: [f64; 3], half: [f64; 3]) -> Option<ModelBox> {
        let model = entity.model()?;
        let scale = entity.scale.times([model.scale; 3]);
        Self::placed(entity, center, half, scale)
    }

    /// `center` and `half` of the asset's axes, each times its scale, turned by the entity's
    /// yaw about its position; the box's own turn stays 0 (its axes are the entity's).
    fn placed(
        entity: &Entity,
        center: [f64; 3],
        half: [f64; 3],
        scale: [f64; 3],
    ) -> Option<ModelBox> {
        let [sx, sy, sz] = scale;
        let [cx, cy, cz] = center;
        let [hx, hy, hz] = half;
        let (lx, ly, lz) = (cx * sx, cy * sy, cz * sz);
        let half = [hx * sx, hy * sy, hz * sz];
        // Local to world: counter-clockwise seen from above, as the simulation's solids turn,
        // and tilted as the entity is (upright, the same products as there always were).
        let [wx, wy, wz] = entity.orientation().turn([lx, ly, lz]);
        let [px, py, pz] = entity.position;
        let out = ModelBox {
            center: [px + wx, py + wy, pz + wz],
            half,
            yaw_deg: entity.rotation_y_deg,
            pitch_deg: entity.pitch_deg,
            roll_deg: entity.roll_deg,
        };
        let finite = out.center.iter().chain(&out.half).all(|v| v.is_finite());
        finite.then_some(out)
    }
}
