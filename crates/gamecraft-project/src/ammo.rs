//! A pack's ammunition catalog and named magazine loadouts.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_world::format::{Format, Read};
use gamecraft_world::{Ammo, AmmoRun, Launcher, validate_ammo_refs};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ProjectError, is_plain_name};

/// The catalog file beside `pack.json`.
pub const AMMO_FILE: &str = "ammo.json";
/// The key that holds the format version of an ammunition catalog.
pub const AMMO_KEY: &str = "gamecraft_ammo";
/// The version of the ammunition catalog's format this engine reads (`gamecraft_ammo`).
pub const AMMO_VERSION: u32 = 1;

/// The ammunition catalog's format: its version key, the version this engine reads
/// ([`AMMO_VERSION`]) and the steps from older versions. Every file ever written is version 1,
/// so there are no steps; a file without the key is version 1 too (`docs/design/formats.md`).
/// The engine never writes the file: a pack brings it.
pub const AMMO_FORMAT: Format = Format {
    kind: "an ammunition catalog",
    key: AMMO_KEY,
    current: AMMO_VERSION,
    steps: &[],
};

/// A catalog as the typed reader finds its rounds: each round's own JSON text, checked for
/// syntax and left unparsed, so that a round reads from its own text: what a round's `meta`
/// keeps is that text, spacing and order included.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile<'a> {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_ammo: Option<Value>,
    #[serde(default, borrow)]
    ammo: Vec<&'a serde_json::value::RawValue>,
    #[serde(default)]
    loadouts: BTreeMap<String, NamedLoadout>,
}

/// Reads only the format version of a catalog, ignoring everything else.
#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_ammo: Option<Value>,
}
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
    /// Parses and checks a catalog, naming its file and invalid fields. The format version
    /// comes first ([`AMMO_FORMAT`]): a file of another version is refused as such, never as an
    /// unknown field, and a file without the key is version 1. A well-formed file is read in
    /// one pass; one the typed reader cannot read is refused by its version first when that is
    /// what is wrong with it ([`Self::refused`]).
    pub fn parse(text: &str, file: &str) -> Result<Self, ProjectError> {
        let raw: CatalogFile<'_> = match serde_json::from_str(text) {
            Ok(raw) => raw,
            Err(e) => return Self::refused(text, file, e),
        };
        if let Read::Older(from) = read_version(raw.gamecraft_ammo.as_ref(), file)? {
            return Self::brought_up(text, file, from);
        }
        Self::from_raw(raw, file)
    }

    /// The catalog of a file the typed reader holds: round by round, so that a round that does
    /// not read is named by its place and its id.
    fn from_raw(raw: CatalogFile<'_>, file: &str) -> Result<Self, ProjectError> {
        let mut ammo = Vec::with_capacity(raw.ammo.len());
        for (index, entry) in raw.ammo.iter().enumerate() {
            let id = said_id(entry);
            let round: Ammo = serde_json::from_str(entry.get())
                .map_err(|e| ProjectError::in_file(file, format!("ammo[{index}]{id}: {e}")))?;
            ammo.push(round);
        }
        let catalog = Self {
            ammo,
            loadouts: raw.loadouts,
        };
        catalog
            .validate()
            .map_err(|e| ProjectError::in_file(file, e))?;
        Ok(catalog)
    }

    /// Why a catalog the typed reader cannot read is refused: its format version, when that
    /// is what is wrong with it (a newer file, a value that is not a version; an older one is
    /// brought up), else the reader's own sentence.
    fn refused(text: &str, file: &str, error: serde_json::Error) -> Result<Self, ProjectError> {
        if let Ok(probe) = serde_json::from_str::<VersionProbe>(text)
            && let Read::Older(from) = read_version(probe.gamecraft_ammo.as_ref(), file)?
        {
            return Self::brought_up(text, file, from);
        }
        Err(ProjectError::in_file(
            file,
            format!("not a valid ammo catalog: {error}"),
        ))
    }

    /// A catalog of an older format version, brought up on read: the whole file as a value,
    /// the format's steps ([`AMMO_FORMAT`]), then read again as the current version. No version
    /// older than the one this engine reads exists, so no file takes this path today.
    fn brought_up(text: &str, file: &str, from: u32) -> Result<Self, ProjectError> {
        let bad =
            |why: String| ProjectError::in_file(file, format!("not a valid ammo catalog: {why}"));
        let value: Value = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        let Value::Object(mut map) = value else {
            return Err(bad(format!("a catalog is an object, not {value}")));
        };
        AMMO_FORMAT
            .migrate(&mut map, from)
            .map_err(|e| ProjectError::in_file(file, e))?;
        let text = Value::Object(map).to_string();
        Self::parse(&text, file)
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

/// How the reader of a pack's cards names one that does not read, after its place: ` ("ball")`
/// when the card's own text has an `id`, nothing when it has none or is not JSON. Every card
/// reader of a pack refuses a card the same way: the file, the place, the id, and what is
/// wrong (`pack/ammo.json: ammo[2] ("ball"): unknown field ...`).
pub(crate) fn said_id(entry: &serde_json::value::RawValue) -> String {
    serde_json::from_str::<serde_json::Value>(entry.get())
        .ok()
        .and_then(|v| {
            v.get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .map_or_else(String::new, |id| format!(" ({id:?})"))
}

/// The version of a catalog, read before anything else of it ([`AMMO_FORMAT`]): `version` is
/// what its `gamecraft_ammo` holds, `None` when the file has no such key (version 1).
fn read_version(version: Option<&Value>, file: &str) -> Result<Read, ProjectError> {
    AMMO_FORMAT
        .check(version)
        .map_err(|e| ProjectError::in_file(file, e))
}
