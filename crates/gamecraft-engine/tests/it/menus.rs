//! Menus as data, on the engine's side (`docs/design/ui.md`): `menu.list`, `menu.get` and
//! `menu.check`; `ui.open` with a menu's id at one of its screens; `back` returns to the
//! menu a menu replaced (the stack is the session's, for `ui.act` is a host's); every row of
//! the view carries the `ui.act` a click sends; the actions are named by their key.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_engine::Session;
use gamecraft_engine::controls::ActionMap;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_engine_s_menus_are_listed_and_given_as_their_files_write_them() {
    let mut s = common::example();
    let list = run(&mut s, "menu.list", json!({}));
    let menus = list["menus"].as_array().unwrap();
    let ids: Vec<String> = menus
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, ["pause", "start", "settings"], "{list}");
    assert_eq!(menus[0]["pack"], Value::Null, "the engine's own");
    assert_eq!(menus[0]["screens"], json!(["pause"]));
    assert_eq!(menus[0]["title"], "Paused", "in the language in use");
    assert_eq!(
        run(&mut s, "menu.list", json!({"pack": "engine"})),
        list,
        "the engine's own by name"
    );
    assert_eq!(
        run(&mut s, "menu.list", json!({"pack": "nope"}))["menus"],
        json!([]),
        "a pack without menus"
    );

    let get = run(&mut s, "menu.get", json!({"id": "settings"}));
    assert_eq!(get["id"], "settings");
    assert_eq!(get["pack"], Value::Null);
    let screen = &get["screens"][0];
    assert_eq!(screen["id"], "settings");
    assert_eq!(screen["title"], json!({"key": "menu.settings"}));
    assert_eq!(screen["columns"][0]["items"][0]["kind"], "choice");
    assert_eq!(screen["columns"][0]["items"][4]["kind"], "slider");
    assert_eq!(screen["foot"]["items"][0]["act"]["op"], "back");
    // What it gives reads back as the same menu (the pack is said beside the file).
    let mut file = get.clone();
    file["gamecraft_menu"] = json!(1);
    file.as_object_mut().unwrap().remove("pack");
    let file: gamecraft_project::menu::Menu =
        gamecraft_project::menu::Menu::parse(&file.to_string(), "menu.get").unwrap();
    assert_eq!(file.id, "settings");
    assert_eq!(file.screens[0].columns[0].items.len(), 8);
    assert_eq!(file.screens[0].foot.items[0].id, "back");

    common::refuse(
        &mut s,
        "menu.get",
        json!({"id": "nope"}),
        &["id", "pause", "settings"],
    );
    common::refuse(&mut s, "menu.get", json!({}), &["id"]);
}

