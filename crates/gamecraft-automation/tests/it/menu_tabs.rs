//! Tabs, help and rows with their value, on the host's side (`docs/design/ui.md`, *Tabs*,
//! *What a row means*; 2026-12-23): `ui.act` with `tab` opens another tab and is no step of
//! `back`, which leaves the menu from any tab; `ui.state` says the tabs, the row a person is
//! on and its help; a style's `value_rows` gives a setting's row its name and its value; and
//! `menu.check` names a tab that is no screen and a help place the screen has not.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, err, host, host_in, ok};
use gamecraft_automation::Host;
use gamecraft_project::menu::{Catalog, Menu};
use serde_json::{Value, json};
use std::fs;
use std::sync::Arc;

fn act(h: &mut Host, params: Value) -> Value {
    ok(h, "ui.act", params)
}

fn state(h: &mut Host) -> Value {
    ok(h, "ui.state", json!({}))
}

/// The start menu's button opens the options: three tabs and a screen that is none.
fn options() -> Value {
    json!({"gamecraft_menu": 1, "id": "options", "tabs": ["look", "sound", "keys"],
    "style": {"value_rows": true},
    "screens": [
        {"id": "look", "title": "Options", "tab": "Look", "help": "foot", "columns": [{"items": [
            {"kind": "choice", "id": "size", "setting": "text_size", "heading": "Text size",
             "help": "How big the words are."},
            {"kind": "choice", "id": "motion", "setting": "reduce_motion", "text": "Less motion",
             "heading": "Comfort"},
            {"kind": "button", "id": "more", "text": "More",
             "act": {"op": "open", "menu": "options", "screen": "about"}}
        ]}]},
        {"id": "sound", "title": "Options", "tab": "Sound", "help": {"column": 1}, "columns": [
            {"items": [
                {"kind": "slider", "id": "loud", "bus": "music", "text": "Music",
                 "help": "The music alone."},
                {"kind": "button", "id": "to-keys", "text": "The keys",
                 "act": {"op": "open", "menu": "options", "screen": "keys"}}
            ]},
            {"items": []}
        ]},
        {"id": "keys", "title": "Keys", "columns": [{"items": [
            {"kind": "bindings", "id": "keys"}
        ]}]},
        {"id": "about", "title": "About", "columns": [{"items": [
            {"kind": "button", "id": "back", "text": "Back", "act": {"op": "back"}}
        ]}]}
    ]})
}

fn catalog(menu: &Value) -> Catalog {
    let mut catalog = Catalog::engine();
    catalog.add_pack(
        "pack",
        &[Arc::new(
            Menu::parse(&menu.to_string(), "pack/menus/options.json").unwrap(),
        )],
    );
    catalog
}

fn opened() -> Host {
    let mut h = host();
    h.session_mut().set_menus(catalog(&options()));
    ok(&mut h, "ui.open", json!({"menu": "start"}));
    act(&mut h, json!({"op": "open", "menu": "options"}));
    h
}

fn screen(h: &mut Host) -> (String, String) {
    let s = state(h);
    (
        s["menu"].as_str().unwrap_or("closed").to_string(),
        s["screen"].as_str().unwrap_or("closed").to_string(),
    )
}

fn at(menu: &str, screen: &str) -> (String, String) {
    (menu.to_string(), screen.to_string())
}

#[test]
fn a_tab_opens_by_its_name_or_the_way_and_the_state_marks_the_open_one() {
    let mut h = opened();
    assert_eq!(
        state(&mut h)["tabs"],
        json!([
            {"screen": "look", "text": "Look", "open": true},
            {"screen": "sound", "text": "Sound", "open": false},
            {"screen": "keys", "text": "Keys", "open": false}
        ]),
        "a tab's words are the screen's `tab`, else its title"
    );
    let answer = act(&mut h, json!({"op": "tab", "screen": "sound"}));
    assert_eq!(answer["tabs"][1]["open"], json!(true));
    assert_eq!(answer["sent"], json!([]), "a tab sends nothing");
    act(&mut h, json!({"op": "tab", "dir": "next"}));
    assert_eq!(screen(&mut h), at("options", "keys"));
    act(&mut h, json!({"op": "tab", "dir": "next"}));
    assert_eq!(screen(&mut h), at("options", "look"), "round at the end");
    act(&mut h, json!({"op": "tab", "dir": "prev"}));
    assert_eq!(screen(&mut h), at("options", "keys"));
    // What is no tab is said with the ones there are.
    let e = err(&mut h, "ui.act", json!({"op": "tab", "screen": "about"}));
    assert!(e.contains("look, sound, keys"), "{e}");
    let e = err(&mut h, "ui.act", json!({"op": "tab"}));
    assert!(e.contains("`screen`") && e.contains("`dir`"), "{e}");
    let e = err(&mut h, "ui.act", json!({"op": "tab", "dir": "up"}));
    assert!(e.contains("next or prev"), "{e}");
    // A screen that is no tab has none.
    act(&mut h, json!({"op": "tab", "screen": "look"}));
    act(&mut h, json!({"op": "activate", "element": "more"}));
    assert_eq!(state(&mut h)["tabs"], Value::Null);
    let e = err(&mut h, "ui.act", json!({"op": "tab", "dir": "next"}));
    assert!(e.contains("has no tabs"), "{e}");
}

