//! Menus as files of a pack: a pack's menu of the engine's id replaces the engine's, the
//! keys of the menus count for the language check, and a bad menu file refuses the project
//! naming the file and the field.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{pack, packs};
use gamecraft_project::Project;
use serde_json::json;

const MANIFEST: (&str, &str) = (
    "pack.json",
    r#"{"gamecraft_pack": 1, "id": "p", "worlds": ["w"]}"#,
);

/// A small menu: one screen, one column with a Resume button whose words are its pack's own.
fn small_menu(id: &str) -> String {
    json!({
        "gamecraft_menu": 1,
        "id": id,
        "screens": [{
            "id": "main",
            "title": "Paused",
            "columns": [{"items": [
                {"kind": "button", "id": "resume", "text": {"key": "pack.resume"}, "act": {"op": "resume"}}
            ]}],
            "foot": {"refusal": false, "items": []}
        }]
    })
    .to_string()
}

/// Loads `files` as the single pack `p` and returns the error.
fn refused(files: &[(&str, &str)]) -> String {
    let all = packs(vec![("p", pack("packs/p", files))]);
    Project::load("p", &all, None)
        .map(|_| ())
        .expect_err(&format!("should be refused: {files:?}"))
        .to_string()
}

#[test]
fn every_project_has_the_engine_s_menus_and_a_pack_s_menu_of_the_same_id_replaces_one() {
    let (project, _) = Project::load(
        "p",
        &packs(vec![(
            "p",
            pack(
                "packs/p",
                &[
                    MANIFEST,
                    ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
                    ("menus/pause.json", &small_menu("pause")),
                    ("menus/credits.json", &small_menu("credits")),
                ],
            ),
        )]),
        None,
    )
    .unwrap();
    let catalog = project.menu_catalog();
    let ids = catalog.ids();
    // The engine's first, in their order, then the pack's own by id: layering by id, in place.
    assert_eq!(
        ids,
        vec!["pause", "start", "settings", "credits"],
        "{ids:?}"
    );
    assert_eq!(
        catalog.get("pause").unwrap().pack.as_deref(),
        Some("p"),
        "the pack's replaced the engine's"
    );
    assert_eq!(
        catalog
            .get("pause")
            .unwrap()
            .menu
            .screen(None)
            .unwrap()
            .columns[0]
            .items
            .len(),
        1
    );
    assert_eq!(
        catalog.get("settings").unwrap().pack,
        None,
        "the engine's own stay"
    );
    assert_eq!(
        catalog.get("credits").unwrap().file(),
        "p/menus/credits.json"
    );
    assert!(
        project.locale_used_keys().contains("pack.resume"),
        "the menus' keys count for the language check"
    );
    assert!(catalog.check_links().is_ok());
    assert!(catalog.check_commands(&|_| true).is_ok());
}

#[test]
fn a_menu_file_is_named_after_its_menu_and_a_bad_field_is_refused_naming_file_and_path() {
    let e = refused(&[
        MANIFEST,
        ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
        ("menus/pause.json", &small_menu("other")),
    ]);
    assert!(
        e.contains("packs/p/menus/pause.json") && e.contains("`other`") && e.contains("named"),
        "{e}"
    );
    let bad = json!({
        "gamecraft_menu": 1,
        "id": "pause",
        "screens": [{"title": "t", "columns": [{"items": [
            {"kind": "choice", "setting": "mood"}
        ]}]}]
    });
    let e = refused(&[
        MANIFEST,
        ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
        ("menus/pause.json", &bad.to_string()),
    ]);
    assert!(
        e.contains("packs/p/menus/pause.json")
            && e.contains("screens[0].columns[0].items[0].setting")
            && e.contains("mood"),
        "{e}"
    );
    let e = refused(&[
        MANIFEST,
        ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
        ("menus/Bad Name.json", &small_menu("pause")),
    ]);
    assert!(
        e.contains("packs/p/menus/Bad Name.json") && e.contains("named after its menu's id"),
        "{e}"
    );
    let e = refused(&[
        MANIFEST,
        ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
        ("menus/pause.json", &small_menu("pause")),
        ("menus/start.json", &small_menu("pause")),
    ]);
    assert!(
        e.contains("packs/p/menus/start.json") && e.contains("`pause`"),
        "two files, one menu: {e}"
    );
}

#[test]
fn a_button_that_opens_a_menu_the_project_lacks_refuses_the_project_naming_the_menu_s_file() {
    let mut menu: serde_json::Value = serde_json::from_str(&small_menu("x")).unwrap();
    menu["screens"][0]["columns"][0]["items"][0]["act"] = json!({"op": "open", "menu": "nope"});
    let e = refused(&[
        MANIFEST,
        ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
        ("menus/x.json", &menu.to_string()),
    ]);
    assert!(
        e.contains("p/menus/x.json")
            && e.contains("screens[0].columns[0].items[0].act.menu")
            && e.contains("nope")
            && e.contains("settings"),
        "{e}"
    );
    // The same button opening a screen the menu has is fine.
    menu["screens"][0]["columns"][0]["items"][0]["act"] = json!({"op": "open", "menu": "settings"});
    let (project, _) = Project::load(
        "p",
        &packs(vec![(
            "p",
            pack(
                "packs/p",
                &[
                    MANIFEST,
                    ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
                    ("menus/x.json", &menu.to_string()),
                ],
            ),
        )]),
        None,
    )
    .unwrap();
    assert!(project.menu_catalog().get("x").is_some());
}
