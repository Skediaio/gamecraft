//! How the `decomposed` collider splits the triangles of a model's collision meshes into
//! convex parts ([`Decompose`]): what a model's collider says of it, and a decomposition made
//! with it ([`ModelDecomposition`]).
//!
//! The parts are derived data (AGENTS.md, rule 2). A document names only the settings; the
//! simulation makes the parts from the triangles the host hands over for the `trimesh`
//! collider ([`crate::World::set_model_meshes`]), the first time a model of an asset takes the
//! collider, and hands them to the world ([`crate::World::set_model_decompositions`]), as a
//! host may hand them over ready-made. Nothing of it is written to the file. The same
//! triangles and the same settings give the same parts on every run and on every platform, so
//! a world of decomposed bodies hashes to the bit, natively and in the browser.

use crate::limits::{
    DECOMPOSE_MAX_PARTS, DECOMPOSE_PARTS_MAX, DECOMPOSE_RESOLUTION, DECOMPOSE_RESOLUTION_MAX,
    DECOMPOSE_RESOLUTION_MIN,
};
use crate::{ModelHull, ModelHulls, ModelMesh};

/// How a `decomposed` collider splits a mesh, and what a decomposition was made with: how fine
/// the mesh is sampled and how many parts it is cut into at most. Left out, each takes its
/// default ([`DECOMPOSE_RESOLUTION`], [`DECOMPOSE_MAX_PARTS`]). The document refuses a value
/// outside its range ([`Decompose::is_valid`]), naming the field, and [`Decompose::resolved`]
/// keeps one that came from elsewhere inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Decompose {
    /// Voxels along the longest side of the mesh, [`DECOMPOSE_RESOLUTION_MIN`] to
    /// [`DECOMPOSE_RESOLUTION_MAX`]; `None` for [`DECOMPOSE_RESOLUTION`]. A finer grid finds
    /// smaller hollows and thinner walls, and costs more, once, when the parts are made.
    pub resolution: Option<u32>,
    /// Most convex parts the mesh is split into, 1 to [`DECOMPOSE_PARTS_MAX`]; `None` for
    /// [`DECOMPOSE_MAX_PARTS`]. A body carries one collider per part: fewer is cheaper to step
    /// and coarser to the mesh.
    pub max_parts: Option<u32>,
}

impl Decompose {
    /// Both left out: both defaults.
    pub const DEFAULT: Self = Self {
        resolution: None,
        max_parts: None,
    };

    /// The settings a decomposition made with `resolution` and `max_parts` is kept under, both
    /// as [`Decompose::resolved`] gives them (within their range): it resolves to the same two.
    pub const fn of(resolution: u32, max_parts: u32) -> Self {
        Self {
            resolution: Some(resolution),
            max_parts: Some(max_parts),
        }
    }

    /// Whether each value is left out or within its range.
    pub fn is_valid(self) -> bool {
        self.resolution
            .is_none_or(|n| (DECOMPOSE_RESOLUTION_MIN..=DECOMPOSE_RESOLUTION_MAX).contains(&n))
            && self
                .max_parts
                .is_none_or(|n| (1..=DECOMPOSE_PARTS_MAX).contains(&n))
    }

    /// Both as they are used: a value left out takes its default, and one outside its range
    /// (which no document holds, but a hand-over might) its nearest end.
    pub fn resolved(self) -> (u32, u32) {
        let resolution = self
            .resolution
            .unwrap_or(DECOMPOSE_RESOLUTION)
            .clamp(DECOMPOSE_RESOLUTION_MIN, DECOMPOSE_RESOLUTION_MAX);
        let max_parts = self
            .max_parts
            .unwrap_or(DECOMPOSE_MAX_PARTS)
            .clamp(1, DECOMPOSE_PARTS_MAX);
        (resolution, max_parts)
    }
}

/// The convex parts of the collision meshes of a model asset, as a `decomposed` collider takes
/// them ([`crate::ModelCollider::Decomposed`]): every part of every collision mesh that has
/// any, each with the name and the material of its mesh, and why a mesh has none.
///
/// Derived data (AGENTS.md, rule 2): the simulation makes it, through the physics adapter,
/// from the triangles the host hands over for the `trimesh` collider
/// ([`crate::World::set_model_meshes`]), the first time a model of the asset takes the
/// collider with these settings; a host may hand it over ready-made instead
/// ([`crate::World::set_model_decompositions`]). It is never written to a document.
/// [`Self::meshes`] keeps the triangles it was made from, which is how a later world tells
/// whether the parts are still the asset's.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelDecomposition {
    /// Voxels along the longest side of each mesh the parts were found on.
    pub resolution: u32,
    /// Most parts each mesh was split into.
    pub max_parts: u32,
    /// The collision meshes of the asset as they were when the parts were made.
    pub meshes: Vec<ModelMesh>,
    /// The parts, in the order of the asset's meshes and, within a mesh, from its lowest
    /// corner; and why a mesh has none (it has no triangle, it is flat or on a line, it has
    /// too many triangles, or nothing convex came of it).
    pub parts: ModelHulls,
}

impl ModelDecomposition {
    /// Whether it can be collided with: both settings within their range, at least one mesh
    /// it was made from, each valid, and every part a valid hull.
    pub fn is_valid(&self) -> bool {
        Decompose::of(self.resolution, self.max_parts).is_valid()
            && !self.meshes.is_empty()
            && self.meshes.iter().all(ModelMesh::is_valid)
            && self.parts.hulls.iter().all(ModelHull::is_valid)
    }
}