#[test]
fn back_leaves_the_menu_from_any_tab_to_where_it_was_opened_from() {
    let mut h = opened();
    for _ in 0..7 {
        act(&mut h, json!({"op": "tab", "dir": "next"}));
    }
    act(&mut h, json!({"op": "back"}));
    assert_eq!(screen(&mut h), at("start", "start"));
    // A button that opens another tab by its name is a change of tab too.
    act(&mut h, json!({"op": "open", "menu": "options"}));
    act(&mut h, json!({"op": "tab", "screen": "sound"}));
    act(&mut h, json!({"op": "activate", "element": "to-keys"}));
    assert_eq!(screen(&mut h), at("options", "keys"));
    act(&mut h, json!({"op": "back"}));
    assert_eq!(screen(&mut h), at("start", "start"));
    // A screen that is no tab is a step: back to the tab it came from, then out.
    act(&mut h, json!({"op": "open", "menu": "options"}));
    act(&mut h, json!({"op": "activate", "element": "more"}));
    assert_eq!(screen(&mut h), at("options", "about"));
    act(&mut h, json!({"op": "back"}));
    assert_eq!(screen(&mut h), at("options", "look"));
    act(&mut h, json!({"op": "back"}));
    assert_eq!(screen(&mut h), at("start", "start"));
    // From that screen to another tab: the steps inside the menu are left with it.
    act(&mut h, json!({"op": "open", "menu": "options"}));
    act(&mut h, json!({"op": "activate", "element": "more"}));
    act(
        &mut h,
        json!({"op": "open", "menu": "options", "screen": "keys"}),
    );
    assert_eq!(screen(&mut h), at("options", "keys"));
    act(&mut h, json!({"op": "back"}));
    assert_eq!(screen(&mut h), at("start", "start"));
    // Opened by nothing, back closes it.
    ok(&mut h, "ui.close", json!({}));
    ok(&mut h, "ui.open", json!({"menu": "options"}));
    act(&mut h, json!({"op": "tab", "dir": "next"}));
    act(&mut h, json!({"op": "back"}));
    assert_eq!(state(&mut h)["open"], json!(false));
}

#[test]
fn the_help_is_of_the_row_last_selected_or_pointed_at() {
    let mut h = opened();
    assert_eq!(
        state(&mut h)["help"],
        json!({"place": "foot", "element": null, "title": "", "text": ""}),
        "the screen shows it over its foot, and nothing is on a row yet"
    );
    act(&mut h, json!({"op": "nav", "dir": "down"}));
    let help = json!({"place": "foot", "element": "size", "title": "Text size",
                      "text": "How big the words are."});
    let s = state(&mut h);
    assert_eq!(s["help"], help);
    assert_eq!(s["selected"]["element"], json!("size"));
    // A row without help says nothing; the pointer then takes it to its own row and back.
    act(&mut h, json!({"op": "nav", "dir": "down"}));
    assert_eq!(state(&mut h)["help"]["text"], json!(""));
    act(&mut h, json!({"op": "hover", "element": "size"}));
    assert_eq!(state(&mut h)["help"], help);
    act(&mut h, json!({"op": "hover"}));
    assert_eq!(
        state(&mut h)["help"]["text"],
        json!(""),
        "the selected row's"
    );
    // In a column it is the column's last line, under the name of the row.
    act(&mut h, json!({"op": "tab", "screen": "sound"}));
    let s = state(&mut h);
    assert_eq!(
        s["selected"]["element"],
        json!("loud"),
        "who moves by the keys stands on the first row of the tab"
    );
    let line = &s["columns"][1][0];
    assert_eq!(line["heading"], json!("Music"));
    assert_eq!(line["text"], json!("The music alone."));
    assert_eq!(line["rows"][0]["act"], Value::Null);
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "activate", "element": "none-such"}),
    );
    assert!(!e.contains("screen.help"), "it is no element to press: {e}");
}

