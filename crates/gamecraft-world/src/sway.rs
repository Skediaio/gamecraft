//! The `sway` block of a [`Character`](crate::Character): how far its sight line wanders.

use crate::error::Ctx;
use crate::limits::{SWAY_CROUCH_MRAD, SWAY_MAX_MRAD, SWAY_PRONE_MRAD, SWAY_STAND_MRAD};
use crate::{Character, WorldError};
use serde::{Deserialize, Serialize};

fn is_stand(v: &f64) -> bool {
    v.to_bits() == SWAY_STAND_MRAD.to_bits()
}

fn is_crouch(v: &f64) -> bool {
    v.to_bits() == SWAY_CROUCH_MRAD.to_bits()
}

fn is_prone(v: &f64) -> bool {
    v.to_bits() == SWAY_PRONE_MRAD.to_bits()
}

/// The `sway` block of a [`Character`](crate::Character): how far its sight line wanders
/// while it holds a launcher, in each stance: the amplitude, milliradians, of the slow wander
/// the simulation adds to the look of every shot and the window draws (`docs/design/ballistics.md`,
/// *The sway of the sight line*). Each field is written only when it is not the engine's own
/// number; a character without the block sways by those (`limits`: 2, 1.2 and 0.5 mrad). A
/// block of zeros is a rifle fixed in a rest: nothing wanders.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sway {
    /// Standing, milliradians, 0 to [`SWAY_MAX_MRAD`]. Default [`SWAY_STAND_MRAD`].
    #[serde(skip_serializing_if = "is_stand")]
    pub stand_mrad: f64,
    /// Crouched, milliradians, 0 to [`SWAY_MAX_MRAD`]. Default [`SWAY_CROUCH_MRAD`].
    #[serde(skip_serializing_if = "is_crouch")]
    pub crouch_mrad: f64,
    /// Prone, milliradians, 0 to [`SWAY_MAX_MRAD`]. Default [`SWAY_PRONE_MRAD`].
    #[serde(skip_serializing_if = "is_prone")]
    pub prone_mrad: f64,
}

impl Default for Sway {
    /// The engine's numbers.
    fn default() -> Self {
        Sway {
            stand_mrad: SWAY_STAND_MRAD,
            crouch_mrad: SWAY_CROUCH_MRAD,
            prone_mrad: SWAY_PRONE_MRAD,
        }
    }
}

impl Sway {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (field, value) in [
            ("character.sway.stand_mrad", self.stand_mrad),
            ("character.sway.crouch_mrad", self.crouch_mrad),
            ("character.sway.prone_mrad", self.prone_mrad),
        ] {
            ctx.range(field, value, 0.0, SWAY_MAX_MRAD, " milliradians")?;
        }
        Ok(())
    }
}

impl Character {
    /// The amplitude of the sway of this character's sight line standing, crouched and prone,
    /// milliradians: its `sway` block's numbers, else the engine's.
    pub fn sway_mrad(&self) -> Sway {
        self.sway.unwrap_or_default()
    }
}
