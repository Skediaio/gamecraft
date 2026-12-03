//! The versions of a pack's files (`docs/design/formats.md`): a file without the key that
//! says its version is version 1, a file of a newer version is refused naming both versions
//! and the engine, a saved file carries the version, and an unknown key says it may come from
//! a newer engine.

// Test code: clippy.toml allows these inside `#[test]` functions only, not in the helpers of
// an integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{load_one, pack, packs};
use gamecraft_project::{Manifest, Project};
use gamecraft_world::ENGINE_VERSION;

/// This engine's version, as a refusal of a newer file names it.
const ENGINE: &str = env!("CARGO_PKG_VERSION");

const PACK: &str = r#"{"gamecraft_pack": 1, "id": "tiny", "worlds": ["w"]}"#;

/// The error of loading a project of one pack.
fn load_err(source: &gamecraft_project::PackSource) -> String {
    match Project::load("tiny", &packs(vec![("tiny", source.clone())]), None) {
        Ok(_) => panic!("accepted"),
        Err(e) => e.to_string(),
    }
}

/// What the refusal of a newer file says: the key, the version found, the version this engine
/// reads, this engine's version, and that a newer engine wrote the file.
fn assert_newer_refusal(e: &str, key: &str, found: &str) {
    assert!(e.contains(key), "{e}");
    assert!(e.contains(&format!("is {found}")), "{e}");
    assert!(e.contains("version 1 only"), "{e}");
    assert!(e.contains(ENGINE), "{e}");
    assert!(e.contains("newer engine"), "{e}");
}

#[test]
fn a_world_json_without_its_version_is_version_1_and_says_it_once_saved() {
    let source = pack(
        "tiny",
        &[
            ("pack.json", PACK),
            ("worlds/w/world.json", r#"{"seed": 4}"#),
            (
                "worlds/w/layers/main.json",
                r#"{"gamecraft_layer": 1, "entities": []}"#,
            ),
        ],
    );
    let (project, mut world) = load_one("tiny", &source);
    assert_eq!(world.seed, 4);
    assert_eq!(world.name, "w", "the world's name defaults to its folder");
    // An unchanged save leaves the file as it is: nothing is rewritten on read.
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
    // A change writes it, with the version this engine writes.
    world.seed = 5;
    let saving = project.plan_save(&world).unwrap();
    let text = &saving.plan.writes["worlds/w/world.json"];
    assert!(text.starts_with("{\n  \"gamecraft_world\": 1,\n"), "{text}");
    assert!(text.contains("\"seed\": 5"), "{text}");
    assert_eq!(
        ENGINE, ENGINE_VERSION,
        "the engine's version is the crate's"
    );
}

#[test]
fn a_pack_json_without_its_version_is_version_1_and_says_it_once_saved() {
    let manifest = Manifest::parse(r#"{"id": "tiny", "worlds": ["w"]}"#, "pack.json").unwrap();
    assert_eq!(manifest.gamecraft_pack, 1);
    let text = manifest.to_text().unwrap();
    assert!(text.starts_with("{\n  \"gamecraft_pack\": 1,\n"), "{text}");
    // Through a project too.
    let source = pack(
        "tiny",
        &[
            ("pack.json", r#"{"id": "tiny", "worlds": ["w"]}"#),
            ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
        ],
    );
    let (_, world) = load_one("tiny", &source);
    assert_eq!(world.name, "w");
    // Saved, the manifest is the text of the one that says its version, byte for byte.
    let with_version = Manifest::parse(PACK, "pack.json")
        .unwrap()
        .to_text()
        .unwrap();
    assert_eq!(text, with_version);
}

#[test]
fn a_file_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    // A pack.json: nothing else of the file is read, so its unknown key is not reported.
    let e = Manifest::parse(
        r#"{"gamecraft_pack": 2, "id": "tiny", "bogus": 1}"#,
        "pack.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("`pack.json`"), "{e}");
    assert_newer_refusal(&e, "gamecraft_pack", "2");
    assert!(!e.contains("bogus"), "{e}");
    for found in [3, 99] {
        let e = Manifest::parse(
            &format!(r#"{{"gamecraft_pack": {found}, "id": "tiny"}}"#),
            "pack.json",
        )
        .unwrap_err()
        .to_string();
        assert_newer_refusal(&e, "gamecraft_pack", &found.to_string());
    }
    for (found, needle) in [
        (r#""gamecraft_pack": "1""#, "is \"1\""),
        (r#""gamecraft_pack": 1.5"#, "is 1.5"),
        (r#""gamecraft_pack": null"#, "is null"),
        (r#""gamecraft_pack": -1"#, "is -1"),
        (r#""gamecraft_pack": 4294967296"#, "is 4294967296"),
    ] {
        let e = Manifest::parse(&format!("{{{found}, \"id\": \"tiny\"}}"), "pack.json")
            .unwrap_err()
            .to_string();
        assert!(e.contains("gamecraft_pack") && e.contains(needle), "{e}");
        assert!(
            e.contains("version 1 only") && !e.contains("newer engine"),
            "{e}"
        );
    }
    // Below the first version there is nothing to bring up.
    let e = Manifest::parse(r#"{"gamecraft_pack": 0, "id": "tiny"}"#, "pack.json")
        .unwrap_err()
        .to_string();
    assert!(e.contains("is 0") && e.contains("start at 1"), "{e}");
    assert!(e.contains("version 1 only"), "{e}");

    // A world.json and a pack.json through a project: the file is named.
    let source = pack(
        "tiny",
        &[
            ("pack.json", PACK),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 3, "bogus": 1}"#,
            ),
        ],
    );
    let e = load_err(&source);
    assert!(e.contains("`tiny/worlds/w/world.json`"), "{e}");
    assert_newer_refusal(&e, "gamecraft_world", "3");
    assert!(!e.contains("bogus"), "{e}");
    let source = pack(
        "tiny",
        &[(
            "pack.json",
            r#"{"gamecraft_pack": 2, "id": "tiny", "bogus": 1}"#,
        )],
    );
    let e = load_err(&source);
    assert!(e.contains("pack.json"), "{e}");
    assert_newer_refusal(&e, "gamecraft_pack", "2");
    assert!(!e.contains("bogus"), "{e}");
}

#[test]
fn an_unknown_key_says_it_may_come_from_a_newer_engine() {
    // Version 1 is a family of layouts that differ by optional keys (`decisions.md`): a key
    // this engine does not know is a misspelling, or was written by a newer engine.
    let source = pack(
        "tiny",
        &[
            ("pack.json", PACK),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "timers2": []}"#,
            ),
        ],
    );
    let e = load_err(&source);
    assert!(e.contains("unknown field `timers2`"), "{e}");
    assert!(e.contains("newer engine") && e.contains(ENGINE), "{e}");
    let e = Manifest::parse(
        r#"{"gamecraft_pack": 1, "id": "tiny", "bogus": 1}"#,
        "pack.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `bogus`"), "{e}");
    assert!(e.contains("newer engine"), "{e}");
    // A misspelt key of a world.json is refused like any other.
    let source = pack(
        "tiny",
        &[
            ("pack.json", PACK),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "timres": []}"#,
            ),
        ],
    );
    let e = load_err(&source);
    assert!(
        e.contains("unknown field `timres`") && e.contains(", timers"),
        "{e}"
    );
}