#[test]
fn a_menu_opens_by_id_at_its_screen_with_the_act_of_every_row_in_the_state() {
    let mut s = common::example();
    let state = run(&mut s, "ui.open", json!({"menu": "start"}));
    assert_eq!(state["open"], json!(true));
    assert_eq!(state["menu"], "start");
    assert_eq!(state["screen"], "start", "the screen's own id");
    assert_eq!(state["screens"], json!(["start"]));
    assert_eq!(state["title"], "Start");
    let column = state["columns"][0].as_array().unwrap();
    assert_eq!(column[0]["id"], "play");
    assert_eq!(column[0]["kind"], "button");
    assert_eq!(column[0]["text"], "Play");
    assert_eq!(
        column[0]["act"],
        json!({"op": "resume"}),
        "what a click sends"
    );
    assert_eq!(column[1]["act"], json!({"op": "open", "menu": "settings"}));
    assert_eq!(state["foot"][0]["id"], "quit");
    assert_eq!(state["foot"][0]["act"], json!({"op": "quit"}));
    assert_eq!(state["foot_refusal"], json!(true));
    assert_eq!(s.open_menu(), Some(("start", "start")));
    assert_eq!(run(&mut s, "ui.state", json!({})), state);

    // At a screen by id, and its first when left out.
    let settings = run(
        &mut s,
        "ui.open",
        json!({"menu": "settings", "screen": "settings"}),
    );
    assert_eq!(settings["screen"], "settings");
    let again = run(&mut s, "ui.open", json!({"screen": "settings"}));
    assert_eq!(
        again["screen"], "settings",
        "`screen` alone is a menu's id too"
    );
    assert_eq!(again["menu"], "settings");
    // The old door of the pause menu is as it was.
    let pause = run(&mut s, "ui.open", json!({"screen": "pause"}));
    assert_eq!(pause["menu"], "pause");
    assert_eq!(pause["screen"], "pause");
    assert_eq!(pause["columns"][0][0]["id"], "resume");
    assert_eq!(pause["columns"][0][0]["act"], json!({"op": "resume"}));
    assert_eq!(pause["actions"], Value::Null, "the controls are a host's");
    assert!(pause["mixer"].as_array().is_some_and(|m| m.len() == 4));
    assert_eq!(
        run(&mut s, "ui.close", json!({})),
        json!({"open": false, "was_open": true})
    );
    let closed = run(&mut s, "ui.state", json!({}));
    assert_eq!(closed["menu"], Value::Null);

    common::refuse(
        &mut s,
        "ui.open",
        json!({"menu": "nope"}),
        &["menu", "pause", "settings", "start"],
    );
    common::refuse(
        &mut s,
        "ui.open",
        json!({"menu": "pause", "screen": "nope"}),
        &["screen", "pause"],
    );
    common::refuse(&mut s, "ui.open", json!({}), &["screen", "menu"]);
    common::refuse(
        &mut s,
        "ui.open",
        json!({"screen": "nope"}),
        &["screen", "inventory", "pause"],
    );
    common::refuse(
        &mut s,
        "ui.open",
        json!({"menu": "settings", "for": "Scout"}),
        &["for", "inventory"],
    );
}

#[test]
fn back_returns_to_the_menu_a_menu_replaced_and_closes_the_first_one() {
    let mut s = common::example();
    run(&mut s, "ui.open", json!({"menu": "start"}));
    run(&mut s, "ui.open", json!({"menu": "settings"}));
    assert_eq!(s.open_menu(), Some(("settings", "settings")));
    s.menu_back();
    assert_eq!(
        s.open_menu(),
        Some(("start", "start")),
        "where it came from"
    );
    s.menu_back();
    assert_eq!(s.open_menu(), None, "the first menu closes");
    // Opening the same screen again is not a step back.
    run(&mut s, "ui.open", json!({"menu": "settings"}));
    run(&mut s, "ui.open", json!({"menu": "settings"}));
    s.menu_back();
    assert_eq!(s.open_menu(), None);
    // Closing forgets the stack; so does the inventory screen.
    run(&mut s, "ui.open", json!({"menu": "start"}));
    run(&mut s, "ui.open", json!({"menu": "settings"}));
    run(&mut s, "ui.close", json!({}));
    run(&mut s, "ui.open", json!({"menu": "settings"}));
    s.menu_back();
    assert_eq!(s.open_menu(), None);
    // A world whose character has a container: its inventory screen replaces the menu.
    let mut s = common::with_inventory(false);
    run(&mut s, "ui.open", json!({"menu": "start"}));
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Scout"}),
    );
    assert!(!s.menu_open(), "the inventory screen replaced it");
    run(&mut s, "ui.open", json!({"menu": "settings"}));
    s.menu_back();
    assert_eq!(s.open_menu(), None, "and cleared the stack");
}

