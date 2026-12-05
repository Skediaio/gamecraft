//! Versioned checkpoint envelope. The session supplies the journal that reconstructs
//! the simulation state, including the physics solver's contact history.

use crate::{Input, Sim};
use gamecraft_world::EntityId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The checkpoint schema understood by this engine.
pub const SAVE_FORMAT: u32 = 1;

/// A deterministic checkpoint at a command boundary.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    /// Checkpoint schema version.
    pub gamecraft_save: u32,
    /// The running world document.
    pub world: Value,
    /// The simulation's tick.
    pub tick: u64,
    /// Seconds since the simulation started.
    pub time_s: f64,
    /// Inputs held for the next tick.
    pub inputs: BTreeMap<EntityId, Input>,
    /// The state hash as 16 hexadecimal digits.
    pub hash: String,
    /// The command history through this checkpoint.
    pub journal: Value,
}

impl Sim {
    /// Captures a checkpoint's world and boundary state with the session's replay history.
    pub fn save(&self, journal: Value) -> Result<Save, String> {
        let world = self.world.to_json().map_err(|e| e.to_string())?;
        let world = serde_json::from_str(&world).map_err(|e| e.to_string())?;
        Ok(Save {
            gamecraft_save: SAVE_FORMAT,
            world,
            tick: self.tick,
            time_s: self.time_s(),
            inputs: self.inputs.clone(),
            hash: format!("{:016x}", self.state_hash()),
            journal,
        })
    }
}
