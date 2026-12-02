//! Separable parts of a launcher in a picture (`docs/design/clips.md`): the parts the
//! simulation holds at a state, the parts that came loose into the world, and the nodes of a
//! weapon's own model that are out while their parts are. The host hands them over after
//! every tick ([`crate::WorldRenderer::set_held_parts`],
//! [`crate::WorldRenderer::set_loose_parts`], [`crate::WorldRenderer::set_out_nodes`]);
//! nothing of them is kept in a document or hashed.
//!
//! A part's node is named by its base name: the node's name without a `_LOD<n>` suffix, so
//! every level of detail of it is meant.

use glam::{DMat4, DQuat, DVec3};

/// A held part of a launcher's model: the node it is, and the clip whose last pose it holds
/// (the clip its state names in `launcher.parts`). A state without a clip is data only: the
/// node is drawn as it rests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldPart {
    /// The node, by base name.
    pub node: String,
    /// The clip whose last pose the part holds, by name; `None` for a state without one.
    pub clip: Option<String>,
}

/// A loose part in the world, as the simulation has it: the node's mesh of a launcher's model,
/// drawn where the part's body lies.
#[derive(Clone, Debug, PartialEq)]
pub struct LoosePart {
    /// The model the node is of, by its asset path (a pack's `assets/` folder).
    pub asset: String,
    /// The node, by base name.
    pub node: String,
    /// Where the node's frame is in the world, metres.
    pub position: [f64; 3],
    /// How the node's frame is turned: a unit quaternion, `(x, y, z, w)`.
    pub rotation: [f64; 4],
}

impl LoosePart {
    /// The node's frame in the world: world space from the node's own axes.
    pub fn frame(&self) -> DMat4 {
        DMat4::from_rotation_translation(
            DQuat::from_array(self.rotation).normalize(),
            DVec3::from_array(self.position),
        )
    }
}

/// How many loose parts a picture draws at most: the simulation keeps at most as many
/// ([`crate::WorldRenderer::set_loose_parts`] drops the rest, in the order given).
pub const LOOSE_DRAWN_MAX: usize = 256;

/// A node's base name: its name without a `_LOD<n>` suffix.
pub(crate) fn base_name(name: &str) -> &str {
    gamecraft_project::lod::lod_name(name).map_or(name, |(base, _)| base)
}
