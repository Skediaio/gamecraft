//! The `vault` block of a [`Character`](crate::Character): what it vaults, and whether its
//! jump asks for a vault first.

use crate::error::Ctx;
use crate::limits::{
    VAULT_HEIGHT_DEFAULT_M, VAULT_HEIGHT_MAX_M, VAULT_HEIGHT_MIN_M, VAULT_REACH_DEFAULT_M,
    VAULT_REACH_MAX_M, VAULT_REACH_MIN_M,
};
use crate::{Character, WorldError};
use serde::{Deserialize, Serialize};

fn is_default_height(v: &f64) -> bool {
    v.to_bits() == VAULT_HEIGHT_DEFAULT_M.to_bits()
}

fn is_default_reach(v: &f64) -> bool {
    v.to_bits() == VAULT_REACH_DEFAULT_M.to_bits()
}

/// Whether a flag is off: only an on flag is written.
fn is_off(set: &bool) -> bool {
    !*set
}

/// The `vault` block of a [`Character`](crate::Character): the obstacles it vaults or climbs
/// (`docs/design/vault.md`). Left out, it vaults as every character did before the block
/// existed: a top at most [`VAULT_HEIGHT_DEFAULT_M`] above its feet within
/// [`VAULT_REACH_DEFAULT_M`] of its circle, on a press of `vault` alone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Vault {
    /// The highest top it vaults or climbs onto, metres above its feet, from
    /// [`VAULT_HEIGHT_MIN_M`] to [`VAULT_HEIGHT_MAX_M`]. Default [`VAULT_HEIGHT_DEFAULT_M`].
    #[serde(skip_serializing_if = "is_default_height")]
    pub max_height_m: f64,
    /// How far ahead of its circle it finds the obstacle, metres, from [`VAULT_REACH_MIN_M`]
    /// to [`VAULT_REACH_MAX_M`]. Default [`VAULT_REACH_DEFAULT_M`].
    #[serde(skip_serializing_if = "is_default_reach")]
    pub reach_m: f64,
    /// Its jump asks for a vault first: a press of `jump` with an obstacle it may take in
    /// reach ahead vaults or climbs instead of jumping, and jumps when there is none. Default
    /// false; written only when true.
    #[serde(skip_serializing_if = "is_off")]
    pub on_jump: bool,
}

impl Default for Vault {
    /// The engine's numbers, the jump a jump.
    fn default() -> Self {
        Vault {
            max_height_m: VAULT_HEIGHT_DEFAULT_M,
            reach_m: VAULT_REACH_DEFAULT_M,
            on_jump: false,
        }
    }
}

impl Vault {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "character.vault.max_height_m",
            self.max_height_m,
            VAULT_HEIGHT_MIN_M,
            VAULT_HEIGHT_MAX_M,
            " metres",
        )?;
        ctx.range(
            "character.vault.reach_m",
            self.reach_m,
            VAULT_REACH_MIN_M,
            VAULT_REACH_MAX_M,
            " metres",
        )?;
        Ok(())
    }
}

impl Character {
    /// How far ahead of its circle it finds the obstacle it vaults, metres: its `vault`
    /// block's `reach_m`, else the engine's [`VAULT_REACH_DEFAULT_M`].
    pub fn vault_reach_m(&self) -> f64 {
        self.vault
            .map_or(VAULT_REACH_DEFAULT_M, |vault| vault.reach_m)
    }

    /// The highest top it vaults or climbs onto, metres above its feet: its `vault` block's
    /// `max_height_m`, else the engine's [`VAULT_HEIGHT_DEFAULT_M`].
    pub fn vault_max_height_m(&self) -> f64 {
        self.vault
            .map_or(VAULT_HEIGHT_DEFAULT_M, |vault| vault.max_height_m)
    }

    /// Whether a press of `jump` asks for a vault first: its `vault` block's `on_jump`.
    pub fn vaults_on_jump(&self) -> bool {
        self.vault.is_some_and(|vault| vault.on_jump)
    }
}
