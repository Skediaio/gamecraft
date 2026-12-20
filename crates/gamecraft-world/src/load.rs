//! A load: the soil an entity carries (`docs/design/soil.md`, *The load*).
//!
//! A `load` component says how much loose soil an entity holds and of which soil: what a
//! bucket, a bed or a wagon holds. `soil.take` with `into` fills it and `soil.put` with `from`
//! empties it. Its mass is read by the physics (a rigid body weighs its load,
//! `gamecraft-sim`'s `colliders`) and by what a character carries ([`crate::World::carried_mass_kg`]);
//! nothing else reads a load in this step.

use crate::error::{Ctx, WorldError};
use crate::limits::{MAX_MATERIAL_NAME_CHARS, SOIL_VOLUME_MAX_M3};
use crate::material::is_material_name;
use serde::{Deserialize, Serialize};

/// A load of soil on an entity: `volume_m3` of the soil `soil`, weighing `mass_kg` (left out:
/// the soil's bulk density times the volume). A load a command filled from the ground keeps
/// the mass of what it took, which is that of a mix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoilLoad {
    /// How much loose soil the entity holds, cubic metres (above 0, at most
    /// [`SOIL_VOLUME_MAX_M3`]).
    pub volume_m3: f64,
    /// The soil, by name: one the world knows.
    pub soil: String,
    /// What it weighs, kilograms; left out, the soil's density times the volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
}

impl SoilLoad {
    /// A load of `volume_m3` of `soil` that weighs `mass_kg` (`None`: the soil's density times
    /// the volume).
    pub fn new(volume_m3: f64, soil: impl Into<String>, mass_kg: Option<f64>) -> Self {
        SoilLoad {
            volume_m3,
            soil: soil.into(),
            mass_kg,
        }
    }

    /// What the load weighs, kilograms: `mass_kg` where it is given, else `density_kg_m3`
    /// times the volume.
    pub fn weighs_kg(&self, density_kg_m3: f64) -> f64 {
        self.mass_kg.unwrap_or(self.volume_m3 * density_kg_m3)
    }

    /// Checks the volume and the name; whether the soil is known is checked with the world
    /// ([`crate::World::check`]), since the soils are the world's.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "load.volume_m3",
            self.volume_m3,
            0.0,
            SOIL_VOLUME_MAX_M3,
            " cubic metres",
        )?;
        if self.volume_m3 <= 0.0 || !self.volume_m3.is_finite() {
            return Err(ctx.invalid(
                "load.volume_m3",
                self.volume_m3,
                "it must be above 0; an entity that carries nothing has no load",
            ));
        }
        if !is_material_name(&self.soil) {
            return Err(ctx.invalid(
                "load.soil",
                &self.soil,
                format!(
                    "it must name a soil: 1 to {MAX_MATERIAL_NAME_CHARS} ASCII letters, digits, \
                     `-` and `_`, such as \"sand\""
                ),
            ));
        }
        if let Some(mass) = self.mass_kg {
            ctx.positive("load.mass_kg", mass, " kilograms")?;
        }
        Ok(())
    }
}
