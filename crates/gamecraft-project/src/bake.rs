//! What a bake left in a project, so that the next bake of the same script replaces it and
//! nothing else: `gamecraft-cli project bake SCRIPT --into DIR` runs a script of commands and
//! saves the result as a project of cells, and writes this record beside the world's
//! `world.json`. A later bake removes what the record names before it runs the script again:
//! the entities of the layers the script owns, the prefabs it made that the script no longer
//! makes, and the terrain edits it added between two places of the list. A prefab the script
//! makes again is replaced, not removed. Everything else in the project (a layer edited by
//! hand, a prefab made by hand, an asset) stays as it is.
//!
//! Text, like every file of a project: stable and pretty, so it diffs and never holds a clock
//! reading.
//!
//! The record says its format version in `gamecraft_bake` ([`BAKE_RECORD_FORMAT`],
//! `docs/design/formats.md`). There are two formats: 1 held the layers and the terrain edits,
//! 2 adds the prefabs the bake makes. A record of the first format is brought up on read by
//! the format's one step, and keeps in memory what it is: one whose bake did not track
//! prefabs. That is why the record is the one file whose writer does not always write the
//! current version: the second format must say which prefabs the bake made, and such a record
//! cannot, so it is written as a record of the first format again, which every engine reads.

use gamecraft_world::format::{Format, Read};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The name of the record's file, in the folder of the world (`worlds/<world>/bake.json`).
pub const BAKE_FILE: &str = "bake.json";
/// The version of the bake record's format this engine reads and writes (`gamecraft_bake`):
/// 2 adds the prefabs the script makes to what 1 held.
pub const BAKE_FORMAT: u32 = 2;
/// The first format of the record's file: layers and terrain edits, no prefabs.
pub const BAKE_FORMAT_FIRST: u32 = 1;

/// The bake record's format: its version key, the version this engine writes ([`BAKE_FORMAT`])
/// and the steps from older versions: one, from the first format.
pub const BAKE_RECORD_FORMAT: Format = Format {
    kind: "a bake record",
    key: "gamecraft_bake",
    current: BAKE_FORMAT,
    steps: &[first_to_second],
};

/// The step from the first format to the second. A record of the first format says nothing of
/// the prefabs the bake made, and no step can put it in, so it changes no key. It refuses a
/// record of format 1 that has `prefabs`, which that format cannot have. What the first format
/// does not say is kept by the reader: such a record has no prefabs ([`BakeRecord::prefabs`]).
fn first_to_second(record: &mut Map<String, Value>) -> Result<(), String> {
    if record.contains_key("prefabs") {
        return Err(
            "`gamecraft_bake` is 1, which has no `prefabs`: a record with them gives 2".into(),
        );
    }
    Ok(())
}

/// What a bake left in a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BakeRecord {
    /// The layers the script owns, sorted and without doubles: the project's default layer
    /// (where its commands add entities that name no layer) and every layer a step names.
    /// The next bake removes every entity of these layers before it runs.
    pub layers: Vec<String>,
    /// The prefabs the script makes (`prefab.add`), sorted and without doubles. The next bake
    /// replaces the ones its script makes again, and removes the ones it no longer makes when
    /// nothing places them. A prefab that is not listed is not the bake's to replace. `None`
    /// for a record of the first format, written before prefabs were tracked: the next bake
    /// takes every prefab its script makes again as the last bake's.
    pub prefabs: Option<Vec<String>>,
    /// The places of the terrain edits the bake added, as `before..after` in the list of
    /// edits: the next bake removes the edits `before..after` when the list still ends at
    /// `after`, and refuses when something was sculpted since (a re-run would stack them).
    pub terrain_edits: [usize; 2],
}

impl BakeRecord {
    /// The record of a bake that made the prefabs `prefabs` over the layers `layers` (both
    /// sorted, without doubles) and added the terrain edits `before..after`.
    pub fn new(
        layers: Vec<String>,
        prefabs: Vec<String>,
        before: usize,
        after: usize,
    ) -> BakeRecord {
        let (mut layers, mut prefabs) = (layers, prefabs);
        layers.sort();
        layers.dedup();
        prefabs.sort();
        prefabs.dedup();
        BakeRecord {
            layers,
            prefabs: Some(prefabs),
            terrain_edits: [before, after],
        }
    }

