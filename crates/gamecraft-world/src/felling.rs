//! Felling: what a plant's component records once its trunk was cut (`docs/design/physics.md`,
//! *Felling and breaking*).
//!
//! A tree that is cut stays the same entity. Its `plant` component keeps its recipe (the
//! species, the seed, the growth) and records the felling in [`Felled`]: the way the trunk was
//! felled to fall, the entity the trunk became, and whether it still hangs on the stump. The
//! stump is the plant entity's own `shape`, a short solid cylinder of the trunk's width, so a
//! saved world keeps the felling and everything else is derived from it: while `hinged` is true
//! the simulation keeps the trunk's base at the stump's top and the trunk falls the way
//! `direction_deg` says; once it lies the simulation sets `hinged` false, and from then on the
//! trunk is a body like any other.
//!
//! How much a trunk weighs is the world's ([`Felling`], `physics.felling.wood_density_kg_m3`):
//! its cylinder's volume at that density.

use crate::EntityId;
use crate::error::{Ctx, WorldError};
use crate::limits::{MATERIAL_DENSITY_MAX_KG_M3, WOOD_DENSITY_DEFAULT_KG_M3};
use serde::{Deserialize, Serialize};

fn is_true(set: &bool) -> bool {
    *set
}

fn default_true() -> bool {
    true
}

/// The felling of a plant: the record its `plant` component keeps once its trunk was cut.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Felled {
    /// The way the trunk was felled to fall, its top's: degrees as an entity's yaw (0 towards
    /// -z, 90 towards -x; `plant.fell`). Any finite number; the simulation keeps the fall in
    /// the vertical plane through it.
    pub direction_deg: f64,
    /// The trunk: an entity of its own, a cylinder as long and as wide as the trunk was, with
    /// a `body` (the physics moves it from the moment it is made). `None` once the trunk is
    /// gone (removed, hauled away by a command): the stump stays and the plant is still felled.
    pub trunk: Option<EntityId>,
    /// Whether the trunk still hangs on the stump. True: the simulation hinges the trunk's
    /// base to the stump's top and it falls the way `direction_deg` says, from the lean it
    /// stands in; once it lies (its axis past horizontal by the simulation's release angle)
    /// the simulation sets this false, and the trunk is a body like any other that a machine
    /// or a character may push. False from the start: the trunk lies or stands free wherever
    /// it is. Default true; written only when false.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub hinged: bool,
}

impl Felled {
    /// The record of a trunk `trunk` felled to fall towards `direction_deg`, still hinged.
    pub fn hinged_to(direction_deg: f64, trunk: EntityId) -> Felled {
        Felled {
            direction_deg,
            trunk: Some(trunk),
            hinged: true,
        }
    }

    /// The same record, released from the stump.
    pub fn released(mut self) -> Felled {
        self.hinged = false;
        self
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.finite("plant.felled.direction_deg", self.direction_deg)
    }
}

/// The felling settings of a world (`physics.felling`): how much a felled trunk weighs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Felling {
    /// The density of a felled trunk's wood, kilograms per cubic metre, above 0 and at most
    /// [`MATERIAL_DENSITY_MAX_KG_M3`]: the trunk's body weighs its cylinder's volume at it.
    /// Green wood is 700 to 1100 (an oak about 1000), dry wood about half.
    pub wood_density_kg_m3: f64,
}

impl Felling {
    /// The density a felled trunk is weighed at, kilograms per cubic metre: the world's where
    /// it gives a usable one (finite and above 0: what the document accepts), else
    /// [`WOOD_DENSITY_DEFAULT_KG_M3`].
    pub fn density_kg_m3(&self) -> f64 {
        if self.wood_density_kg_m3.is_finite() && self.wood_density_kg_m3 > 0.0 {
            self.wood_density_kg_m3
        } else {
            WOOD_DENSITY_DEFAULT_KG_M3
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "physics.felling.wood_density_kg_m3",
            self.wood_density_kg_m3,
            0.001,
            MATERIAL_DENSITY_MAX_KG_M3,
            " kilograms per cubic metre",
        )
    }
}
