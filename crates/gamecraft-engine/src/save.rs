//! A save of a running game (`docs/design/save.md`): the checkpoint `sim.save` answers and
//! `sim.load` reads (`save_cmds`), and its file format, version [`SAVE_FORMAT`], on the one
//! framework of every file the engine reads (`gamecraft_world::format`,
//! `docs/design/formats.md`).
//!
//! A save is the world as the simulation runs it, the boundary (the tick, the clock, the
//! inputs held and the state hash) and the journal through that tick. The simulation keeps
//! what it holds in the solver's own way (the contacts of the last step, a body's sleep
//! state), which is not written: loading replays the journal as uninterrupted play would,
//! then compares the boundary before the session is replaced. Nothing derived is in it.

use crate::journal::hash_text;
use gamecraft_sim::{Input, Sim};
use gamecraft_world::EntityId;
use gamecraft_world::format::{Format, Read};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The version of the save file format this engine reads and writes (`gamecraft_save`).
pub const SAVE_FORMAT: u32 = 1;

/// The save file format: its version key, the version this engine writes ([`SAVE_FORMAT`])
/// and the steps from older versions. Every file ever written is version 1, so there are no
/// steps; a file without the key is version 1 too (`docs/design/formats.md`).
pub const SAVE_FILE_FORMAT: Format = Format {
    kind: "a save",
    key: "gamecraft_save",
    current: SAVE_FORMAT,
    steps: &[],
};

/// A checkpoint at a command boundary: what [`Save::of`] takes of a simulation and of its
/// session's journal, what `sim.save` answers and `sim.load` reads.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    /// The format version ([`SAVE_FILE_FORMAT`]); read first, and written first. Absent in a
    /// file of version 1 written without it.
    #[serde(default)]
    gamecraft_save: u32,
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
    /// The command history through this checkpoint: a journal file ([`crate::journal`]).
    pub journal: Value,
}

impl Save {
    /// The format version the checkpoint says ([`SAVE_FORMAT`] for one this engine read).
    pub fn version(&self) -> u32 {
        self.gamecraft_save
    }

    /// The checkpoint of `sim` with the session's journal through its tick (`journal`: a
    /// journal file as a value, whose `final` state is the simulation's now).
    pub fn of(sim: &Sim, journal: Value) -> Result<Save, String> {
        let world = sim.world().to_json().map_err(|e| e.to_string())?;
        let world = serde_json::from_str(&world).map_err(|e| e.to_string())?;
        Ok(Save {
            gamecraft_save: SAVE_FORMAT,
            world,
            tick: sim.tick(),
            time_s: sim.time_s(),
            inputs: sim.inputs().clone(),
            hash: hash_text(sim.state_hash()),
            journal,
        })
    }

    /// The checkpoint `sim.load` was given: its format version first ([`SAVE_FILE_FORMAT`]),
    /// so a save of another version is refused as such, never as an unknown field, and one
    /// without the key is version 1; then its fields, unknown ones refused.
    pub fn read(value: &Value) -> Result<Save, String> {
        let read = SAVE_FILE_FORMAT
            .check(value.get("gamecraft_save"))
            .map_err(|e| e.to_string())?;
        let mut value = value.clone();
        if let Read::Older(from) = read {
            // The format's steps, as for any older file. None exists today.
            let Value::Object(mut map) = value else {
                return Err("a save is a JSON object".to_string());
            };
            SAVE_FILE_FORMAT
                .migrate(&mut map, from)
                .map_err(|e| e.to_string())?;
            value = Value::Object(map);
        }
        let mut save: Save = serde_json::from_value(value).map_err(|e| e.to_string())?;
        save.gamecraft_save = SAVE_FORMAT;
        Ok(save)
    }
}
