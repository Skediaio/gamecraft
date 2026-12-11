//! The records of the player's runs beside the open world (`docs/design/records.md`), as a
//! host keeps them: one small JSON file in the save root of the world, `records.json`, read
//! when the world is opened and written when a record changed. In the browser there is no
//! file: the page keeps the same text in its local storage, and hands it over
//! ([`Host::take_records_text`]) and asks for it ([`Host::records_text`]).
//!
//! A records file is `{"gamecraft_records": 1, "records": {"best_s": 83.5}}`. A file that
//! cannot be used is not used whole: the session keeps what it had, and the host is told why.

use crate::host::Host;
use serde_json::{Value, json};
use std::collections::BTreeMap;
// The records file is native only: in the browser the page keeps the text.
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

/// The name of the records file in the save root of a world.
pub const RECORDS_FILE: &str = "records.json";

/// The most that is read of a records file: a file of more bytes is not used. Records are
/// numbers with names of at most 200 characters; this holds thousands.
pub const MAX_RECORDS_BYTES: u64 = 256 * 1024;

/// The text of a records file for `records`.
pub fn records_to_text(records: &BTreeMap<String, f64>) -> String {
    let shown: serde_json::Map<String, Value> = records
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect();
    json!({"gamecraft_records": 1, "records": shown}).to_string()
}

/// The records in the text of a records file; an error says why it cannot be used. Empty
/// records is a valid file, and so is an empty text.
pub fn parse_records(text: &str) -> Result<BTreeMap<String, f64>, String> {
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let value: Value = serde_json::from_str(text).map_err(|e| format!("it is not JSON: {e}"))?;
    let Some(object) = value.as_object() else {
        return Err("it is not an object".to_string());
    };
    if object.get("gamecraft_records").and_then(Value::as_u64) != Some(1) {
        return Err("its `gamecraft_records` is not 1".to_string());
    }
    let records = object
        .get("records")
        .ok_or_else(|| "it has no `records`".to_string())?;
    let Some(records) = records.as_object() else {
        return Err("its `records` is not an object".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, value) in records {
        let number = value
            .as_f64()
            .ok_or_else(|| format!("record {name:?} is not a number"))?;
        if !number.is_finite() {
            return Err(format!("record {name:?} is not a finite number"));
        }
        out.insert(name.clone(), number);
    }
    Ok(out)
}

impl Host {
    /// The records of the session as the text of a records file.
    pub fn records_text(&self) -> String {
        records_to_text(self.session().records())
    }

    /// The records in the text of a records file (`file` names it in a warning), in place of
    /// everything the session had: a warning when the text cannot be used, and then nothing
    /// changes; `None` when all is well.
    pub fn take_records_text(&mut self, text: &str, file: &str) -> Option<String> {
        match parse_records(text) {
            Ok(records) => {
                self.session_mut().set_records(records);
                None
            }
            Err(why) => Some(format!(
                "the records file {file} is not used, and the records start empty: {why}"
            )),
        }
    }

    /// The records file of the open world: `records.json` in its save root
    /// ([`Host::save_root`]); `None` where there is none to keep a save in either.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn records_file(&self) -> Option<PathBuf> {
        self.save_root().map(|root| root.join(RECORDS_FILE))
    }

    /// Natively, the records from the file of the open world ([`Host::records_file`]): a
    /// warning when it is there and cannot be used (nothing is taken from a file with an
    /// error) or cannot be read, `None` when all is well, when there is none, or when there
    /// is no folder to keep one in.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_records(&mut self) -> Option<String> {
        let path = self.records_file()?;
        let named = path.display().to_string();
        let Ok(metadata) = std::fs::metadata(&path) else {
            return None;
        };
        let size = metadata.len();
        if size > MAX_RECORDS_BYTES {
            return Some(format!(
                "the records file {named} is not used, and the records start empty: it is \
                 {size} bytes, over the {MAX_RECORDS_BYTES} read"
            ));
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => self.take_records_text(&text, &named),
            Err(e) => Some(format!(
                "the records file {named} cannot be read, and the records start empty: {e}"
            )),
        }
    }

    /// Natively, writes the records of the session to the file of the open world
    /// ([`Host::records_file`]) through a temporary file and a rename: the path written, or
    /// `None` where there is no folder to keep them in. No records remove the file.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_records(&self) -> Result<Option<PathBuf>, String> {
        let Some(path) = self.records_file() else {
            return Ok(None);
        };
        let named = path.display().to_string();
        if self.session().records().is_empty() {
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("the records file {named} cannot be removed: {e}"))?;
            }
            return Ok(Some(path));
        }
        let parent =
            Path::parent(&path).ok_or_else(|| format!("the records file {named} has no folder"))?;
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "the folder {} for the records cannot be made: {e}",
                parent.display()
            )
        })?;
        crate::files::write_whole(&path, self.records_text().as_bytes())
            .map_err(|e| format!("the records file {named} cannot be written: {e}"))?;
        Ok(Some(path))
    }
}

#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_records_file_goes_there_and_back_and_says_what_is_wrong() {
        let records = BTreeMap::from([("best_s".to_owned(), 83.5), ("runs".to_owned(), 12.0)]);
        let text = records_to_text(&records);
        assert_eq!(parse_records(&text).unwrap(), records);
        assert_eq!(parse_records("").unwrap(), BTreeMap::new());
        assert_eq!(
            parse_records(r#"{"gamecraft_records": 1, "records": {}}"#).unwrap(),
            BTreeMap::new()
        );
        for (text, why) in [
            ("{", "it is not JSON"),
            ("[]", "it is not an object"),
            (r#"{"records": {}}"#, "its `gamecraft_records` is not 1"),
            (r#"{"gamecraft_records": 1}"#, "it has no `records`"),
            (
                r#"{"gamecraft_records": 1, "records": []}"#,
                "its `records` is not an object",
            ),
            (
                r#"{"gamecraft_records": 1, "records": {"a": "fast"}}"#,
                "record \"a\" is not a number",
            ),
        ] {
            let said = parse_records(text).unwrap_err();
            assert!(said.contains(why), "{text}: {said}");
        }
    }
}
