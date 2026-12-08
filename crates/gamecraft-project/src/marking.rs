//! A pack's road marking kinds: the `markings.json` beside `pack.json`.

use gamecraft_world::format::{Format, Read};
use gamecraft_world::{MarkingKind, validate_marking_kinds};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ProjectError, ammo::said_id};

/// The catalog file beside `pack.json`.
pub const MARKINGS_FILE: &str = "markings.json";
/// The key that holds the format version of a marking catalog.
pub const MARKINGS_KEY: &str = "gamecraft_markings";
/// The version of the marking catalog's format this engine reads (`gamecraft_markings`).
pub const MARKINGS_VERSION: u32 = 1;

/// The marking catalog's format: its version key, the version this engine reads
/// ([`MARKINGS_VERSION`]) and the steps from older versions. Every file ever written is
/// version 1, so there are no steps; a file without the key is version 1 too
/// (`docs/design/formats.md`). The engine never writes the file: a pack brings it.
pub const MARKINGS_FORMAT: Format = Format {
    kind: "a marking catalog",
    key: MARKINGS_KEY,
    current: MARKINGS_VERSION,
    steps: &[],
};

/// The most kinds a pack lists: the world's limit
/// ([`gamecraft_world::limits::MARKING_KINDS_MAX`]).
pub const MARKING_KINDS_MAX: usize = gamecraft_world::limits::MARKING_KINDS_MAX;

/// A pack's kinds of road marking. A kind of the id of one of the engine's own kinds
/// ([`gamecraft_world::default_marking_kinds`]) replaces it; another adds one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkingCatalog {
    /// The kinds, each with a unique id, at most [`MARKING_KINDS_MAX`] of them.
    #[serde(default)]
    pub markings: Vec<MarkingKind>,
}

/// The catalog file as the typed reader finds it: the format version's key and the kinds, each
/// as its own JSON text, checked for syntax and left unparsed, so that a kind that does not
/// read is refused as a round of `ammo.json` is: its place, its id, and what is wrong with it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile<'a> {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_markings: Option<Value>,
    #[serde(default, borrow)]
    markings: Vec<&'a serde_json::value::RawValue>,
}

/// Reads only the format version of a catalog, ignoring everything else.
#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_markings: Option<Value>,
}

impl MarkingCatalog {
    /// Parses and checks a catalog, naming its file and invalid fields. The format version
    /// comes first ([`MARKINGS_FORMAT`]): a file of another version is refused as such, never as
    /// an unknown field, and a file without the key is version 1. A file the typed reader
    /// cannot read is refused by its version first when that is what is wrong with it.
    pub fn parse(text: &str, file: &str) -> Result<Self, ProjectError> {
        let raw: CatalogFile = match serde_json::from_str(text) {
            Ok(raw) => raw,
            Err(e) => return Self::refused(text, file, e),
        };
        if let Read::Older(from) = read_version(raw.gamecraft_markings.as_ref(), file)? {
            return Self::brought_up(text, file, from);
        }
        let mut markings = Vec::with_capacity(raw.markings.len());
        for (index, entry) in raw.markings.iter().enumerate() {
            let id = said_id(entry);
            let kind: MarkingKind = serde_json::from_str(entry.get())
                .map_err(|e| ProjectError::in_file(file, format!("markings[{index}]{id}: {e}")))?;
            markings.push(kind);
        }
        let catalog = MarkingCatalog { markings };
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
            && let Read::Older(from) = read_version(probe.gamecraft_markings.as_ref(), file)?
        {
            return Self::brought_up(text, file, from);
        }
        Err(ProjectError::in_file(
            file,
            format!("not a valid marking catalog: {error}"),
        ))
    }

    /// Finds a kind by its id.
    pub fn kind(&self, id: &str) -> Option<&MarkingKind> {
        self.markings.iter().find(|k| k.id == id)
    }

    /// Checks every kind and its id, as [`validate_marking_kinds`] does, naming the place of
    /// each in the file.
    pub fn validate(&self) -> Result<(), String> {
        validate_marking_kinds(&self.markings)
    }

    /// A catalog of an older format version, brought up on read: the whole file as a value,
    /// the format's steps ([`MARKINGS_FORMAT`]), then read again as the current version. No
    /// version older than the one this engine reads exists, so no file takes this path today.
    fn brought_up(text: &str, file: &str, from: u32) -> Result<Self, ProjectError> {
        let bad = |why: String| {
            ProjectError::in_file(file, format!("not a valid marking catalog: {why}"))
        };
        let value: Value = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        let Value::Object(mut map) = value else {
            return Err(bad(format!("a catalog is an object, not {value}")));
        };
        MARKINGS_FORMAT
            .migrate(&mut map, from)
            .map_err(|e| ProjectError::in_file(file, e))?;
        let text = Value::Object(map).to_string();
        Self::parse(&text, file)
    }
}

/// The version of a catalog, read before anything else of it ([`MARKINGS_FORMAT`]): `version`
/// is what its `gamecraft_markings` holds, `None` when the file has no such key (version 1).
fn read_version(version: Option<&Value>, file: &str) -> Result<Read, ProjectError> {
    MARKINGS_FORMAT
        .check(version)
        .map_err(|e| ProjectError::in_file(file, e))
}
