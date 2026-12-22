//! Menus as files of a pack: a pack's menu of the engine's id replaces the engine's, the
//! keys of the menus count for the language check, and a bad menu file never refuses the project:
//! the menu before it stays, and a problem names the file, the field and the nearest value.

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
use gamecraft_project::menu::Catalog;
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

const WORLD: (&str, &str) = ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#);

/// The menus of a project whose single pack `p` has the menu files `menus`: it loads,
/// whatever they hold.
fn opened(menus: &[(&str, &str)]) -> Catalog {
    let files: Vec<(&str, &str)> = [MANIFEST, WORLD]
        .into_iter()
        .chain(menus.iter().copied())
        .collect();
    let all = packs(vec![("p", pack("packs/p", &files))]);
    match Project::load("p", &all, None) {
        Ok((project, _)) => project.menu_catalog(),
        Err(e) => panic!("a menu file never refuses the project: {e}"),
    }
}

/// The catalog's one problem.
fn problem(catalog: &Catalog) -> &str {
    assert_eq!(catalog.problems.len(), 1, "{:?}", catalog.problems);
    &catalog.problems[0]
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
    assert_eq!(catalog.problems, Vec::<String>::new());
}

/// Every way a menu file can be broken: the project loads, the engine's menu of that id is the
/// one shown, and one sentence names the file, the field and the nearest valid value
/// (2026-12-22, `docs/design/ui.md`, *A broken menu file*).
#[test]
fn a_broken_menu_file_falls_back_to_the_engine_s_menu_and_says_the_file_the_field_and_the_nearest()
{
    let button = |more: serde_json::Value| {
        let mut item = json!({"kind": "button", "id": "a", "text": "A", "act": {"op": "resume"}});
        for (key, value) in more.as_object().unwrap() {
            item[key] = value.clone();
        }
        json!({"gamecraft_menu": 1, "id": "pause", "screens": [
            {"title": "t", "columns": [{"items": [item]}]}
        ]})
        .to_string()
    };
    let screen = |more: serde_json::Value| {
        let mut menu: serde_json::Value = serde_json::from_str(&button(json!({}))).unwrap();
        for (key, value) in more.as_object().unwrap() {
            menu["screens"][0][key] = value.clone();
        }
        menu.to_string()
    };
    let item = "screens[0].columns[0].items[0]";
    let cases: Vec<(&str, String, Vec<String>)> = vec![
        ("not JSON", "{".into(), vec!["not valid JSON".into()]),
        ("no object", "[]".into(), vec!["a menu is an object".into()]),
        (
            "another id",
            small_menu("other"),
            vec!["`other`".into(), "named".into()],
        ),
        (
            "a misspelt setting",
            screen(json!({"columns": [{"items": [{"kind": "choice", "setting": "pallete"}]}]})),
            vec![
                format!("{item}.setting"),
                "the closest is \"palette\"".into(),
            ],
        ),
        (
            "a misspelt field of an item",
            button(json!({"confrim": {"text": "Sure?"}})),
            vec![
                format!("{item}.confrim"),
                "the closest is \"confirm\"".into(),
            ],
        ),
        (
            "a misspelt field of a screen",
            screen(json!({"colums": []})),
            vec![
                "screens[0].colums".into(),
                "the closest is \"columns\"".into(),
            ],
        ),
        (
            "a misspelt operation",
            button(json!({"act": {"op": "resum"}})),
            vec![format!("{item}.act"), "the closest is \"resume\"".into()],
        ),
        (
            "a misspelt kind",
            button(json!({"kind": "buton"})),
            vec![format!("{item}.kind"), "the closest is \"button\"".into()],
        ),
        (
            "too long",
            format!("{}{}", button(json!({})), " ".repeat(70_000)),
            vec!["bytes; a menu is at most".into()],
        ),
    ];
    for (what, text, needles) in cases {
        let catalog = opened(&[("menus/pause.json", &text)]);
        let pause = catalog.get("pause").unwrap();
        assert_eq!(pause.pack, None, "{what}: the engine's pause menu stands");
        assert_eq!(Some(pause), Catalog::engine().get("pause"), "{what}");
        let said = problem(&catalog);
        assert!(said.contains("packs/p/menus/pause.json"), "{what}: {said}");
        assert!(
            said.contains("the engine's pause menu is shown instead"),
            "{what}: {said}"
        );
        for needle in needles {
            assert!(said.contains(&needle), "{what}: {needle} in {said}");
        }
    }
    // A file whose name is no id, and one of an id nothing else gives: left out, and said.
    let catalog = opened(&[("menus/Bad Name.json", &small_menu("pause"))]);
    let said = problem(&catalog);
    assert!(
        said.contains("packs/p/menus/Bad Name.json") && said.contains("named after its menu's id"),
        "{said}"
    );
    let catalog = opened(&[("menus/credits.json", "{")]);
    assert!(catalog.get("credits").is_none());
    let said = problem(&catalog);
    assert!(
        said.contains("packs/p/menus/credits.json") && said.contains("left out"),
        "{said}"
    );
    // The good menus of the same pack are not touched by a broken one.
    let catalog = opened(&[
        ("menus/pause.json", "{"),
        ("menus/start.json", &small_menu("start")),
    ]);
    assert_eq!(catalog.get("start").unwrap().pack.as_deref(), Some("p"));
    assert_eq!(catalog.get("pause").unwrap().pack, None);
}

