//! The versions of the files the engine reads itself (`docs/design/formats.md`): the journal,
//! a controls file and a save. All are on the one framework (`gamecraft_world::format`): a
//! file without the key that says its version is version 1, a file of a newer version is
//! refused naming both versions and the engine, before anything else of it is read, and a
//! file the engine writes says its version.

// Test code: clippy.toml allows these inside `#[test]` functions only, not in the helpers of
// an integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::controls::Layer;
use gamecraft_engine::journal::Journal;

/// This engine's version, as a refusal of a newer file names it.
const ENGINE: &str = env!("CARGO_PKG_VERSION");

/// The refusal of a newer file of a kind this engine reads at `current`: the framework's
/// whole sentence.
fn assert_refused_newer(e: &str, key: &str, kind: &str, found: u32, current: u32) {
    assert!(
        e.contains(&format!(
            "{key} (the format version of {kind}) is {found}; this engine reads version \
             {current} only (GameCraft {ENGINE}), so a newer engine wrote the file: update \
             GameCraft to read it"
        )),
        "{e}"
    );
}

#[test]
fn a_journal_without_its_version_is_version_1_and_says_it_once_written() {
    const SAID: &str = r#"{"gamecraft_journal": 1, "world": {"gamecraft": 1}}"#;
    let journal = Journal::from_json(r#"{"world": {"gamecraft": 1}}"#).unwrap();
    // Written, the journal says its version, first.
    let text = journal.to_json().unwrap();
    assert!(text.starts_with("{\"gamecraft_journal\": 1,\n"), "{text}");
    assert_eq!(text, Journal::from_json(SAID).unwrap().to_json().unwrap());
    assert_eq!(Journal::from_json(&text).unwrap().to_json().unwrap(), text);
}

#[test]
fn a_journal_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    // The version is read first: nothing else of the file is read, so its unknown key is not
    // what is reported, and its world and entries are not looked at.
    let e = Journal::from_json(
        r#"{"gamecraft_journal": 2, "world": {"gamecraft": 99}, "entries": [{"tick": "x"}], "later": 1}"#,
    )
    .unwrap_err();
    assert_refused_newer(&e, "gamecraft_journal", "a journal", 2, 1);
    assert!(!e.contains("later") && !e.contains("unknown field"), "{e}");
}

#[test]
fn a_controls_file_without_its_version_is_version_1_and_says_it_once_written() {
    const SAID: &str = r#"{"gamecraft_controls": 1, "bindings": {"jump": ["KeyX"]}}"#;
    let layer = Layer::parse(r#"{"bindings": {"jump": ["KeyX"]}}"#).unwrap();
    assert_eq!(layer, Layer::parse(SAID).unwrap());
    // Written, the file says its version.
    let text = layer.to_text();
    assert!(text.contains("\"gamecraft_controls\": 1"), "{text}");
    assert_eq!(Layer::parse(&text).unwrap(), layer);
}

#[test]
fn a_controls_file_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    // The version comes first: an unknown key of the newer file is not what is reported.
    let e = Layer::parse(r#"{"gamecraft_controls": 2, "bindings": {}, "later": 1}"#).unwrap_err();
    assert_refused_newer(&e, "gamecraft_controls", "a controls file", 2, 1);
    assert!(!e.contains("later"), "{e}");
    // Read as JSON too, and knowing the actions a lower layer declares.
    let value = serde_json::json!({"gamecraft_controls": 3, "bindings": {}});
    let e = Layer::from_json(&value).unwrap_err();
    assert_refused_newer(&e, "gamecraft_controls", "a controls file", 3, 1);
    let e = Layer::parse_knowing(r#"{"gamecraft_controls": 2}"#, &|_| None).unwrap_err();
    assert_refused_newer(&e, "gamecraft_controls", "a controls file", 2, 1);
}

#[test]
fn a_save_without_its_version_is_version_1_and_says_it_once_written() {
    let mut session = crate::common::playing();
    session
        .run("sim.step", &serde_json::json!({"ticks": 3}))
        .unwrap();
    let save = session.run("sim.save", &serde_json::json!({})).unwrap();
    // Written, the save says its version, first.
    let text = serde_json::to_string(&save).unwrap();
    assert!(text.starts_with("{\"gamecraft_save\":1,"), "{text}");
    // A save without the key is version 1: it reads, and the session it gives is the same.
    let mut bare = save.clone();
    assert_eq!(
        bare.as_object_mut().unwrap().remove("gamecraft_save"),
        Some(serde_json::json!(1))
    );
    let mut resumed = crate::common::example();
    resumed
        .run("sim.load", &serde_json::json!({"save": bare}))
        .unwrap();
    assert_eq!(
        resumed.run("sim.save", &serde_json::json!({})).unwrap(),
        save
    );
}

#[test]
fn a_save_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    let mut session = crate::common::playing();
    let mut save = session.run("sim.save", &serde_json::json!({})).unwrap();
    save["gamecraft_save"] = serde_json::json!(2);
    save["later"] = serde_json::json!(1);
    save["world"]["seed"] = serde_json::json!("changed");
    // The version is read first: nothing else of the file is read, so its unknown key is not
    // what is reported, and its world is not looked at.
    let e = session
        .run("sim.load", &serde_json::json!({"save": save}))
        .unwrap_err()
        .to_string();
    assert_refused_newer(&e, "gamecraft_save", "a save", 2, 1);
    assert!(!e.contains("later") && !e.contains("unknown field"), "{e}");
    assert!(!e.contains("seed"), "{e}");
    // A value that is not a version: the framework's sentence too.
    let mut save = session.run("sim.save", &serde_json::json!({})).unwrap();
    save["gamecraft_save"] = serde_json::json!("soon");
    let e = session
        .run("sim.load", &serde_json::json!({"save": save}))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains(
            "gamecraft_save (the format version of a save) is \"soon\"; it must be a whole \
             number, 1 to 1, and this engine reads version 1 only"
        ),
        "{e}"
    );
    // Both leave the session as it was.
    assert!(
        session
            .run("sim.step", &serde_json::json!({"ticks": 1}))
            .is_ok()
    );
    assert_eq!(session.live().unwrap().tick(), 1);
}
