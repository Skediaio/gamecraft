//! How a shared world treats its players (`network`, `docs/design/networking.md`, *Joining
//! late, dropping, coming back*): the rules of the game, not of the server, so they travel with
//! the world and a game master changes them with a command (`network.set`) while it is played.
//! A network server follows them; one that the world says nothing to keeps its own
//! configuration.

use serde::{Deserialize, Serialize};

use crate::error::{Ctx, WorldError};

/// What may become of the characters of a player whose client dropped: `neutral` (a neutral
/// input once: it stands where it stood), `hold` (its last input holds), `release` (its
/// behaviour takes it) and `remove` (it is taken out of the world).
pub const ABSENT_RULES: [&str; 4] = ["neutral", "hold", "release", "remove"];

/// The longest an absent seat may wait for its player, seconds: ten hours.
pub const ABSENT_KEEP_MAX_S: f64 = 36_000.0;

/// The shortest, seconds: a sixtieth, one tick.
pub const ABSENT_KEEP_MIN_S: f64 = 1.0 / 60.0;

/// The network rules of a world. Each one left out is the server's own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    /// What becomes of a dropped player's characters, one of [`ABSENT_RULES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absent: Option<String>,
    /// How long a dropped player's seat waits for it to come back, seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absent_keep_s: Option<f64>,
}

impl Network {
    /// Whether every rule is one the engine knows; the error names the field.
    pub fn validate(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if let Some(absent) = &self.absent
            && !ABSENT_RULES.contains(&absent.as_str())
        {
            let shown: String = absent.chars().take(40).collect();
            return Err(ctx.invalid(
                "network.absent",
                format!("\"{shown}\""),
                format!("it must be one of {}", ABSENT_RULES.join(", ")),
            ));
        }
        if let Some(keep) = self.absent_keep_s {
            ctx.range(
                "network.absent_keep_s",
                keep,
                ABSENT_KEEP_MIN_S,
                ABSENT_KEEP_MAX_S,
                " seconds",
            )?;
        }
        Ok(())
    }

    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        self.absent.is_none() && self.absent_keep_s.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_are_checked_and_name_the_field() {
        assert!(Network::default().validate().is_ok());
        let good = Network {
            absent: Some("remove".to_string()),
            absent_keep_s: Some(120.0),
        };
        assert!(good.validate().is_ok());
        let bad = Network {
            absent: Some("vanish".to_string()),
            ..Network::default()
        };
        let error = bad.validate().unwrap_err().to_string();
        assert!(
            error.contains("network.absent") && error.contains("neutral"),
            "{error}"
        );
        for keep in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e9] {
            let bad = Network {
                absent_keep_s: Some(keep),
                ..Network::default()
            };
            let error = bad.validate().unwrap_err().to_string();
            assert!(error.contains("network.absent_keep_s"), "{keep}: {error}");
        }
    }
}
