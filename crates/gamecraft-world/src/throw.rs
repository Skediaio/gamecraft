//! Taking a rigid body in the hands and throwing it: the `throw` block of a `character`
//! component (`docs/design/physics.md`, *Pick up and throw*).
//!
//! **The recipe** is a mass limit and a throw: `{"type": "character", "throw":
//! {"max_mass_kg": 20}}`. With the block, the character takes the light dynamic body it
//! reaches and faces in its hands (a press of `interact`, or `body.pick_up`), carries it in
//! front of it, and throws it along its look (the primary action, held to charge and let go
//! to throw, or `body.throw`): no slower than `min_speed_mps`, no faster than `max_speed_mps`
//! after `charge_s` of holding, and `up_bias_deg` over where it looks. Left out, the character
//! takes nothing: as every character did before the block existed, to the bit.
//!
//! **A fumble** (`drop_on_jump`, `drop_on_bump_mps`): a character may let go of what it holds
//! when it jumps, and when another character charges it: asks to run at it at a speed and
//! touches it or what it holds. A carrier that runs into somebody keeps what it holds. Left
//! out, a carrier holds on through a jump and a bump, as every character did before the
//! fields existed.
//!
//! **Nothing else is stored.** What a character holds and how far its throw is charged is
//! counted by the simulation (`gamecraft_sim`), and is part of the state hash only while it
//! holds a body. A pack sets the numbers; the engine has the mechanism.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    THROW_BUMP_MAX_MPS, THROW_BUMP_MIN_MPS, THROW_CHARGE_DEFAULT_S, THROW_CHARGE_MAX_S,
    THROW_CHARGE_MIN_S, THROW_MAX_MASS_DEFAULT_KG, THROW_MAX_MASS_MAX_KG, THROW_MAX_MASS_MIN_KG,
    THROW_MAX_SPEED_DEFAULT_MPS, THROW_MIN_SPEED_DEFAULT_MPS, THROW_SPEED_MAX_MPS,
    THROW_SPEED_MIN_MPS, THROW_UP_BIAS_DEFAULT_DEG, THROW_UP_BIAS_MAX_DEG,
};
use serde::{Deserialize, Serialize};

/// The `throw` block of a [`Character`](crate::Character): the heaviest body it takes in its
/// hands, and how it throws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Throw {
    /// The heaviest dynamic body it takes in its hands, kilograms,
    /// [`THROW_MAX_MASS_MIN_KG`] to [`THROW_MAX_MASS_MAX_KG`]. Left out:
    /// [`THROW_MAX_MASS_DEFAULT_KG`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_mass_kg: Option<f64>,
    /// How fast a body leaves its hands when the primary action is only tapped, metres per
    /// second, [`THROW_SPEED_MIN_MPS`] to [`THROW_SPEED_MAX_MPS`]. Left out:
    /// [`THROW_MIN_SPEED_DEFAULT_MPS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_speed_mps: Option<f64>,
    /// How fast a body leaves its hands after a full charge, metres per second, the same range
    /// and at least `min_speed_mps`. Left out: [`THROW_MAX_SPEED_DEFAULT_MPS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_speed_mps: Option<f64>,
    /// How long the primary action is held for a full charge, seconds, [`THROW_CHARGE_MIN_S`]
    /// to [`THROW_CHARGE_MAX_S`]. Left out: [`THROW_CHARGE_DEFAULT_S`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charge_s: Option<f64>,
    /// How far a throw looks up over where the character looks, degrees, 0 to
    /// [`THROW_UP_BIAS_MAX_DEG`]: a level look throws a little upward, so a ball carries.
    /// Left out: [`THROW_UP_BIAS_DEFAULT_DEG`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub up_bias_deg: Option<f64>,
    /// The character lets go of what it holds when it jumps. Left out: it carries a body
    /// through a jump.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_on_jump: Option<bool>,
    /// The character lets go of what it holds when another character charges it: one that
    /// asks to move towards it at this speed or more, metres per second, 0.5 to
    /// [`THROW_BUMP_MAX_MPS`], and touches its capsule or the body in its hands. A walk is
    /// no charge at any speed a game is likely to set (the engine's walk is 1.6 m/s and its
    /// run 5). Left out: a bump drops nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_on_bump_mps: Option<f64>,
}

