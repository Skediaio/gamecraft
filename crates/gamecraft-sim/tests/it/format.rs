//! The version of a file is not part of the state hash (`docs/design/formats.md`): the same
//! world read from the file this engine writes, from a file without the key that says the
//! version, from a compact file, or from a file of an older version brought up by a migration
//! step hashes the same, and is saved as the same text.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::Sim;
use gamecraft_world::format::{Format, Read};
use gamecraft_world::{FORMAT_VERSION, World};
use serde_json::{Map, Value};

const SKIRMISH: &str = include_str!("../../../../examples/skirmish/world.gamecraft");

/// A test-only history of the document: an imaginary version 0 called the world's name its
/// `title`.
fn titled(doc: &mut Map<String, Value>) -> Result<(), String> {
    let Some(title) = doc.remove("title") else {
        return Err("the document has no `title`".into());
    };
    doc.insert("name".into(), title);
    Ok(())
}

/// The example as a JSON object.
fn object(text: &str) -> Map<String, Value> {
    serde_json::from_str::<Value>(text)
        .unwrap()
        .as_object()
        .cloned()
        .expect("an object")
}

/// The world document as if this engine read version 0: one step brings it to version 1.
const FROM_VERSION_0: Format = Format {
    kind: "the world document, in a test",
    key: "gamecraft",
    current: FORMAT_VERSION,
    steps: &[titled],
};

#[test]
fn the_file_version_is_not_part_of_the_state_hash() {
    let written = World::from_json(SKIRMISH).unwrap();
    let text = written.to_json().unwrap();
    let hash = Sim::new(written.clone()).unwrap().state_hash();

    // Without the key: version 1, the same world.
    let no_key = SKIRMISH.replacen("  \"gamecraft\": 1,\n", "", 1);
    assert_ne!(no_key, SKIRMISH);
    let w = World::from_json(&no_key).unwrap();
    assert_eq!(w, written);
    assert_eq!(Sim::new(w).unwrap().state_hash(), hash);

    // Compact, with the key last.
    let mut doc = object(SKIRMISH);
    let version = doc.remove("gamecraft").unwrap();
    let mut last = doc.clone();
    last.insert("gamecraft".into(), version);
    let compact = Value::to_string(&Value::Object(last));
    let w = World::from_json(&compact).unwrap();
    assert_eq!(Sim::new(w).unwrap().state_hash(), hash);

    // A file of an older version, brought up by a step: the same world, the same hash, and
    // saved as the text of the current version.
    let name = doc.remove("name").unwrap();
    doc.insert("title".into(), name);
    doc.insert("gamecraft".into(), Value::from(0));
    assert_eq!(FROM_VERSION_0.read(&mut doc), Ok(Read::Older(0)));
    assert_eq!(doc.get("gamecraft"), Some(&Value::from(FORMAT_VERSION)));
    assert!(doc.get("title").is_none());
    let w = World::from_value(Value::Object(doc)).unwrap();
    assert_eq!(w, written);
    assert_eq!(w.to_json().unwrap(), text);
    assert_eq!(Sim::new(w).unwrap().state_hash(), hash);
}
