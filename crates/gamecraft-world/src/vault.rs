//! The `vault` block of a [`Character`](crate::Character): what it vaults and climbs onto.

use crate::error::Ctx;
use crate::limits::{
    VAULT_HEIGHT_DEFAULT_M, VAULT_HEIGHT_MAX_M, VAULT_HEIGHT_MIN_M, VAULT_REACH_DEFAULT_M,
    VAULT_REACH_MAX_M, VAULT_REACH_MIN_M, VAULT_ROOM_DEFAULT_M, VAULT_ROOM_MAX_M, VAULT_ROOM_MIN_M,
};
use crate::{Character, WorldError};
use serde::{Deserialize, Serialize};

fn is_default_height(v: &f64) -> bool {
    v.to_bits() == VAULT_HEIGHT_DEFAULT_M.to_bits()
}

fn is_default_reach(v: &f64) -> bool {
    v.to_bits() == VAULT_REACH_DEFAULT_M.to_bits()
}

fn is_default_room(v: &f64) -> bool {
    v.to_bits() == VAULT_ROOM_DEFAULT_M.to_bits()
}

/// The `vault` block of a [`Character`](crate::Character): the obstacles it vaults or climbs
/// (`docs/design/vault.md`). Left out, it vaults by the engine's numbers: a top at most
/// [`VAULT_HEIGHT_DEFAULT_M`] above its feet within [`VAULT_REACH_DEFAULT_M`] of its circle,
/// gone over when there is standing room within [`VAULT_ROOM_DEFAULT_M`] beyond it, else
/// climbed onto. A press of `vault` asks for it, and so does a press of `jump` when there is
/// such an obstacle ahead: then it vaults or climbs instead of jumping.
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
    /// How far beyond the far side of the obstacle it looks for standing room, metres: found
    /// within it, it goes **over**; not, it climbs **onto** the top. From
    /// [`VAULT_ROOM_MIN_M`] to [`VAULT_ROOM_MAX_M`]. Default [`VAULT_ROOM_DEFAULT_M`].
    #[serde(skip_serializing_if = "is_default_room")]
    pub room_beyond_m: f64,
}

impl Default for Vault {
    /// The engine's numbers.
    fn default() -> Self {
        Vault {
            max_height_m: VAULT_HEIGHT_DEFAULT_M,
            reach_m: VAULT_REACH_DEFAULT_M,
            room_beyond_m: VAULT_ROOM_DEFAULT_M,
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
        ctx.range(
            "character.vault.room_beyond_m",
            self.room_beyond_m,
            VAULT_ROOM_MIN_M,
            VAULT_ROOM_MAX_M,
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

    /// How far beyond the far side of an obstacle it looks for standing room, metres: its
    /// `vault` block's `room_beyond_m`, else the engine's [`VAULT_ROOM_DEFAULT_M`].
    pub fn vault_room_beyond_m(&self) -> f64 {
        self.vault
            .map_or(VAULT_ROOM_DEFAULT_M, |vault| vault.room_beyond_m)
    }
}