impl Throw {
    /// The block as a game sets it: the mass limit, both speeds, the charge and the bias.
    pub fn new(
        max_mass_kg: f64,
        min_speed_mps: f64,
        max_speed_mps: f64,
        charge_s: f64,
        up_bias_deg: f64,
    ) -> Throw {
        Throw {
            max_mass_kg: Some(max_mass_kg),
            min_speed_mps: Some(min_speed_mps),
            max_speed_mps: Some(max_speed_mps),
            charge_s: Some(charge_s),
            up_bias_deg: Some(up_bias_deg),
            drop_on_jump: None,
            drop_on_bump_mps: None,
        }
    }

    /// The heaviest body the character takes in its hands, kilograms.
    pub fn mass_limit_kg(&self) -> f64 {
        self.max_mass_kg.unwrap_or(THROW_MAX_MASS_DEFAULT_KG)
    }

    /// How fast a tap throws, metres per second.
    pub fn slowest_mps(&self) -> f64 {
        self.min_speed_mps.unwrap_or(THROW_MIN_SPEED_DEFAULT_MPS)
    }

    /// How fast a full charge throws, metres per second.
    pub fn fastest_mps(&self) -> f64 {
        self.max_speed_mps.unwrap_or(THROW_MAX_SPEED_DEFAULT_MPS)
    }

    /// How long a full charge takes, seconds.
    pub fn full_charge_s(&self) -> f64 {
        self.charge_s.unwrap_or(THROW_CHARGE_DEFAULT_S)
    }

    /// How far a throw looks up over the look, degrees.
    pub fn bias_deg(&self) -> f64 {
        self.up_bias_deg.unwrap_or(THROW_UP_BIAS_DEFAULT_DEG)
    }

    /// Whether a jump makes the character let go of what it holds.
    pub fn drops_on_jump(&self) -> bool {
        self.drop_on_jump.unwrap_or(false)
    }

    /// The speed another character must charge the carrier at, towards it and touching it
    /// or what it holds, for it to let go of what it holds, metres per second; `None` when a
    /// bump drops nothing.
    pub fn bump_mps(&self) -> Option<f64> {
        self.drop_on_bump_mps
            .filter(|mps| mps.is_finite() && *mps >= THROW_BUMP_MIN_MPS)
    }

