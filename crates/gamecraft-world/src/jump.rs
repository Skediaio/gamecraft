//! The jump of a platformer's character: the `jump` block of a `character` component
//! (`docs/design/falls.md`, *A platformer's jump*).
//!
//! **The recipe** is a grace and two gravities: `{"type": "character", "jump":
//! {"coyote_ticks": 8, "rise_gravity_mps2": 28, "fall_gravity_mps2": 20}}`. With the block, a
//! press of `jump` within `coyote_ticks` of walking off an edge still jumps (the grace a
//! player means by "I pressed jump"), a jump whose button is let go while rising slows by
//! `rise_gravity_mps2` (a tap is a short hop, a held button the whole jump), and a fall
//! accelerates by `fall_gravity_mps2`. Left out, the character jumps as every character did
//! before the block existed, to the bit: the world's gravity, and a jump only while grounded.
//!
//! **Nothing else is stored.** How long the feet have been off the ground is counted by the
//! simulation for a character that has the block (`gamecraft_sim::Body::off_ground_ticks`), and
//! is part of the state hash only while it is not 0. A pack sets the numbers; the engine has
//! the mechanism.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{JUMP_COYOTE_MAX_TICKS, JUMP_GRAVITY_MAX_MPS2, JUMP_GRAVITY_MIN_MPS2};
use serde::{Deserialize, Serialize};

/// The `jump` block of a [`Character`](crate::Character): the grace after an edge, and the
/// gravities of a rise let go and of a fall.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Jump {
    /// How many ticks after its feet left the ground by walking off an edge a press of `jump`
    /// still jumps, 0 to [`JUMP_COYOTE_MAX_TICKS`]. Default 0: only while grounded. The grace
    /// is spent by a jump, so it is never a second jump in the air.
    #[serde(skip_serializing_if = "is_zero")]
    pub coyote_ticks: u32,
    /// Gravity while the body rises with the jump button let go, metres per second squared,
    /// [`JUMP_GRAVITY_MIN_MPS2`] to [`JUMP_GRAVITY_MAX_MPS2`]. Left out: the world's gravity,
    /// so the button changes nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rise_gravity_mps2: Option<f64>,
    /// Gravity while the body falls, metres per second squared, the same range. Left out: the
    /// world's gravity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fall_gravity_mps2: Option<f64>,
}

fn is_zero(ticks: &u32) -> bool {
    *ticks == 0
}

impl Default for Jump {
    /// No grace, the world's gravity both ways: the block says nothing.
    fn default() -> Self {
        Jump {
            coyote_ticks: 0,
            rise_gravity_mps2: None,
            fall_gravity_mps2: None,
        }
    }
}

impl Jump {
    /// The block as a game sets it for a platformer: the grace and both gravities.
    pub fn new(coyote_ticks: u32, rise_gravity_mps2: f64, fall_gravity_mps2: f64) -> Jump {
        Jump {
            coyote_ticks,
            rise_gravity_mps2: Some(rise_gravity_mps2),
            fall_gravity_mps2: Some(fall_gravity_mps2),
        }
    }

    /// Gravity this tick, metres per second squared: rising with `jump` let go takes the rise's,
    /// falling takes the fall's, and rising with the button held the world's.
    pub fn gravity_mps2(&self, rising: bool, jump_held: bool, world_mps2: f64) -> f64 {
        if rising && !jump_held {
            self.rise_gravity_mps2.unwrap_or(world_mps2)
        } else if !rising {
            self.fall_gravity_mps2.unwrap_or(world_mps2)
        } else {
            world_mps2
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.coyote_ticks > JUMP_COYOTE_MAX_TICKS {
            return Err(ctx.invalid(
                "character.jump.coyote_ticks",
                self.coyote_ticks,
                format!("it must be a whole number from 0 to {JUMP_COYOTE_MAX_TICKS}"),
            ));
        }
        if let Some(rise) = self.rise_gravity_mps2 {
            ctx.range(
                "character.jump.rise_gravity_mps2",
                rise,
                JUMP_GRAVITY_MIN_MPS2,
                JUMP_GRAVITY_MAX_MPS2,
                " metres per second squared",
            )?;
        }
        if let Some(fall) = self.fall_gravity_mps2 {
            ctx.range(
                "character.jump.fall_gravity_mps2",
                fall,
                JUMP_GRAVITY_MIN_MPS2,
                JUMP_GRAVITY_MAX_MPS2,
                " metres per second squared",
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_writes_only_what_it_says() {
        assert_eq!(serde_json::to_string(&Jump::default()).unwrap(), "{}");
        let platformer = Jump::new(8, 28.0, 20.0);
        let text = serde_json::to_string(&platformer).unwrap();
        assert_eq!(
            text,
            "{\"coyote_ticks\":8,\"rise_gravity_mps2\":28.0,\"fall_gravity_mps2\":20.0}"
        );
        assert_eq!(serde_json::from_str::<Jump>(&text).unwrap(), platformer);
        let read: Jump = serde_json::from_str("{\"coyote_ticks\": 5}").unwrap();
        assert_eq!(read.coyote_ticks, 5);
        assert_eq!(read.rise_gravity_mps2, None);
    }

    #[test]
    fn an_unknown_field_is_refused() {
        assert!(serde_json::from_str::<Jump>("{\"hang_time_s\": 1}").is_err());
    }

    #[test]
    fn the_gravity_follows_the_button_and_the_direction() {
        let jump = Jump::new(8, 28.0, 20.0);
        assert_eq!(jump.gravity_mps2(true, false, 9.81), 28.0);
        assert_eq!(jump.gravity_mps2(false, true, 9.81), 20.0);
        assert_eq!(jump.gravity_mps2(false, false, 9.81), 20.0);
        assert_eq!(jump.gravity_mps2(true, true, 9.81), 9.81);
        let plain = Jump::default();
        assert_eq!(plain.gravity_mps2(true, false, 9.81), 9.81);
        assert_eq!(plain.gravity_mps2(false, false, 9.81), 9.81);
    }
}