#[test]
fn a_style_with_value_rows_names_a_setting_at_the_left_of_its_value() {
    let mut h = opened();
    let s = state(&mut h);
    let rows = &s["columns"][0];
    assert_eq!(rows[0]["name"], json!("Text size"), "its heading");
    assert_eq!(rows[0]["heading"], Value::Null, "which is no band then");
    assert_eq!(rows[0]["text"], json!("100 %"));
    assert_eq!(rows[1]["name"], json!("Less motion"), "its own words");
    assert_eq!(rows[1]["heading"], json!("Comfort"), "the band stays");
    act(&mut h, json!({"op": "tab", "screen": "sound"}));
    assert_eq!(state(&mut h)["columns"][0][0]["name"], json!("Music"));
    // Without the style nothing of it is there, and the choice's words are its band.
    let mut plain = options();
    plain.as_object_mut().unwrap().remove("style");
    plain["screens"][0]["columns"][0]["items"][1]
        .as_object_mut()
        .unwrap()
        .remove("heading");
    h.session_mut().set_menus(catalog(&plain));
    act(&mut h, json!({"op": "tab", "screen": "look"}));
    let s = state(&mut h);
    assert_eq!(s["columns"][0][0]["name"], Value::Null);
    assert_eq!(s["columns"][0][0]["heading"], json!("Text size"));
    assert_eq!(s["columns"][0][1]["heading"], json!("Less motion"));
}

#[test]
fn the_check_names_a_tab_that_is_no_screen_and_a_help_place_there_is_not() {
    let mut h = host();
    let mut menu = options();
    menu["tabs"] = json!(["look", "sond", "look"]);
    menu["screens"][1]["help"] = json!({"column": 5});
    menu["screens"][0].as_object_mut().unwrap().remove("help");
    let r = ok(&mut h, "menu.check", json!({"menu": menu}));
    let said = r["problems"].to_string();
    for part in [
        "tabs[1]: \\\"sond\\\" is not a screen of this menu",
        "sound",
        "tabs[2]: \\\"look\\\" is an earlier tab too",
        "screens[1].help.column: is 5, but the screen has 2 column(s)",
        "screens[0].columns[0].items[0].help: is shown nowhere",
        "screens[1].tab",
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }
    let r = ok(&mut h, "menu.check", json!({"menu": options()}));
    assert_eq!(r["problems"], json!([]));
    // What is no list of tabs or no place is a wrong field of the file.
    for (field, value, says) in [
        ("tabs", json!("look"), "tabs: must be true"),
        ("tabs", json!([3]), "tabs[0]: is 3"),
    ] {
        let mut menu = options();
        menu[field] = value;
        let r = ok(&mut h, "menu.check", json!({"menu": menu}));
        assert!(r["problems"].to_string().contains(says), "{r}");
    }
    let mut menu = options();
    menu["screens"][0]["help"] = json!("side");
    let r = ok(&mut h, "menu.check", json!({"menu": menu}));
    assert!(
        r["problems"].to_string().contains("screens[0].help: must"),
        "{r}"
    );
}

/// The keys of the tabs are rows of the controls list in a game that has tabs, and in no
/// other: a menu that uses none lists what it always did.
#[test]
fn the_keys_of_the_tabs_are_listed_only_where_there_are_tabs() {
    let ids = |h: &mut Host, menu: Value| -> Vec<String> {
        ok(h, "ui.open", menu);
        state(h)["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str().map(String::from))
            .collect()
    };
    let mut h = host();
    let without = ids(&mut h, json!({"menu": "pause"}));
    assert!(!without.iter().any(|id| id.starts_with("menu_tab")));
    h.session_mut().set_menus(catalog(&options()));
    let with = ids(&mut h, json!({"menu": "options", "screen": "keys"}));
    assert!(with.contains(&"menu_tab_next".to_string()));
    assert_eq!(with.len(), without.len() + 2);
    // They share a key with the game's actions, and nothing conflicts.
    let conflicts = ok(&mut h, "input.conflicts", json!({}));
    assert!(!conflicts.to_string().contains("menu_tab"), "{conflicts}");
}

/// Menu files handed over again while a menu is open: it stays on its screen when the new
/// file has it, goes to the first when not, and closes when the menu is gone.
#[test]
fn an_open_menu_follows_the_files_it_is_read_from() {
    let mut h = opened();
    act(&mut h, json!({"op": "tab", "screen": "sound"}));
    let mut menu = options();
    menu["screens"][1]["title"] = json!("Changed");
    h.session_mut().set_menus(catalog(&menu));
    assert_eq!(state(&mut h)["title"], json!("Changed"));
    assert_eq!(screen(&mut h), at("options", "sound"));
    menu["screens"].as_array_mut().unwrap().remove(1);
    h.session_mut().set_menus(catalog(&menu));
    assert_eq!(screen(&mut h), at("options", "look"));
    h.session_mut().set_menus(Catalog::engine());
    assert_eq!(state(&mut h)["open"], json!(false));
}

/// Writes a pack of one menu with its words, as a developer does by hand.
fn write_pack(dir: &TempDir, menu: &str, title: &str) {
    let write = |name: &str, text: &str| {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "game/pack.json",
        r#"{"gamecraft_pack": 1, "id": "game", "name": "Game", "worlds": ["main"]}"#,
    );
    write(
        "game/worlds/main/world.json",
        r#"{"gamecraft_world": 1, "name": "Main"}"#,
    );
    write("game/menus/work.json", menu);
    write(
        "game/lang/en.json",
        &json!({"gamecraft_lang": 1, "lang": "en", "messages": {"game.title": title}}).to_string(),
    );
}

const WORK: &str = r#"{"gamecraft_menu": 1, "id": "work", "screens": [
    {"id": "main", "title": {"key": "game.title"}, "columns": [{"items": [
        {"kind": "button", "id": "go", "text": "Go", "act": {"op": "resume"}}]}]}]}"#;