    /// The speed a body leaves the hands with, metres per second, at a charge of `charge`
    /// (0 to 1): [`Throw::slowest_mps`] at 0, [`Throw::fastest_mps`] at 1, linear between.
    pub fn speed_mps(&self, charge: f64) -> f64 {
        let share = if charge.is_finite() {
            charge.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.slowest_mps() + (self.fastest_mps() - self.slowest_mps()) * share
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(mass) = self.max_mass_kg {
            ctx.range(
                "character.throw.max_mass_kg",
                mass,
                THROW_MAX_MASS_MIN_KG,
                THROW_MAX_MASS_MAX_KG,
                " kilograms",
            )?;
        }
        let mut slowest = None;
        if let Some(speed) = self.min_speed_mps {
            ctx.range(
                "character.throw.min_speed_mps",
                speed,
                THROW_SPEED_MIN_MPS,
                THROW_SPEED_MAX_MPS,
                " metres per second",
            )?;
            slowest = Some(speed);
        }
        if let Some(speed) = self.max_speed_mps {
            ctx.range(
                "character.throw.max_speed_mps",
                speed,
                THROW_SPEED_MIN_MPS,
                THROW_SPEED_MAX_MPS,
                " metres per second",
            )?;
            let slowest = slowest.unwrap_or(THROW_MIN_SPEED_DEFAULT_MPS);
            if speed < slowest {
                return Err(ctx.invalid(
                    "character.throw.max_speed_mps",
                    speed,
                    format!(
                        "it is below the minimum throw speed ({slowest} metres per second); a \
                         full charge throws at least as fast as a tap, so give {slowest} or more"
                    ),
                ));
            }
        }
        if let Some(seconds) = self.charge_s {
            ctx.range(
                "character.throw.charge_s",
                seconds,
                THROW_CHARGE_MIN_S,
                THROW_CHARGE_MAX_S,
                " seconds",
            )?;
        }
        if let Some(degrees) = self.up_bias_deg {
            ctx.range(
                "character.throw.up_bias_deg",
                degrees,
                0.0,
                THROW_UP_BIAS_MAX_DEG,
                " degrees",
            )?;
        }
        if let Some(mps) = self.drop_on_bump_mps {
            ctx.range(
                "character.throw.drop_on_bump_mps",
                mps,
                THROW_BUMP_MIN_MPS,
                THROW_BUMP_MAX_MPS,
                " metres per second",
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
        assert_eq!(serde_json::to_string(&Throw::default()).unwrap(), "{}");
        let set = Throw::new(30.0, 4.0, 20.0, 0.8, 15.0);
        let text = serde_json::to_string(&set).unwrap();
        assert_eq!(
            text,
            "{\"max_mass_kg\":30.0,\"min_speed_mps\":4.0,\"max_speed_mps\":20.0,\"charge_s\":0.8,\
             \"up_bias_deg\":15.0}"
        );
        assert_eq!(serde_json::from_str::<Throw>(&text).unwrap(), set);
        let read: Throw = serde_json::from_str("{\"max_mass_kg\": 12}").unwrap();
        assert_eq!(read.max_mass_kg, Some(12.0));
        // A fumble: written only when it is set, read back as it was.
        assert!(!read.drops_on_jump() && read.bump_mps().is_none());
        let fumble: Throw =
            serde_json::from_str("{\"drop_on_jump\": true, \"drop_on_bump_mps\": 3.5}").unwrap();
        assert!(fumble.drops_on_jump());
        assert_eq!(fumble.bump_mps(), Some(3.5));
        assert_eq!(
            serde_json::to_string(&fumble).unwrap(),
            "{\"drop_on_jump\":true,\"drop_on_bump_mps\":3.5}"
        );
        assert_eq!(read.charge_s, None);
    }

    #[test]
    fn an_unknown_field_is_refused() {
        assert!(serde_json::from_str::<Throw>("{\"reach_m\": 2}").is_err());
    }

    #[test]
    fn the_left_out_numbers_are_the_named_defaults() {
        let plain = Throw::default();
        assert_eq!(plain.mass_limit_kg(), THROW_MAX_MASS_DEFAULT_KG);
        assert_eq!(plain.slowest_mps(), THROW_MIN_SPEED_DEFAULT_MPS);
        assert_eq!(plain.fastest_mps(), THROW_MAX_SPEED_DEFAULT_MPS);
        assert_eq!(plain.full_charge_s(), THROW_CHARGE_DEFAULT_S);
        assert_eq!(plain.bias_deg(), THROW_UP_BIAS_DEFAULT_DEG);
    }

    #[test]
    fn the_speed_follows_the_charge_and_stays_within_its_ends() {
        let set = Throw::new(20.0, 4.0, 20.0, 1.0, 10.0);
        assert_eq!(set.speed_mps(0.0), 4.0);
        assert_eq!(set.speed_mps(1.0), 20.0);
        assert_eq!(set.speed_mps(0.5), 12.0);
        assert_eq!(set.speed_mps(2.0), 20.0);
        assert_eq!(set.speed_mps(-1.0), 4.0);
        assert_eq!(set.speed_mps(f64::NAN), 4.0);
    }

    #[test]
    fn a_full_charge_slower_than_a_tap_is_refused() {
        let ctx = Ctx::WORLD;
        let bad = Throw {
            max_speed_mps: Some(3.0),
            min_speed_mps: Some(4.0),
            ..Throw::default()
        };
        let why = bad.validate(ctx).unwrap_err().to_string();
        assert!(
            why.contains("character.throw.max_speed_mps") && why.contains("4"),
            "{why}"
        );
        // The default minimum counts too.
        let bad = Throw {
            max_speed_mps: Some(3.0),
            ..Throw::default()
        };
        assert!(bad.validate(ctx).is_err());
        let good = Throw {
            max_speed_mps: Some(4.0),
            min_speed_mps: Some(4.0),
            ..Throw::default()
        };
        assert!(good.validate(ctx).is_ok());
        assert!(Throw::default().validate(ctx).is_ok());
    }
}