#[test]
fn menu_check_names_what_is_wrong_with_a_menu_of_the_project_or_one_as_json() {
    let mut s = common::example();
    for id in ["pause", "settings", "start"] {
        let ok = run(&mut s, "menu.check", json!({"id": id}));
        assert_eq!(ok["ok"], json!(true), "{id}: {ok}");
        assert_eq!(ok["problems"], json!([]), "{id}");
        assert_eq!(ok["id"], id);
    }
    let inline = |act: Value, title: &str| {
        json!({"menu": {
            "gamecraft_menu": 1, "id": "x", "screens": [{
                "title": {"key": title},
                "columns": [{"items": [{"kind": "button", "id": "go", "text": "Go", "act": act}]}],
                "foot": {"refusal": false, "items": []}
            }]
        }})
    };
    // A button opening a menu the project lacks.
    let bad = run(
        &mut s,
        "menu.check",
        inline(json!({"op": "open", "menu": "nope"}), "menu.paused"),
    );
    assert_eq!(bad["ok"], json!(false), "{bad}");
    assert_eq!(bad["id"], "x");
    let problems = strings(&bad["problems"]);
    assert!(
        problems
            .iter()
            .any(|p| p.contains("act.menu") && p.contains("nope") && p.contains("settings")),
        "{problems:?}"
    );
    // A button opening a screen the menu it names lacks.
    let bad = run(
        &mut s,
        "menu.check",
        inline(
            json!({"op": "open", "menu": "pause", "screen": "nope"}),
            "menu.paused",
        ),
    );
    assert!(
        strings(&bad["problems"])
            .iter()
            .any(|p| p.contains("act.screen"))
    );
    // A command the engine does not have.
    let bad = run(
        &mut s,
        "menu.check",
        inline(
            json!({"op": "command", "command": "nope.nothing"}),
            "menu.paused",
        ),
    );
    let problems = strings(&bad["problems"]);
    assert!(
        problems
            .iter()
            .any(|p| p.contains("nope.nothing") && p.contains("act.command")),
        "{problems:?}"
    );
    // A key in no language.
    let bad = run(
        &mut s,
        "menu.check",
        inline(json!({"op": "resume"}), "no.such.key"),
    );
    let problems = strings(&bad["problems"]);
    assert!(
        problems
            .iter()
            .any(|p| p.contains("no.such.key") && p.contains("no language")),
        "{problems:?}"
    );
    // A menu that does not read.
    let bad = run(&mut s, "menu.check", json!({"menu": {"id": "x"}}));
    assert_eq!(bad["ok"], json!(false));
    assert!(strings(&bad["problems"])[0].contains("`menu`"), "{bad}");

    common::refuse(&mut s, "menu.check", json!({}), &["id", "menu"]);
    common::refuse(
        &mut s,
        "menu.check",
        json!({"id": "pause", "menu": {}}),
        &["alternatives"],
    );
    common::refuse(
        &mut s,
        "menu.check",
        json!({"id": "nope"}),
        &["id", "pause"],
    );
}

#[test]
fn the_actions_are_named_by_their_key_in_the_language_in_use() {
    let mut s = common::example();
    let rows = s.menu_rows(&ActionMap::defaults());
    let jump = rows.iter().find(|r| r.id == "jump").unwrap();
    assert_eq!(jump.label, "Jump");
    assert_eq!(jump.label_key.as_deref(), Some("action.jump"));
    assert!(
        rows.iter().all(|r| r.label_key.is_some()),
        "the engine's own"
    );
    run(
        &mut s,
        "ui.setting",
        json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
    );
    let rows = s.menu_rows(&ActionMap::defaults());
    let jump = rows.iter().find(|r| r.id == "jump").unwrap();
    assert_eq!(jump.label, "Springen", "the key's word in Dutch");
    // Every engine action has its word in both languages: `locale.check` is clean.
    let check = run(&mut s, "locale.check", json!({}));
    assert_eq!(check["ok"], json!(true), "{check}");
}

#[test]
fn the_quick_save_actions_have_their_words_in_both_languages() {
    // The two actions the quick save added are keyed like every engine action: a Dutch
    // menu says their Dutch words, not the English label of the controls.
    let mut s = common::example();
    let row = |s: &Session, id: &str| {
        s.menu_rows(&ActionMap::defaults())
            .into_iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("no action {id}"))
    };
    let save = row(&s, "quick_save");
    assert_eq!(save.label_key.as_deref(), Some("action.quick_save"));
    assert!(save.label.starts_with("Quick save: "), "{}", save.label);
    let load = row(&s, "quick_load");
    assert_eq!(load.label_key.as_deref(), Some("action.quick_load"));
    assert!(load.label.starts_with("Quick load: "), "{}", load.label);
    run(
        &mut s,
        "ui.setting",
        json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
    );
    let save = row(&s, "quick_save");
    assert!(save.label.starts_with("Snel opslaan: "), "{}", save.label);
    let load = row(&s, "quick_load");
    assert!(load.label.starts_with("Snel laden: "), "{}", load.label);
    // Both words are in both language files: nothing is missing, nothing is unused.
    let check = run(&mut s, "locale.check", json!({}));
    assert_eq!(check["ok"], json!(true), "{check}");
}

