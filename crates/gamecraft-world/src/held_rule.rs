//! What a behaviour does when something the navigation mesh does not know holds its
//! character back (`docs/design/navigation.md`, *Held back by what the mesh does not know*):
//! the `held` block of a `behaviour` component.
//!
//! **The recipe** is two numbers: `{"type": "behaviour", "path": "nav", "held": {"after_s": 1,
//! "tries": 2}}`. A character that walks the mesh and makes less than a quarter of the
//! progress it set out to make for `after_s` seconds is held: the simulation says so
//! (`nav.held` in `sim.state` and `entity.get`, the event `nav.held`) and, unless the one
//! that holds it is a character still on its way, the engine gets it round what holds it: a
//! sidestep on the mesh with the blocker's footprint kept out, then a new way, `tries` times
//! in all, and then the order fails and says why. `tries: 0` only says so.
//!
//! **Nothing else is stored.** Whether a character is held follows from how it moves, and is
//! runtime state of the simulation, never of the document. A behaviour without the block walks
//! and hashes as it always did, with the engine's numbers.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{HELD_AFTER_S_MAX, HELD_AFTER_S_MIN, HELD_TRIES_MAX};
use serde::{Deserialize, Serialize};

/// Seconds without progress along its way before a character whose `held` block says nothing
/// counts as held: a character that is merely giving way steps aside within that time.
pub const HELD_AFTER_S_DEFAULT: f64 = 1.0;

/// How many tries a character whose `held` block says nothing makes to get round what holds
/// it: a sidestep, then a new way; then its order fails and says why.
pub const HELD_TRIES_DEFAULT: u8 = 2;

// Bit equality: only the exact default is left out, so every other value reads back the same.
fn is_default_after(v: &f64) -> bool {
    v.to_bits() == HELD_AFTER_S_DEFAULT.to_bits()
}

fn is_default_tries(v: &u8) -> bool {
    *v == HELD_TRIES_DEFAULT
}

/// The `held` block of a [`Behaviour`](crate::Behaviour): how long a character that walks the
/// navigation mesh is held back before it says so, and how many times it tries to get round
/// what holds it. Left out, the engine's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HeldRule {
    /// Seconds it makes less than a quarter of the progress it set out to make before it
    /// counts as held, 0.1 to 60. Default 1. Written only when it is not 1.
    #[serde(skip_serializing_if = "is_default_after")]
    pub after_s: f64,
    /// How many times it tries to get round what holds it before its order fails, 0 to 10:
    /// the first try is a sidestep on the mesh, the others a new way, each with the
    /// blocker's footprint kept out. 0: it only says so, and a script decides. Default 2.
    /// Written only when it is not 2.
    #[serde(skip_serializing_if = "is_default_tries")]
    pub tries: u8,
}

impl Default for HeldRule {
    /// The engine's numbers.
    fn default() -> Self {
        HeldRule {
            after_s: HELD_AFTER_S_DEFAULT,
            tries: HELD_TRIES_DEFAULT,
        }
    }
}

impl HeldRule {
    /// The rule a behaviour goes by: its own block, else the engine's numbers.
    pub fn or_default(rule: Option<&HeldRule>) -> HeldRule {
        rule.copied().unwrap_or_default()
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "behaviour.held.after_s",
            self.after_s,
            HELD_AFTER_S_MIN,
            HELD_AFTER_S_MAX,
            " seconds",
        )?;
        if self.tries > HELD_TRIES_MAX {
            return Err(ctx.invalid(
                "behaviour.held.tries",
                self.tries.to_string(),
                format!("at most {HELD_TRIES_MAX} tries; 0 only says the character is held"),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_writes_only_what_is_not_the_default_and_reads_back_the_same() {
        let text = serde_json::to_string(&HeldRule::default()).unwrap();
        assert_eq!(text, "{}", "a block at the engine's numbers");
        let text = serde_json::to_string(&HeldRule {
            after_s: 0.5,
            ..HeldRule::default()
        })
        .unwrap();
        assert_eq!(text, "{\"after_s\":0.5}");
        let rule = HeldRule {
            after_s: 2.5,
            tries: 0,
        };
        let text = serde_json::to_string(&rule).unwrap();
        assert_eq!(text, "{\"after_s\":2.5,\"tries\":0}");
        assert_eq!(serde_json::from_str::<HeldRule>(&text).unwrap(), rule);
        // Every field may be left out; an unknown one is refused.
        assert_eq!(
            serde_json::from_str::<HeldRule>("{}").unwrap(),
            HeldRule::default()
        );
        assert!(serde_json::from_str::<HeldRule>("{\"share\": 0.5}").is_err());
        assert_eq!(HeldRule::or_default(None), HeldRule::default());
        assert_eq!(HeldRule::or_default(Some(&rule)), rule);
    }
}
