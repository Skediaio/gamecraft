//! Swimming: the `swim` block of a `character` component (`docs/design/water.md`,
//! *Swimming*).
//!
//! **The recipe** is a switch and three numbers:
//! `{"type": "character", "swim": {"enabled": true, "speed_mps": 1, "float_depth_m": 1.5,
//! "breath_s": 30}}`. With the block on, a character whose feet are in water deeper than it
//! wades floats: its height follows the surface (it hangs `float_depth_m` under it, its eye
//! above), it moves at `speed_mps` over the water plane, and it walks out where the water is
//! wadeable again (`gamecraft_sim::water`). Off (the default) and left out are the same, and
//! every world made before behaves as it did, to the bit: deep water is refused.
//!
//! **Nothing else is stored.** Whether a character swims follows from where it stands and
//! from the water there; `float_depth_m` is at most just under the character's `eye_height_m`,
//! so the eye stays above the surface while it floats. Diving is by input, built since
//! 2026-12-08 (`gamecraft_sim::dive`): the crouch input takes a swimmer under, and
//! `breath_s` is how long it holds its breath there ([`Swim::breath_capacity`]). A pack sets
//! the numbers; the engine has the mechanism.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    SWIM_BREATH_MAX_S, SWIM_BREATH_MIN_S, SWIM_FLOAT_DEPTH_MAX_M, SWIM_FLOAT_DEPTH_MIN_M,
    SWIM_SPEED_MAX_MPS, SWIM_SPEED_MIN_MPS,
};
use serde::{Deserialize, Serialize};

/// The swimming speed of a character whose `swim` block says nothing, metres per second: a
/// steady breaststroke, slower than the walk (1.6).
pub const SWIM_SPEED_DEFAULT_MPS: f64 = 1.0;
/// How deep the body of a character whose `swim` block says nothing hangs in the water,
/// metres: the deepest water a character wades (`gamecraft_sim::WADE_MAX_DEPTH_M`), so its eye
/// (1.65 over its feet on a 1.8 m character) is 0.15 m above the surface and it wades on until
/// it floats without a step.
pub const SWIM_FLOAT_DEPTH_DEFAULT_M: f64 = 1.5;
/// How long a character whose `swim` block says nothing can hold its breath under water,
/// seconds: a fit adult's half a minute (`gamecraft_sim::dive`).
pub const SWIM_BREATH_DEFAULT_S: f64 = 30.0;

fn default_speed() -> f64 {
    SWIM_SPEED_DEFAULT_MPS
}

fn default_float() -> f64 {
    SWIM_FLOAT_DEPTH_DEFAULT_M
}

fn is_false(v: &bool) -> bool {
    !*v
}

// Bit equality: only the exact default is left out, so every other value reads back the same.
fn is_default_speed(v: &f64) -> bool {
    v.to_bits() == SWIM_SPEED_DEFAULT_MPS.to_bits()
}

fn is_default_float(v: &f64) -> bool {
    v.to_bits() == SWIM_FLOAT_DEPTH_DEFAULT_M.to_bits()
}

/// The `swim` block of a [`Character`](crate::Character): whether the character swims in deep
/// water, how fast, and how deep its body hangs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Swim {
    /// Whether the character swims. Default false: deep water is refused, as it always was.
    #[serde(default, skip_serializing_if = "is_false")]
    pub enabled: bool,
    /// Swimming speed over the water plane, metres per second, from
    /// [`SWIM_SPEED_MIN_MPS`] to [`SWIM_SPEED_MAX_MPS`]. Default 1. Written only when it is
    /// not 1.
    #[serde(default = "default_speed", skip_serializing_if = "is_default_speed")]
    pub speed_mps: f64,
    /// How deep the body hangs in the water, metres: its feet lie this far under the surface
    /// while it swims, from [`SWIM_FLOAT_DEPTH_MIN_MPS`] to [`SWIM_FLOAT_DEPTH_MAX_M`] and
    /// less than the character's `eye_height_m`, so the eye stays above the surface while it
    /// floats (it goes under by the dive input, not by this number). Default 1.5. Written only
    /// when it is not 1.5.
    #[serde(default = "default_float", skip_serializing_if = "is_default_float")]
    pub float_depth_m: f64,
    /// How long the character can hold its breath under water, seconds, from
    /// [`SWIM_BREATH_MIN_S`] to [`SWIM_BREATH_MAX_S`]: what it spends while its eye is under
    /// the surface ([`Swim::breath_capacity`]). Left out: [`SWIM_BREATH_DEFAULT_S`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub breath_s: Option<f64>,
}

