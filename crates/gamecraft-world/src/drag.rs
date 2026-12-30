//! Taking hold of a body that is down and dragging it: the `drag` block of a `character`
//! component (`docs/design/physics.md`, *Dragging a body*).
//!
//! **The recipe** is `{"type": "character", "drag": {}}`. With the block, the character takes
//! hold of a character that is down (dead, or down and alive), on the ground or in a seat of a
//! vehicle, and drags it over the ground by its shoulders: a press of `grab` in its input or
//! `body.take`, and it lets go by a second press or `body.release` (`gamecraft_sim::drag`).
//! While it drags it walks at `speed_share` of its walking speed and never runs, jumps, vaults
//! or fires. The hold ends by itself when the body's shoulders are further than `slack_m`
//! from the holder.
//! Left out, the character takes hold of nothing: as every character did before the block
//! existed, to the bit.
//!
//! **Nothing else is stored** besides what a kept world keeps of the hold itself
//! ([`Character::dragging`](crate::Character::dragging), as it keeps a seat): who drags whom
//! is the simulation's state, in its hash while there is any.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    DRAG_SLACK_DEFAULT_M, DRAG_SLACK_MAX_M, DRAG_SLACK_MIN_M, DRAG_SPEED_SHARE_DEFAULT,
    DRAG_SPEED_SHARE_MAX, DRAG_SPEED_SHARE_MIN,
};
use serde::{Deserialize, Serialize};

/// The `drag` block of a [`Character`](crate::Character): how it drags a body that is down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Drag {
    /// The share of its walking speed the character keeps while it drags a body, 0.1 to 1:
    /// it walks backwards, bent over the body. Left out: [`DRAG_SPEED_SHARE_DEFAULT`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_share: Option<f64>,
    /// How far the body's shoulders may be from the character before the hold ends, metres,
    /// [`DRAG_SLACK_MIN_M`] to [`DRAG_SLACK_MAX_M`]: a door that closed between them, a fall.
    /// Left out: [`DRAG_SLACK_DEFAULT_M`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slack_m: Option<f64>,
}

impl Drag {
    /// The block as a game sets it: the share of the walk and the slack.
    pub fn new(speed_share: f64, slack_m: f64) -> Drag {
        Drag {
            speed_share: Some(speed_share),
            slack_m: Some(slack_m),
        }
    }

    /// The share of its walking speed the character keeps while it drags: its block's, where
    /// that is a number from [`DRAG_SPEED_SHARE_MIN_M`] to [`DRAG_SPEED_SHARE_MAX_M`], else the
    /// engine's (a world built in code may hold one the document would refuse).
    pub fn speed_share(&self) -> f64 {
        self.speed_share
            .filter(|v| v.is_finite() && (DRAG_SPEED_SHARE_MIN..=DRAG_SPEED_SHARE_MAX).contains(v))
            .unwrap_or(DRAG_SPEED_SHARE_DEFAULT)
    }

    /// How far the body may be from the hands before the hold ends, metres: its block's, where
    /// that is a number from [`DRAG_SLACK_MIN_M`] to [`DRAG_SLACK_MAX_M`], else the engine's.
    pub fn slack_m(&self) -> f64 {
        self.slack_m
            .filter(|v| v.is_finite() && (DRAG_SLACK_MIN_M..=DRAG_SLACK_MAX_M).contains(v))
            .unwrap_or(DRAG_SLACK_DEFAULT_M)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(share) = self.speed_share {
            ctx.range(
                "character.drag.speed_share",
                share,
                DRAG_SPEED_SHARE_MIN,
                DRAG_SPEED_SHARE_MAX,
                "",
            )?;
        }
        if let Some(slack) = self.slack_m {
            ctx.range(
                "character.drag.slack_m",
                slack,
                DRAG_SLACK_MIN_M,
                DRAG_SLACK_MAX_M,
                " metres",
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
        assert_eq!(serde_json::to_string(&Drag::default()).unwrap(), "{}");
        let set = Drag::new(0.4, 2.0);
        let text = serde_json::to_string(&set).unwrap();
        assert_eq!(text, "{\"speed_share\":0.4,\"slack_m\":2.0}");
        assert_eq!(serde_json::from_str::<Drag>(&text).unwrap(), set);
        let read: Drag = serde_json::from_str("{\"slack_m\": 3}").unwrap();
        assert_eq!(read.slack_m, Some(3.0));
        assert_eq!(read.speed_share, None);
    }

    #[test]
    fn an_unknown_field_is_refused() {
        assert!(serde_json::from_str::<Drag>("{\"max_mass_kg\": 20}").is_err());
    }

    #[test]
    fn the_left_out_numbers_are_the_named_defaults() {
        let plain = Drag::default();
        assert_eq!(plain.speed_share(), DRAG_SPEED_SHARE_DEFAULT);
        assert_eq!(plain.slack_m(), DRAG_SLACK_DEFAULT_M);
        // A number the document would refuse, in a world built in code: the engine's.
        let odd = Drag {
            speed_share: Some(f64::NAN),
            slack_m: Some(0.0),
        };
        assert_eq!(odd.speed_share(), DRAG_SPEED_SHARE_DEFAULT);
        assert_eq!(odd.slack_m(), DRAG_SLACK_DEFAULT_M);
    }

    #[test]
    fn a_share_or_a_slack_out_of_their_range_is_refused() {
        let ctx = Ctx::WORLD;
        assert!(Drag::default().validate(ctx).is_ok());
        assert!(Drag::new(1.0, 10.0).validate(ctx).is_ok());
        let why = Drag::new(0.0, 1.0).validate(ctx).unwrap_err().to_string();
        assert!(why.contains("character.drag.speed_share"), "{why}");
        let why = Drag::new(0.5, 11.0).validate(ctx).unwrap_err().to_string();
        assert!(why.contains("character.drag.slack_m"), "{why}");
    }
}
