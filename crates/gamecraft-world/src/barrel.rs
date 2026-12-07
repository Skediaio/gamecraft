//! The speed of a round at the barrel that fires it (`docs/design/ballistics.md`, *The
//! barrel*). A card gives its `muzzle_velocity_mps` at a `reference_barrel_m` and says how much
//! it changes per metre of barrel (`velocity_per_barrel_m`, signed); a launcher says how long
//! its own barrel is (`barrel_m`), and its shot leaves at the card's speed at that barrel. A
//! card that says at which barrel its number holds but not how it changes, and a launcher that
//! says no barrel, leave the speed as it is, bit for bit.

use crate::error::{Ctx, WorldError};
use crate::limits::{BARREL_LENGTH_MAX_M, VELOCITY_PER_BARREL_MAX_MPS_PER_M};

/// The speed a round leaves a barrel of `barrel_m` at, metres per second: the card's
/// `muzzle_velocity_mps`, as it is unless the card says at which `reference_barrel_m` it holds
/// and how it changes per metre (`velocity_per_barrel_m`) and a barrel is given; then
/// `muzzle_velocity_mps + velocity_per_barrel_m * (barrel_m - reference_barrel_m)`. At the
/// reference barrel that is the card's own number, bit for bit. Never a NaN: three finite
/// numbers in, one out.
pub fn velocity_at_barrel(
    muzzle_velocity_mps: f64,
    reference_barrel_m: Option<f64>,
    velocity_per_barrel_m: Option<f64>,
    barrel_m: Option<f64>,
) -> f64 {
    match (reference_barrel_m, velocity_per_barrel_m, barrel_m) {
        (Some(reference), Some(per_barrel), Some(barrel)) => {
            muzzle_velocity_mps + per_barrel * (barrel - reference)
        }
        _ => muzzle_velocity_mps,
    }
}

/// Checks the barrel fields of a card, naming each as `at` does: the barrel (a launcher's own;
/// `None` for a round of the catalog, which leaves whatever barrel fires it), the reference the
/// card's `muzzle_velocity_mps` holds at and the change per metre. A change without a reference
/// is refused (it would count from a barrel of nought), and so is a launcher whose own round
/// would leave its barrel at nothing or less.
pub(crate) fn validate(
    ctx: Ctx,
    at: impl Fn(&str) -> String,
    muzzle_velocity_mps: f64,
    reference_barrel_m: Option<f64>,
    velocity_per_barrel_m: Option<f64>,
    barrel_m: Option<f64>,
) -> Result<(), WorldError> {
    if let Some(barrel) = barrel_m {
        above_zero(ctx, || at("barrel_m"), barrel)?;
    }
    if let Some(reference) = reference_barrel_m {
        above_zero(ctx, || at("reference_barrel_m"), reference)?;
    }
    if let Some(per_barrel) = velocity_per_barrel_m {
        ctx.range(
            || at("velocity_per_barrel_m"),
            per_barrel,
            -VELOCITY_PER_BARREL_MAX_MPS_PER_M,
            VELOCITY_PER_BARREL_MAX_MPS_PER_M,
            " metres per second per metre",
        )?;
        let Some(reference) = reference_barrel_m else {
            return Err(ctx.invalid(
                || at("velocity_per_barrel_m"),
                per_barrel,
                format!(
                    "{} is set but {} is not: say at which barrel {} is given, or leave the \
                     change out",
                    at("velocity_per_barrel_m"),
                    at("reference_barrel_m"),
                    at("muzzle_velocity_mps")
                ),
            ));
        };
        if let Some(barrel) = barrel_m {
            let speed = velocity_at_barrel(
                muzzle_velocity_mps,
                reference_barrel_m,
                velocity_per_barrel_m,
                barrel_m,
            );
            if !(speed.is_finite() && speed > 0.0) {
                return Err(ctx.invalid(
                    || at("barrel_m"),
                    barrel,
                    format!(
                        "its round would leave a barrel this long at {speed} m/s ({} {} m/s at \
                         {} m, {per_barrel} m/s per metre); it must be one the round leaves above \
                         0 m/s: a longer barrel, or another round",
                        at("muzzle_velocity_mps"),
                        muzzle_velocity_mps,
                        reference
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// `value` must be finite, above 0 and at most [`BARREL_LENGTH_MAX_M`].
fn above_zero(ctx: Ctx, field: impl Fn() -> String, value: f64) -> Result<(), WorldError> {
    if value.is_finite() && value > 0.0 && value <= BARREL_LENGTH_MAX_M {
        Ok(())
    } else {
        Err(ctx.invalid(
            field,
            value,
            format!("it must be a finite number above 0 and at most {BARREL_LENGTH_MAX_M} metres"),
        ))
    }
}