    /// The record's file in the folder of the world `world_dir` (`worlds/<world>`).
    pub fn path(world_dir: &Path) -> PathBuf {
        world_dir.join(BAKE_FILE)
    }

    /// The record as the text of its file: pretty JSON with a stable order. A record of the
    /// first format (no prefabs) is written as one again: the second format must say which
    /// prefabs the bake made, and such a record cannot (`docs/design/formats.md`).
    pub fn to_text(&self) -> String {
        let mut map = serde_json::Map::new();
        let format = if self.prefabs.is_some() {
            BAKE_FORMAT
        } else {
            BAKE_FORMAT_FIRST
        };
        map.insert("gamecraft_bake".into(), json!(format));
        map.insert("layers".into(), json!(self.layers));
        if let Some(prefabs) = &self.prefabs {
            map.insert("prefabs".into(), json!(prefabs));
        }
        map.insert("terrain_edits".into(), json!(self.terrain_edits));
        let mut text = serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default();
        text.push('\n');
        text
    }

    /// The record in the text of its file: one written by this engine, or one of the first
    /// format (no prefabs). The format version is read first, as for every file
    /// (`gamecraft_world::format`): a file without the key is version 1, an older one is brought
    /// up by the format's step, and a newer one is refused naming both versions and the engine.
    /// An error, never a panic, for a file of another format or with a field that is not what
    /// it should be.
    pub fn parse(text: &[u8]) -> Result<BakeRecord, String> {
        let bad = |why: &str| format!("the bake record is not one: {why}");
        let value: Value =
            serde_json::from_slice(text).map_err(|e| bad(&format!("not JSON ({e})")))?;
        let Value::Object(mut map) = value else {
            return Err(bad("not an object"));
        };
        let read = BAKE_RECORD_FORMAT
            .read(&mut map)
            .map_err(|e| bad(&e.to_string()))?;
        let layers = names(&map, "layers")?;
        // A record that was of the first format, or one without its key: the bake that wrote
        // it did not say which prefabs it made.
        let prefabs = if read == Read::Older(BAKE_FORMAT_FIRST) {
            None
        } else {
            Some(names(&map, "prefabs")?)
        };
        let [before, after]: [u64; 2] = match map.get("terrain_edits") {
            Some(Value::Array(list)) if list.len() == 2 => {
                let first = list.first().and_then(Value::as_u64);
                let second = list.get(1).and_then(Value::as_u64);
                match (first, second) {
                    (Some(before), Some(after)) => [before, after],
                    _ => return Err(bad("`terrain_edits` holds something else than two places")),
                }
            }
            _ => return Err(bad("`terrain_edits` is missing or not a pair")),
        };
        let (Ok(before), Ok(after)) = (usize::try_from(before), usize::try_from(after)) else {
            return Err(bad("`terrain_edits` is too large for this platform"));
        };
        if after < before {
            return Err(bad("`terrain_edits` ends before it starts"));
        }
        Ok(BakeRecord {
            layers,
            prefabs,
            terrain_edits: [before, after],
        })
    }
}