#[test]
fn every_row_of_the_settings_carries_the_act_a_click_sends() {
    let mut s = common::example();
    let state = run(&mut s, "ui.open", json!({"menu": "settings"}));
    let column = state["columns"][0].as_array().unwrap();
    let text_size = &column[0];
    assert_eq!(text_size["kind"], "choice");
    assert_eq!(text_size["setting"], "text_size");
    assert_eq!(text_size["heading"], "Text size");
    assert_eq!(text_size["act"]["op"], "text_size");
    assert_eq!(
        text_size["act"]["ui_scale"],
        json!(1.25),
        "the next size after 1"
    );
    assert_eq!(column[1]["act"]["op"], "palette");
    assert_eq!(
        column[1]["act"]["palette"], "deuteranopia",
        "the next palette"
    );
    assert_eq!(column[2]["act"], json!({"op": "reduce_motion", "on": true}));
    let languages = &column[3];
    assert_eq!(languages["setting"], "language");
    assert!(languages["rows"].as_array().is_some_and(|r| r.len() >= 2));
    assert_eq!(languages["rows"][0]["id"], "system");
    assert_eq!(languages["rows"][0]["act"]["op"], "language");
    assert_eq!(
        languages["rows"][0]["act"]["lang"],
        Value::Null,
        "the system's"
    );
    assert_eq!(column[4]["kind"], "slider");
    assert_eq!(column[4]["bus"], "master");
    assert_eq!(column[4]["value"], json!(1.0));
    assert_eq!(
        column[4]["act"],
        json!({"op": "volume", "bus": "master", "volume": 1.0})
    );
    assert_eq!(state["foot"][0]["act"], json!({"op": "back"}));
}

#[test]
fn the_controls_rows_leave_out_the_look_the_world_camera_does_not_take() {
    // A game's controls list is what the game uses (`design/decisions.md`, 2026-12-05), and
    // since 2026-12-06 the camera says whether the look is used (`design/camera.md`, *Look*):
    // a game no longer unbinds `look_x`, `look_y` and `free_look` to keep its view still.
    let ids = |s: &Session| {
        s.menu_rows(&ActionMap::defaults())
            .into_iter()
            .map(|row| row.id)
            .collect::<Vec<String>>()
    };
    let mut s = common::example();
    let all = ids(&s);
    for id in ["look_x", "look_y", "free_look"] {
        assert!(
            all.iter().any(|row| row == id),
            "no camera block: {id} is listed"
        );
    }
    // A camera the world places takes no look: the three are not the game's.
    for block in [
        json!({"mode": "fixed"}),
        json!({"mode": "follow", "target": "Scout"}),
        json!({"mode": "top_down", "target": "Scout"}),
        json!({"mode": "third_person", "look": "none"}),
    ] {
        run(&mut s, "camera.set", block.clone());
        let rows = ids(&s);
        for id in ["look_x", "look_y", "free_look"] {
            assert!(!rows.iter().any(|row| row == id), "{block}: {id} is listed");
        }
        assert_eq!(
            rows.len(),
            all.len() - 3,
            "{block}: nothing else is left out"
        );
    }
    // Only the heading is taken: the horizontal look and the free look are the game's.
    run(
        &mut s,
        "camera.set",
        json!({"mode": "follow", "target": "Scout", "turn_with_entity": true, "look": "yaw"}),
    );
    let rows = ids(&s);
    assert!(rows.iter().any(|row| row == "look_x"));
    assert!(rows.iter().any(|row| row == "free_look"));
    assert!(!rows.iter().any(|row| row == "look_y"));
    assert_eq!(rows.len(), all.len() - 1);
    // Opted in, or the block gone: every row again.
    run(
        &mut s,
        "camera.set",
        json!({"mode": "fixed", "look": "free"}),
    );
    assert_eq!(ids(&s), all);
    run(&mut s, "camera.clear", json!({}));
    assert_eq!(ids(&s), all);
}
