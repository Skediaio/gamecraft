//! The `body` component: an entity the physics moves while a simulation runs
//! (`docs/design/physics.md`).

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{BODY_FRICTION_MAX, BODY_MASS_MAX_KG, BODY_MASS_MIN_KG};
use serde::{Deserialize, Serialize};

/// The density a body is homogeneous at when its component gives no `mass_kg`: kilograms per
/// cubic metre of its shape. [`DEFAULT_DENSITY_KG_M3`] is dry wood: a box of 1 m is 500 kg and
/// a cube of half a metre 62.5 kg.
pub const DEFAULT_DENSITY_KG_M3: f64 = 500.0;

/// The Coulomb friction of a body whose component gives none: the physics library's own
/// default.
pub const DEFAULT_FRICTION: f64 = 0.5;

/// The restitution of a body whose component gives none: it does not bounce.
pub const DEFAULT_RESTITUTION: f64 = 0.0;

/// A rigid body: while a simulation runs, the entity's `shape` (a box, a cylinder or a
/// sphere) or, without one, its `model`'s bounding box is a dynamic body of the physics. It
/// falls, tumbles, lands and sleeps, and every tick its position and its three angles are
/// written back into the entity. A character cannot be a body (it stands upright and moves by
/// its input), nor can a prefab's child (it moves with its parent), nor can an entity with
/// children (they would not follow the physics).
///
/// The body is homogeneous: with `mass_kg` it has that mass at the one density its shape
/// needs; without it, it has the mass of its shape's volume at [`DEFAULT_DENSITY_KG_M3`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Body {
    /// The body's mass, kilograms, [`BODY_MASS_MIN_KG`] to [`BODY_MASS_MAX_KG`]. Left out: its
    /// shape's volume at [`DEFAULT_DENSITY_KG_M3`]. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
    /// Coulomb friction, 0 (no grip) to [`BODY_FRICTION_MAX`]. Left out: [`DEFAULT_FRICTION`].
    /// Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<f64>,
    /// Restitution, 0 (no bounce) to 1 (bounces back to where it fell from). Left out:
    /// [`DEFAULT_RESTITUTION`]. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restitution: Option<f64>,
}

impl Body {
    /// The component with every field at its default: the mass of the shape's volume, the
    /// library's friction, no bounce.
    pub fn new() -> Body {
        Body::default()
    }

    /// The component of a body of `mass_kg`, otherwise as it comes.
    pub fn of_mass(mass_kg: f64) -> Body {
        Body {
            mass_kg: Some(mass_kg),
            ..Body::default()
        }
    }

    /// The mass the body has, kilograms: the one given, or `volume_m3` at
    /// [`DEFAULT_DENSITY_KG_M3`].
    pub fn mass_kg(&self, volume_m3: f64) -> f64 {
        self.mass_kg.unwrap_or(volume_m3 * DEFAULT_DENSITY_KG_M3)
    }

    /// The friction the body has: the one given, or [`DEFAULT_FRICTION`].
    pub fn friction_or_default(&self) -> f64 {
        self.friction.unwrap_or(DEFAULT_FRICTION)
    }

    /// The restitution the body has: the one given, or [`DEFAULT_RESTITUTION`].
    pub fn restitution_or_default(&self) -> f64 {
        self.restitution.unwrap_or(DEFAULT_RESTITUTION)
    }

    /// The mass given, the friction and the restitution: each within its range.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(mass) = self.mass_kg {
            ctx.range(
                "body.mass_kg",
                mass,
                BODY_MASS_MIN_KG,
                BODY_MASS_MAX_KG,
                " kilograms",
            )?;
        }
        if let Some(friction) = self.friction {
            ctx.range("body.friction", friction, 0.0, BODY_FRICTION_MAX, "")?;
        }
        if let Some(restitution) = self.restitution {
            ctx.range("body.restitution", restitution, 0.0, 1.0, "")?;
        }
        Ok(())
    }
}
