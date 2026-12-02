//! A pack's ammunition catalog and named magazine loadouts.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_world::{Ammo, AmmoRun, Launcher, validate_ammo_refs};
use serde::{Deserialize, Serialize};

use crate::{ProjectError, is_plain_name};

/// The catalog file beside `pack.json`.
pub const AMMO_FILE: &str = "ammo.json";
/// Maximum number of ammunition types or named loadouts in a pack.
pub const MAX_AMMO_ENTRIES: usize = 256;

/// A pack's ammunition types and named loadouts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmmoCatalog {
    /// Ammunition types, each with a unique id.
    pub ammo: Vec<Ammo>,
    /// Named loadouts for later use by launchers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub loadouts: BTreeMap<String, NamedLoadout>,
}

/// A fixed magazine loadout or a repeating pattern.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedLoadout {
    /// Runs in a fixed magazine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loadout: Option<Vec<AmmoRun>>,
    /// Runs repeated through a magazine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<Vec<AmmoRun>>,
}

impl AmmoCatalog {
    /// Parses and checks a catalog, naming its file and invalid fields.
    pub fn parse(text: &str, file: &str) -> Result<Self, ProjectError> {
        let catalog: Self = serde_json::from_str(text)
            .map_err(|e| ProjectError::in_file(file, format!("not a valid ammo catalog: {e}")))?;
        catalog
            .validate()
            .map_err(|e| ProjectError::in_file(file, e))?;
        Ok(catalog)
    }

    /// Finds a round by its id.
    pub fn ammo(&self, id: &str) -> Option<&Ammo> {
        self.ammo.iter().find(|ammo| ammo.id == id)
    }

    /// Checks the catalog, named loadouts and their references.
    pub fn validate(&self) -> Result<(), String> {
        if self.ammo.len() > MAX_AMMO_ENTRIES {
            return Err(format!("ammo lists more than {MAX_AMMO_ENTRIES} entries"));
        }
        let mut ids = BTreeSet::new();
        for (index, ammo) in self.ammo.iter().enumerate() {
            ammo.validate().map_err(|e| format!("ammo[{index}]: {e}"))?;
            if !ids.insert(&ammo.id) {
                return Err(format!("ammo[{index}].id {:?} is duplicated", ammo.id));
            }
        }
        if self.loadouts.len() > MAX_AMMO_ENTRIES {
            return Err(format!(
                "loadouts lists more than {MAX_AMMO_ENTRIES} entries"
            ));
        }
        for (name, loadout) in &self.loadouts {
            if !is_plain_name(name) {
                return Err(format!(
                    "loadouts.{name}: a name must be 1 to 64 ASCII letters, digits, `-` or `_`"
                ));
            }
            if loadout.loadout.is_some() == loadout.pattern.is_some() {
                return Err(format!(
                    "loadouts.{name}: give exactly one of loadout or pattern"
                ));
            }
            let launcher = Launcher {
                loadout: loadout.loadout.clone(),
                pattern: loadout.pattern.clone(),
                ..Launcher::default()
            };
            validate_ammo_refs(&launcher, &self.ammo)
                .map_err(|e| format!("loadouts.{name}: {e}"))?;
        }
        Ok(())
    }
}