/// A mod's broken menu leaves the game's own in place, and an export carries the game's text.
#[test]
fn a_mod_s_broken_menu_leaves_the_game_s_menu_in_place() {
    let game = small_menu("pause");
    let all = packs(vec![
        (
            "game",
            pack(
                "packs/game",
                &[
                    (
                        "pack.json",
                        r#"{"gamecraft_pack": 1, "id": "game", "worlds": ["w"]}"#,
                    ),
                    WORLD,
                    ("menus/pause.json", &game),
                ],
            ),
        ),
        (
            "mod",
            pack(
                "packs/mod",
                &[
                    (
                        "pack.json",
                        r#"{"gamecraft_pack": 1, "id": "mod", "depends": [{"id": "game"}]}"#,
                    ),
                    ("menus/pause.json", "{"),
                ],
            ),
        ),
    ]);
    let (project, _) = Project::load("mod", &all, Some("w")).unwrap();
    let catalog = project.menu_catalog();
    assert_eq!(catalog.get("pause").unwrap().pack.as_deref(), Some("game"));
    let said = problem(&catalog);
    assert!(
        said.contains("packs/mod/menus/pause.json")
            && said.contains("the pause menu of `game` is shown instead"),
        "{said}"
    );
    assert_eq!(
        project.interface_files().menus.get("menus/pause.json"),
        Some(&game)
    );
}

/// A button that opens a menu there is not: the menu is shown with its other rows, and the
/// problem names the button and the nearest menu.
#[test]
fn a_button_that_opens_a_menu_the_project_lacks_is_a_problem_and_the_menu_stays() {
    let mut menu: serde_json::Value = serde_json::from_str(&small_menu("x")).unwrap();
    menu["screens"][0]["columns"][0]["items"][0]["act"] = json!({"op": "open", "menu": "setings"});
    let catalog = opened(&[("menus/x.json", &menu.to_string())]);
    assert!(catalog.get("x").is_some(), "the menu stays");
    let said = problem(&catalog);
    assert!(
        said.contains("p/menus/x.json")
            && said.contains("screens[0].columns[0].items[0].act.menu")
            && said.contains("setings")
            && said.contains("the closest is \"settings\""),
        "{said}"
    );
    // The same button opening a menu there is.
    menu["screens"][0]["columns"][0]["items"][0]["act"] = json!({"op": "open", "menu": "settings"});
    let catalog = opened(&[("menus/x.json", &menu.to_string())]);
    assert!(catalog.get("x").is_some());
    assert!(catalog.problems.is_empty(), "{:?}", catalog.problems);
}