/// The menu files of the open project read again while the game runs: a change is there at
/// once, a file that is broken leaves the last good one and says why in the menu, and a file
/// put right says nothing more.
#[test]
fn menu_files_are_read_again_and_a_broken_one_leaves_the_last_good_one() {
    let dir = TempDir::new("menu-files");
    write_pack(&dir, WORK, "Work");
    let mut h = host_in(&dir);
    let r = ok(&mut h, "menu.reload", json!({}));
    assert_eq!(
        r["menus"],
        json!([]),
        "without a pack there is nothing to read"
    );
    ok(&mut h, "project.open", json!({"path": "game"}));
    ok(&mut h, "ui.open", json!({"menu": "work"}));
    assert_eq!(state(&mut h)["title"], json!("Work"));
    assert!(!h.poll_menu_files(), "nothing changed");
    // A button's words and the title's.
    write_pack(&dir, &WORK.replace("\"Go\"", "\"Go on\""), "The work");
    assert!(h.poll_menu_files());
    assert!(!h.poll_menu_files(), "read once");
    let s = state(&mut h);
    assert_eq!(s["columns"][0][0]["text"], json!("Go on"));
    assert_eq!(s["title"], json!("The work"));
    assert_eq!(s["file_problem"], Value::Null);
    // A field that is none, then text that is no JSON: the last good one stays, and says so.
    for broken in [WORK.replace("\"columns\"", "\"colums\""), "{".to_string()] {
        write_pack(&dir, &broken, "The work");
        let r = ok(&mut h, "menu.reload", json!({}));
        assert_eq!(r["unread"].as_array().unwrap().len(), 1, "{r}");
        let s = state(&mut h);
        assert_eq!(s["columns"][0][0]["text"], json!("Go on"));
        let why = s["file_problem"].as_str().unwrap();
        assert!(
            why.contains("menus/work.json") && why.contains("the last one that could be read"),
            "{why}"
        );
        let checked = ok(&mut h, "menu.check", json!({"id": "work"}));
        assert_eq!(
            checked["ok"],
            json!(false),
            "the file on disk is what is asked"
        );
    }
    // So do the words of a language file that is broken.
    write_pack(&dir, WORK, "Work");
    fs::write(dir.join("game/lang/en.json"), "[").unwrap();
    ok(&mut h, "menu.reload", json!({}));
    let s = state(&mut h);
    assert_eq!(s["title"], json!("The work"));
    assert!(
        s["file_problem"].as_str().unwrap().contains("lang/en.json"),
        "{s}"
    );
    // Put right: nothing is said any more.
    write_pack(&dir, WORK, "Work again");
    let r = ok(&mut h, "menu.reload", json!({}));
    assert_eq!(r["unread"], json!([]));
    assert_eq!(r["menus"], json!(["work"]));
    let s = state(&mut h);
    assert_eq!(s["file_problem"], Value::Null);
    assert_eq!(s["title"], json!("Work again"));
    assert_eq!(s["columns"][0][0]["text"], json!("Go"));
    // Its file gone, the menu closes.
    fs::remove_file(dir.join("game/menus/work.json")).unwrap();
    assert!(h.poll_menu_files());
    assert_eq!(state(&mut h)["open"], json!(false));
}