/// The list `key` of the record: names, none empty.
fn names(map: &serde_json::Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let bad = |why: &str| format!("the bake record is not one: {why}");
    let mut out = Vec::new();
    match map.get(key) {
        Some(Value::Array(list)) => {
            for item in list {
                let Some(name) = item.as_str().filter(|s| !s.is_empty()) else {
                    return Err(bad(&format!("`{key}` holds something else than names")));
                };
                out.push(name.to_string());
            }
        }
        _ => return Err(bad(&format!("`{key}` is missing or not a list"))),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_round_trips_in_a_stable_text() {
        let record = BakeRecord::new(
            vec!["roads".into(), "main".into(), "main".into()],
            vec!["crate".into(), "lamp".into(), "lamp".into()],
            0,
            12,
        );
        assert_eq!(record.layers, vec!["main".to_string(), "roads".to_string()]);
        assert_eq!(
            record.prefabs,
            Some(vec!["crate".to_string(), "lamp".to_string()])
        );
        let text = record.to_text();
        assert_eq!(
            text,
            "{\n  \"gamecraft_bake\": 2,\n  \"layers\": [\n    \"main\",\n    \"roads\"\n  ],\n  \
             \"prefabs\": [\n    \"crate\",\n    \"lamp\"\n  ],\n  \"terrain_edits\": [\n    0,\n    \
             12\n  ]\n}\n"
        );
        assert_eq!(BakeRecord::parse(text.as_bytes()).unwrap(), record);
        let empty = BakeRecord::new(Vec::new(), Vec::new(), 3, 3);
        assert_eq!(
            BakeRecord::parse(empty.to_text().as_bytes()).unwrap(),
            empty
        );
        assert_eq!(BakeRecord::path(Path::new("w")), Path::new("w/bake.json"));
    }

    #[test]
    fn a_record_of_the_first_format_has_no_prefabs() {
        let first = "{\n  \"gamecraft_bake\": 1,\n  \"layers\": [\"main\"],\n  \"terrain_edits\": \
                     [0, 2]\n}\n";
        let record = BakeRecord::parse(first.as_bytes()).unwrap();
        assert_eq!(
            (record.layers.clone(), record.prefabs.clone()),
            (vec!["main".to_string()], None)
        );
        assert_eq!(record.terrain_edits, [0, 2]);
        // Written again, it is a record of the first format still: it cannot say what the
        // bake made.
        let again = record.to_text();
        assert!(
            again.starts_with("{\n  \"gamecraft_bake\": 1,\n") && !again.contains("prefabs"),
            "{again}"
        );
        assert_eq!(BakeRecord::parse(again.as_bytes()).unwrap(), record);
        let mixed = first.replace(
            "\"terrain_edits\"",
            "\"prefabs\": [\"crate\"],\n  \"terrain_edits\"",
        );
        assert!(
            BakeRecord::parse(mixed.as_bytes())
                .err()
                .unwrap_or_default()
                .contains("which has no `prefabs`")
        );
    }

    #[test]
    fn a_record_that_is_not_one_says_what_is_wrong() {
        for (text, why) in [
            // A file without its key is a record of the first format, which has its own
            // refusals; the version is not one of them.
            ("{}", "`layers` is missing or not a list"),
            ("[]", "not an object"),
            ("not json", "not JSON"),
            (
                "{\"gamecraft_bake\": 2}",
                "`layers` is missing or not a list",
            ),
            (
                "{\"gamecraft_bake\": 1}",
                "`layers` is missing or not a list",
            ),
            (
                "{\"gamecraft_bake\": 2, \"layers\": [1]}",
                "`layers` holds something else than names",
            ),
            (
                "{\"gamecraft_bake\": 2, \"layers\": [], \"terrain_edits\": [3]}",
                "`prefabs` is missing or not a list",
            ),
            (
                "{\"gamecraft_bake\": 2, \"layers\": [], \"prefabs\": \"crate\", \"terrain_edits\": [3]}",
                "`prefabs` is missing or not a list",
            ),
            (
                "{\"gamecraft_bake\": 2, \"layers\": [], \"prefabs\": [\"\"], \"terrain_edits\": [3]}",
                "`prefabs` holds something else than names",
            ),
            // Brought up by the step, a record of the first format has no prefabs to read.
            (
                "{\"gamecraft_bake\": 1, \"layers\": [], \"terrain_edits\": [3]}",
                "not a pair",
            ),
            (
                "{\"gamecraft_bake\": 1, \"layers\": [], \"terrain_edits\": [4, 2]}",
                "ends before it starts",
            ),
            // A newer format is refused with the framework's sentence, naming both versions
            // and the engine.
            (
                "{\"gamecraft_bake\": 3, \"layers\": [], \"prefabs\": [], \"terrain_edits\": [4, 2]}",
                "gamecraft_bake (the format version of a bake record) is 3; this engine reads \
                 version 2 only (GameCraft ",
            ),
        ] {
            let error = BakeRecord::parse(text.as_bytes()).err().unwrap_or_default();
            assert!(error.contains(why), "{text}: {error}");
        }
    }
}
