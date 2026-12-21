//! Breaking: the `breakable` component (`docs/design/physics.md`, *Felling and breaking*).
//!
//! An entity with a `breakable` component is replaced by its pieces when it breaks: by
//! `entity.break`, or by the simulation when a hit takes its `health` to 0. The pieces are
//! data: how many there are, the seed that lays them out and shares the volume out, and the
//! material they are made of. The simulation breaks it: it takes the entity out of the world
//! and puts the pieces in as dynamic bodies whose volumes add up to the original's, the same
//! for the same seed on every platform. What is broken is gone from the document and the
//! pieces are in it, so a saved world keeps the result.
//!
//! The entity needs a `shape` of a box, a sphere or a cylinder: the pieces are cubes whose
//! volumes together are that shape's, and they take its colour. Not on a character.

use crate::error::{Ctx, WorldError};
use crate::limits::{BREAK_PIECES_MAX, MAX_MATERIAL_NAME_CHARS};
use crate::material::is_material_name;
use serde::{Deserialize, Serialize};

/// What an entity breaks into.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Breakable {
    /// How many pieces it breaks into, 1 to [`BREAK_PIECES_MAX`]. Default 8.
    pub count: u32,
    /// The seed the pieces are laid out and their volumes shared out from: the same seed gives
    /// the same pieces, to the bit, on every platform. Default 0.
    pub seed: u64,
    /// What the pieces are made of: the name of a material of the world's `materials`. Each
    /// piece gets it as its `material` component (a round meets it as that material), and the
    /// material's `density_kg_m3` weighs the piece; a material the world does not have, or
    /// none given, weighs the pieces as a body without a mass (500 kg/m3) and names none.
    /// Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
}

impl Default for Breakable {
    fn default() -> Self {
        Breakable {
            count: 8,
            seed: 0,
            material: None,
        }
    }
}

impl Breakable {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.count == 0 || self.count > BREAK_PIECES_MAX {
            return Err(ctx.invalid(
                "breakable.count",
                self.count,
                format!("it must be from 1 to {BREAK_PIECES_MAX}"),
            ));
        }
        if let Some(material) = &self.material
            && !is_material_name(material)
        {
            return Err(ctx.invalid(
                "breakable.material",
                material,
                format!(
                    "it must name a material: 1 to {MAX_MATERIAL_NAME_CHARS} ASCII letters, \
                     digits, `-` and `_`, such as \"granite\"; the name is an entry of the \
                     world's `materials`"
                ),
            ));
        }
        Ok(())
    }
}
