//! The `tracks` block of the `vehicle` component (`docs/design/vehicle-dynamics.md`,
//! *Tracks*): a tracked vehicle's running gear as data. A vehicle with the block stands on
//! two bands instead of on independent wheels: its `wheels` are the road wheels that carry
//! them, each a strut with a ray to the ground, and the block says which road wheels run in
//! which band and how the band grips. One band is one sprocket: its road wheels turn
//! together, the band's thrust and its sideways resistance come from the slip at each road
//! wheel, and the `steer` of the input brakes the band on the inside of the turn.

use serde::{Deserialize, Serialize};

use crate::error::{Ctx, WorldError};
use crate::limits::{
    TRACK_LENGTH_DEFAULT_M, TRACK_LENGTH_MAX_M, TRACK_LENGTH_MIN_M, TRACK_PEAK_FRICTION_MAX,
    TRACK_PEAK_FRICTION_MIN, TRACK_RELAXATION_LENGTH_MAX_M, TRACK_RELAXATION_LENGTH_MIN_M,
    TRACK_SHEAR_MAX_M, TRACK_SHEAR_MIN_M, TRACK_SPROCKET_RADIUS_DEFAULT_M,
    TRACK_SPROCKET_RADIUS_MAX_M, TRACK_SPROCKET_RADIUS_MIN_M, TRACK_WIDTH_DEFAULT_M,
    TRACK_WIDTH_MAX_M, TRACK_WIDTH_MIN_M,
};
use crate::vehicle::Wheel;

/// The two bands of a tracked vehicle: its left and its right.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tracks {
    /// The band on the vehicle's left (its -x).
    pub left: Band,
    /// The band on the vehicle's right (its +x).
    pub right: Band,
}

impl Tracks {
    /// Both bands, the left first.
    pub fn bands(&self) -> [&Band; 2] {
        [&self.left, &self.right]
    }

    /// The name of the band at `side` (0 the left, 1 the right), as an error names it.
    pub(crate) fn side_name(side: usize) -> &'static str {
        if side == 0 { "left" } else { "right" }
    }

    pub(crate) fn validate(&self, ctx: Ctx, wheels: &[Wheel]) -> Result<(), WorldError> {
        let mut band_of: Vec<Option<usize>> = vec![None; wheels.len()];
        for (side, band) in [&self.left, &self.right].iter().enumerate() {
            let at = |field: &str| format!("vehicle.tracks.{}.{field}", Self::side_name(side));
            if band.wheels.is_empty() {
                return Err(ctx.invalid(
                    at("wheels"),
                    "[]",
                    "a band needs at least one road wheel: give the places of its road wheels \
                     among the vehicle's wheels, such as [0, 1, 2, 3, 4]",
                ));
            }
            for (index, &wheel) in band.wheels.iter().enumerate() {
                if wheel >= wheels.len() {
                    return Err(ctx.invalid(
                        at(&format!("wheels[{index}]")),
                        wheel,
                        format!(
                            "it must be the place of a wheel, below the vehicle's {} wheels: \
                             give 0 to {}",
                            wheels.len(),
                            wheels.len().saturating_sub(1)
                        ),
                    ));
                }
                if let Some(other) = band.wheels.iter().take(index).position(|&o| o == wheel) {
                    return Err(ctx.invalid(
                        at(&format!("wheels[{index}]")),
                        wheel,
                        format!(
                            "wheel {wheel} is named twice: give each road wheel once (it is \
                             wheels[{other}] already)"
                        ),
                    ));
                }
                if let Some(Some(other)) = band_of.get(wheel) {
                    return Err(ctx.invalid(
                        at(&format!("wheels[{index}]")),
                        wheel,
                        format!(
                            "wheel {wheel} is a road wheel of tracks.{} already: a wheel is on \
                             one band only",
                            Self::side_name(*other)
                        ),
                    ));
                }
                // A road wheel carries no tyre of its own: the band is between it and the
                // ground, and the band's grip is the block's.
                if let Some(tyred) = wheels.get(wheel).filter(|wheel| wheel.has_tyre()) {
                    let (field, value) = tyred
                        .first_tyre_field()
                        .unwrap_or(("tyre_pressure_kpa", f64::NAN));
                    return Err(Ctx::WORLD.invalid(
                        format!("vehicle.wheels[{wheel}].{field}"),
                        value,
                        format!(
                            "it makes the wheel a tyre, and wheel {wheel} is a road wheel of \
                             tracks.{}: the band is between a road wheel and the ground, so \
                             take the tyre's fields off it",
                            Self::side_name(side)
                        ),
                    ));
                }
                if let Some(slot) = band_of.get_mut(wheel) {
                    *slot = Some(side);
                }
            }
            ctx.range(
                at("length_m"),
                band.length_m,
                TRACK_LENGTH_MIN_M,
                TRACK_LENGTH_MAX_M,
                " metres",
            )?;
            ctx.range(
                at("width_m"),
                band.width_m,
                TRACK_WIDTH_MIN_M,
                TRACK_WIDTH_MAX_M,
                " metres",
            )?;
            ctx.range(
                at("sprocket_radius_m"),
                band.sprocket_radius_m,
                TRACK_SPROCKET_RADIUS_MIN_M,
                TRACK_SPROCKET_RADIUS_MAX_M,
                " metres",
            )?;
            if let Some(value) = band.peak_friction {
                ctx.range(
                    at("peak_friction"),
                    value,
                    TRACK_PEAK_FRICTION_MIN,
                    TRACK_PEAK_FRICTION_MAX,
                    "",
                )?;
            }
            if let Some(value) = band.shear_m {
                ctx.range(
                    at("shear_m"),
                    value,
                    TRACK_SHEAR_MIN_M,
                    TRACK_SHEAR_MAX_M,
                    " metres",
                )?;
            }
            if let Some(value) = band.relaxation_length_m {
                ctx.range(
                    at("relaxation_length_m"),
                    value,
                    TRACK_RELAXATION_LENGTH_MIN_M,
                    TRACK_RELAXATION_LENGTH_MAX_M,
                    " metres",
                )?;
            }
        }
        Ok(())
    }
}