impl Default for Swim {
    /// Off, at the engine's numbers.
    fn default() -> Self {
        Swim {
            enabled: false,
            speed_mps: SWIM_SPEED_DEFAULT_MPS,
            float_depth_m: SWIM_FLOAT_DEPTH_DEFAULT_M,
            breath_s: None,
        }
    }
}

impl Swim {
    /// The block as a command gives it: on or off, with the numbers or the defaults.
    pub fn new(enabled: bool, speed_mps: f64, float_depth_m: f64) -> Swim {
        Swim {
            enabled,
            speed_mps,
            float_depth_m,
            breath_s: None,
        }
    }

    /// How long the character can hold its breath under water, seconds: its `breath_s`, and
    /// the engine's ([`SWIM_BREATH_DEFAULT_S`]) where the block says nothing or nothing
    /// sensible (the document refuses a breath that is not 0.1 to 3600 s; a world built in
    /// code may hold one). Always a finite number above 0.
    pub fn breath_capacity(&self) -> f64 {
        self.breath_s
            .filter(|breath| breath.is_finite() && *breath > 0.0)
            .unwrap_or(SWIM_BREATH_DEFAULT_S)
    }

    /// The block switched on, at the engine's numbers.
    pub fn on() -> Swim {
        Swim {
            enabled: true,
            ..Swim::default()
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx, eye_height_m: f64) -> Result<(), WorldError> {
        ctx.range(
            "character.swim.speed_mps",
            self.speed_mps,
            SWIM_SPEED_MIN_MPS,
            SWIM_SPEED_MAX_MPS,
            " metres per second",
        )?;
        ctx.range(
            "character.swim.float_depth_m",
            self.float_depth_m,
            SWIM_FLOAT_DEPTH_MIN_M,
            SWIM_FLOAT_DEPTH_MAX_M,
            " metres",
        )?;
        if self.float_depth_m >= eye_height_m {
            return Err(ctx.invalid(
                "character.swim.float_depth_m",
                self.float_depth_m,
                format!(
                    "it must be less than character.eye_height_m {eye_height_m}, so the eye \
                     stays above the surface while it floats (diving is by the crouch input: \
                     design/water.md, *Diving and breath*)"
                ),
            ));
        }
        if let Some(breath) = self.breath_s {
            ctx.range(
                "character.swim.breath_s",
                breath,
                SWIM_BREATH_MIN_S,
                SWIM_BREATH_MAX_S,
                " seconds",
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_writes_only_what_is_not_the_default_and_reads_back_the_same() {
        let text = serde_json::to_string(&Swim::default()).unwrap();
        assert_eq!(text, "{}", "a block that is off at the engine's numbers");
        let text = serde_json::to_string(&Swim::on()).unwrap();
        assert_eq!(text, "{\"enabled\":true}");
        let swim = Swim {
            enabled: true,
            speed_mps: 2.5,
            breath_s: Some(30.0),
            ..Swim::default()
        };
        let text = serde_json::to_string(&swim).unwrap();
        assert_eq!(
            text,
            "{\"enabled\":true,\"speed_mps\":2.5,\"breath_s\":30.0}"
        );
        assert_eq!(serde_json::from_str::<Swim>(&text).unwrap(), swim);
        // Every field may be left out; an unknown one is refused.
        assert_eq!(serde_json::from_str::<Swim>("{}").unwrap(), Swim::default());
        assert!(serde_json::from_str::<Swim>("{\"diving\": true}").is_err());
        // A speed that is not the default by one bit is written.
        let odd = Swim {
            speed_mps: f64::from_bits(SWIM_SPEED_DEFAULT_MPS.to_bits() + 1),
            ..Swim::default()
        };
        let text = serde_json::to_string(&odd).unwrap();
        assert!(text.contains("speed_mps"), "{text}");
    }
}
