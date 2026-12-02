//! Ammunition definitions and the firing order of a full magazine.

use serde::{Deserialize, Serialize};

use crate::error::Ctx;
use crate::limits::MAGAZINE_MAX;
use crate::{Fragmentation, Launcher, WorldError};

/// A projectile type, independent of the launcher that fires it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ammo {
    /// Catalog id.
    pub id: String,
    /// Muzzle velocity, metres per second.
    pub muzzle_velocity_mps: f64,
    /// Projectile mass, kilograms.
    pub mass_kg: f64,
    /// G7 ballistic coefficient, kilograms per square metre.
    pub ballistic_coefficient: f64,
    /// Projectile diameter, millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter_mm: Option<f64>,
    /// Hard-material penetration factor; defaults to 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub penetrator: f64,
    /// Tissue penetration depth, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tissue_depth_m: Option<f64>,
    /// How the projectile fragments in tissue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragmentation: Option<Fragmentation>,
    /// Pack sound event for the shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_event: Option<String>,
    /// Visible tracer and its distances.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracer: Option<Tracer>,
    /// Projectile tip colour, linear RGB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip_color: Option<[f64; 3]>,
    /// Asset for the spent case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case: Option<AmmoCase>,
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    value.to_bits() == 1.0f64.to_bits()
}

/// Tracer colour and the distances at which it ignites and burns out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tracer {
    /// Linear RGB, each channel from 0 to 1.
    pub color: [f64; 3],
    /// Ignition distance, metres, at least 0.
    pub ignite_m: f64,
    /// Burnout distance, metres, greater than ignition.
    pub burnout_m: f64,
}

/// The asset of a spent case.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmmoCase {
    /// Asset name.
    pub asset: String,
}

/// A consecutive run of one ammunition type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmmoRun {
    /// Catalog id.
    pub ammo: String,
    /// Number of rounds, 1 to 1000.
    pub n: u32,
}

impl Ammo {
    /// Check the projectile and presentation data, naming any invalid field.
    pub fn validate(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        ctx.id("ammo.id", &self.id)?;
        let launcher = Launcher {
            muzzle_velocity_mps: self.muzzle_velocity_mps,
            mass_kg: self.mass_kg,
            ballistic_coefficient: self.ballistic_coefficient,
            diameter_mm: self.diameter_mm,
            penetrator: self.penetrator,
            tissue_depth_m: self.tissue_depth_m,
            fragmentation: self.fragmentation.clone(),
            sound_event: self.sound_event.clone(),
            ..Launcher::default()
        };
        launcher.validate(ctx).map_err(|error| match error {
            WorldError::Invalid {
                entity,
                field,
                value,
                expected,
            } => WorldError::Invalid {
                entity,
                field: field.replacen("launcher.", "ammo.", 1),
                value,
                expected: expected.replace("launcher.", "ammo."),
            },
            other => other,
        })?;
        if let Some(tracer) = &self.tracer {
            color(ctx, "ammo.tracer.color", tracer.color)?;
            if !tracer.ignite_m.is_finite() || tracer.ignite_m < 0.0 {
                return Err(ctx.invalid(
                    "ammo.tracer.ignite_m",
                    tracer.ignite_m,
                    "it must be a finite number at least 0 metres",
                ));
            }
            if !tracer.burnout_m.is_finite() || tracer.burnout_m <= tracer.ignite_m {
                return Err(ctx.invalid(
                    "ammo.tracer.burnout_m",
                    tracer.burnout_m,
                    "it must be a finite number greater than ammo.tracer.ignite_m",
                ));
            }
        }
        if let Some(tip) = self.tip_color {
            color(ctx, "ammo.tip_color", tip)?;
        }
        Ok(())
    }
}

fn color(ctx: Ctx, field: &str, values: [f64; 3]) -> Result<(), WorldError> {
    for (index, value) in values.into_iter().enumerate() {
        ctx.range(|| format!("{field}[{index}]"), value, 0.0, 1.0, "")?;
    }
    Ok(())
}

pub(crate) fn validate_loadout(launcher: &Launcher, ctx: Ctx) -> Result<(), WorldError> {
    if let Some(id) = &launcher.ammo {
        ctx.id("launcher.ammo", id)?;
    }
    if launcher.loadout.is_some() && launcher.pattern.is_some() {
        return Err(ctx.invalid(
            "launcher.pattern",
            "set with launcher.loadout",
            "use either launcher.loadout or launcher.pattern, not both",
        ));
    }
    for (field, runs) in [
        ("launcher.loadout", &launcher.loadout),
        ("launcher.pattern", &launcher.pattern),
    ] {
        if let Some(runs) = runs {
            if runs.is_empty() || runs.len() > MAGAZINE_MAX as usize {
                return Err(ctx.invalid(
                    field,
                    runs.len(),
                    format!("it must contain 1 to {MAGAZINE_MAX} entries"),
                ));
            }
            for (index, run) in runs.iter().enumerate() {
                ctx.id(|| format!("{field}[{index}].ammo"), &run.ammo)?;
                if !(1..=1000).contains(&run.n) {
                    return Err(ctx.invalid(
                        || format!("{field}[{index}].n"),
                        run.n,
                        "it must be from 1 to 1000",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Check every ammunition id named by the launcher against the catalog.
pub fn validate_ammo_refs(launcher: &Launcher, catalog: &[Ammo]) -> Result<(), WorldError> {
    let ctx = Ctx::WORLD;
    validate_loadout(launcher, ctx)?;
    let check = |field: &str, id: &str| {
        if catalog.iter().any(|ammo| ammo.id == id) {
            Ok(())
        } else {
            Err(ctx.invalid(field, id, "no ammunition in the catalog has this id"))
        }
    };
    if let Some(id) = &launcher.ammo {
        check("launcher.ammo", id)?;
    }
    for (field, runs) in [
        ("launcher.loadout", &launcher.loadout),
        ("launcher.pattern", &launcher.pattern),
    ] {
        if let Some(runs) = runs {
            for (index, run) in runs.iter().enumerate() {
                check(&format!("{field}[{index}].ammo"), &run.ammo)?;
            }
        }
    }
    Ok(())
}

/// Ammunition fired at `index` from a full magazine, or none if not specified or exhausted.
pub fn round_at(launcher: &Launcher, index: u32) -> Option<&str> {
    if index >= launcher.magazine {
        return None;
    }
    let (runs, mut offset) = if let Some(runs) = &launcher.loadout {
        (runs, u64::from(index))
    } else if let Some(runs) = &launcher.pattern {
        let length = runs
            .iter()
            .fold(0_u64, |sum, run| sum.saturating_add(u64::from(run.n)));
        if length == 0 {
            return None;
        }
        (runs, u64::from(index) % length)
    } else {
        return launcher.ammo.as_deref();
    };
    for run in runs {
        if offset < u64::from(run.n) {
            return Some(&run.ammo);
        }
        offset -= u64::from(run.n);
    }
    None
}