/// One band of a tracked vehicle: what runs on the road wheels it names and meets the
/// ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    /// The road wheels that carry the band: their places among the vehicle's `wheels`, in
    /// the order they are listed. Required; each on this band only, and none with a tyre of
    /// its own.
    pub wheels: Vec<usize>,
    /// The band's length on the ground, metres, [`TRACK_LENGTH_MIN_M`] to
    /// [`TRACK_LENGTH_MAX_M`]: with its width it gives the pressure it puts on the ground,
    /// the vehicle's weight over `2 x length x width`. Left out:
    /// [`TRACK_LENGTH_DEFAULT_M`]. Written only when not the default.
    #[serde(default = "default_length", skip_serializing_if = "is_default_length")]
    pub length_m: f64,
    /// The band's width, metres, [`TRACK_WIDTH_MIN_M`] to [`TRACK_WIDTH_MAX_M`]. Left out:
    /// [`TRACK_WIDTH_DEFAULT_M`]. Written only when not the default.
    #[serde(default = "default_width", skip_serializing_if = "is_default_width")]
    pub width_m: f64,
    /// The radius of its sprocket, metres, [`TRACK_SPROCKET_RADIUS_MIN_M`] to
    /// [`TRACK_SPROCKET_RADIUS_MAX_M`]: the band's speed over the ground is the sprocket's
    /// turn times it, and the drivetrain's drive and the brakes act on the sprocket. Left
    /// out: [`TRACK_SPROCKET_RADIUS_DEFAULT_M`]. Written only when not the default.
    #[serde(
        default = "default_sprocket_radius",
        skip_serializing_if = "is_default_sprocket_radius"
    )]
    pub sprocket_radius_m: f64,
    /// The band's peak friction on the ground as a share of its load,
    /// [`TRACK_PEAK_FRICTION_MIN`] to [`TRACK_PEAK_FRICTION_MAX`]; the surface under it
    /// scales it, as it scales a tyre's. Left out:
    /// [`crate::limits::TRACK_PEAK_FRICTION_DEFAULT`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_friction: Option<f64>,
    /// How far the band slides over the ground before its grip is whole, metres,
    /// [`TRACK_SHEAR_MIN_M`] to [`TRACK_SHEAR_MAX_M`]: the shear displacement of the
    /// terramechanics. Left out: [`crate::limits::TRACK_SHEAR_DEFAULT_M`]. Written only
    /// when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shear_m: Option<f64>,
    /// How far the band rolls before its shear follows a new slip, metres,
    /// [`TRACK_RELAXATION_LENGTH_MIN_M`] to [`TRACK_RELAXATION_LENGTH_MAX_M`]. Left out:
    /// [`crate::limits::TRACK_RELAXATION_LENGTH_DEFAULT_M`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relaxation_length_m: Option<f64>,
}

impl Default for Band {
    /// No road wheels (not a valid band until it has some), everything else as it comes.
    fn default() -> Self {
        Band {
            wheels: Vec::new(),
            length_m: default_length(),
            width_m: default_width(),
            sprocket_radius_m: default_sprocket_radius(),
            peak_friction: None,
            shear_m: None,
            relaxation_length_m: None,
        }
    }
}

fn default_length() -> f64 {
    TRACK_LENGTH_DEFAULT_M
}

fn is_default_length(v: &f64) -> bool {
    *v == TRACK_LENGTH_DEFAULT_M
}

fn default_width() -> f64 {
    TRACK_WIDTH_DEFAULT_M
}

fn is_default_width(v: &f64) -> bool {
    *v == TRACK_WIDTH_DEFAULT_M
}

fn default_sprocket_radius() -> f64 {
    TRACK_SPROCKET_RADIUS_DEFAULT_M
}

fn is_default_sprocket_radius(v: &f64) -> bool {
    *v == TRACK_SPROCKET_RADIUS_DEFAULT_M
}
