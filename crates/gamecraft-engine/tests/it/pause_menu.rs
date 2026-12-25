//! The pause menu, on the engine's side (`docs/design/ui.md`): `ui.open` with
//! `screen: "pause"`, `ui.state` and `ui.close`. It lists the profiles `hud.list` allows, the
//! inventory screen and it are one screen at a time, the world does not change while it is
//! open, and the simulation runs on: the session has no pause. Its operations (`ui.act`) are
//! a host's (`gamecraft-automation`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

#[test]
fn the_menu_lists_the_allowed_profiles_and_the_simulation_runs_on() {
    let mut s = common::playing();
    let before = run(&mut s, "sim.state", json!({"hash": true}));
    let state = run(&mut s, "ui.open", json!({"screen": "pause"}));
    assert_eq!(state["open"], json!(true));
    assert_eq!(state["screen"], json!("pause"));
    let list = run(&mut s, "hud.list", json!({}));
    let ids = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        ids(&state["profiles"]),
        list["allowed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(state["current"], list["current"]);
    assert_eq!(state["default"], list["default"]);
    for key in ["rebinding", "refusal"] {
        assert_eq!(state[key], Value::Null, "{key}");
    }
    assert_eq!(state["scroll"], json!(0));
    assert_eq!(state["quit"], json!(false));
    // The engine alone does not know the controls: a host lists them.
    assert_eq!(state["actions"], Value::Null);
    assert_eq!(
        run(&mut s, "ui.state", json!({})),
        state,
        "ui.state is what ui.open answered"
    );
    // Nothing of the world changed, and the simulation runs on.
    assert_eq!(run(&mut s, "sim.state", json!({"hash": true})), before);
    let tick = run(&mut s, "sim.state", json!({}))["tick"]
        .as_u64()
        .unwrap();
    run(&mut s, "sim.step", json!({"ticks": 10}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["tick"]
            .as_u64()
            .unwrap(),
        tick + 10
    );
    assert!(s.menu_open());
    // Escape: closed, and nothing closed by itself.
    assert_eq!(
        run(&mut s, "ui.close", json!({})),
        json!({"open": false, "was_open": true})
    );
    assert!(!s.menu_open());
    let closed = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        json!({
            "open": closed["open"],
            "screen": closed["screen"],
            "layout": closed["layout"],
            "closed": closed["closed"]
        }),
        json!({"open": false, "screen": null, "layout": false, "closed": null}),
        "{closed}"
    );
}

#[test]
fn the_inventory_screen_and_the_pause_menu_are_one_screen_at_a_time() {
    let mut s = common::with_inventory(true);
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Scout"}),
    );
    assert!(s.ui_open_for().is_some());
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    assert_eq!(s.ui_open_for(), None, "the inventory screen closed");
    assert_eq!(run(&mut s, "ui.state", json!({}))["screen"], json!("pause"));
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Scout"}),
    );
    assert!(!s.menu_open(), "the pause menu closed");
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["screen"],
        json!("inventory")
    );
}

#[test]
fn the_menu_remembers_the_rebind_and_its_scroll() {
    let mut s = common::example();
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    s.menu_arm(Some("fire".to_string()));
    assert_eq!(s.menu_rebinding(), Some("fire"));
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["rebinding"],
        json!("fire")
    );
    s.menu_arm(None);
    assert_eq!(s.menu_rebinding(), None);
    s.menu_refusal(Some("no".to_string()));
    assert_eq!(run(&mut s, "ui.state", json!({}))["refusal"], json!("no"));
    s.menu_scroll(5, 10);
    assert_eq!(run(&mut s, "ui.state", json!({}))["scroll"], json!(5));
    s.menu_scroll(-99, 10);
    assert_eq!(run(&mut s, "ui.state", json!({}))["scroll"], json!(0));
    s.menu_scroll(99, 10);
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["scroll"],
        json!(9),
        "the last row can be the first drawn, no further"
    );
    assert!(!s.take_quit(), "nobody asked to quit");
    // Nothing of this touches a closed menu.
    run(&mut s, "ui.close", json!({}));
    s.menu_arm(Some("fire".to_string()));
    s.menu_scroll(3, 10);
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    assert_eq!(s.menu_rebinding(), None, "a menu opens fresh");
    assert_eq!(run(&mut s, "ui.state", json!({}))["scroll"], json!(0));
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = common::example();
    common::refuse(
        &mut s,
        "ui.open",
        json!({"screen": "nope"}),
        &["screen", "inventory", "pause"],
    );
    common::refuse(
        &mut s,
        "ui.open",
        json!({"screen": "pause", "for": "Scout"}),
        &["for", "inventory"],
    );
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    let e = s
        .run("ui.act", &json!({"op": "resume"}))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("ui.act") && e.contains("host") && e.contains("input.bind"),
        "{e}"
    );
    assert!(s.menu_open(), "the menu stays open");
}

/// A game's own menus, as a pack gives them: a start screen that opens while `phase` is 0,
/// and a game-over screen that opens when `phase` is 2, shows the score and plays again.
/// Both make the game wait.
fn game_menus() -> gamecraft_project::menu::Catalog {
    use gamecraft_project::menu::{Catalog, Menu};
    use std::sync::Arc;
    let read = |v: Value| Arc::new(Menu::parse(&v.to_string(), "pack/menus/x.json").unwrap());
    let start = read(json!({
        "gamecraft_menu": 1, "id": "start", "pause": true,
        "opens": {"var": "phase", "op": "==", "value": 0},
        "screens": [{
            "title": "Stackfall",
            "columns": [{"items": [
                {"kind": "button", "id": "play", "text": "Play",
                 "act": {"op": "command", "command": "var.set",
                         "params": {"name": "phase", "value": 1}}}
            ]}],
            "foot": {"items": [
                {"kind": "button", "id": "quit", "text": "Quit", "act": {"op": "quit"}}
            ]}
        }]
    }));
    let over = read(json!({
        "gamecraft_menu": 1, "id": "gameover", "pause": true,
        "opens": {"var": "phase", "op": "==", "value": 2},
        "screens": [{"title": "Full", "columns": [{"items": [
            {"kind": "text", "id": "score",
             "text": {"key": "stackfall.over", "args": {"score": {"bind": "var.score"}}}},
            {"kind": "button", "id": "again", "text": "Play again", "act": {"op": "restart"}}
        ]}]}]
    }));
    let mut catalog = Catalog::engine();
    catalog.add_pack("stackfall", &[start, over]);
    catalog
}

/// The pack's one word, in English.
fn game_texts() -> std::collections::BTreeMap<String, gamecraft_project::locale::Table> {
    let mut en = gamecraft_project::locale::Table::new();
    en.insert(
        "stackfall.over".into(),
        "The stack is full. Score {score}".into(),
    );
    let mut tables = std::collections::BTreeMap::new();
    tables.insert("en".into(), en);
    tables
}

#[test]
fn a_game_s_menus_open_by_a_variable_make_the_game_wait_and_its_button_plays_again() {
    let mut s = common::example();
    s.set_menus(game_menus());
    s.set_locale_tables(&[game_texts()]);
    s.run("var.set", &json!({"name": "phase", "value": 0}))
        .unwrap();
    assert!(!s.menu_open());
    assert!(s.sync_menus(), "the start screen opens: phase is 0");
    assert_eq!(s.open_menu(), Some(("start", "main")));
    assert!(s.menu_pauses(), "the game waits behind it");
    assert!(!s.sync_menus(), "and stays open while the phase is 0");
    s.run("sim.start", &json!({})).unwrap();
    // Play: the button's command, as a host sends it; the start screen goes by itself.
    s.run("var.set", &json!({"name": "phase", "value": 1}))
        .unwrap();
    assert!(s.sync_menus(), "closed: phase is 1");
    assert!(!s.menu_open());
    assert!(!s.menu_pauses());
    // The game ends: a script's `var.set`, then the screen follows at once, with the score.
    s.run("var.set", &json!({"name": "score", "value": 1200}))
        .unwrap();
    s.run("var.set", &json!({"name": "phase", "value": 2}))
        .unwrap();
    assert!(s.sync_menus(), "the game-over screen opens");
    assert_eq!(s.open_menu(), Some(("gameover", "main")));
    assert!(s.menu_pauses());
    let state = s.run("ui.state", &json!({})).unwrap();
    assert_eq!(state["menu"], json!("gameover"));
    assert_eq!(state["pause"], json!(true));
    assert_eq!(state["restart"], json!(false));
    assert_eq!(state["columns"][0][0]["kind"], json!("text"));
    assert_eq!(
        state["columns"][0][0]["text"],
        json!("The stack is full. Score 1200")
    );
    assert_eq!(state["columns"][0][1]["act"], json!({"op": "restart"}));
    // Play again is asked, and taken once; the engine leaves the restart to its host.
    assert_eq!(s.take_restart(), None);
    s.menu_ask_restart(Vec::new());
    assert_eq!(
        s.run("ui.state", &json!({})).unwrap()["restart"],
        json!(true)
    );
    assert_eq!(s.take_restart(), Some(Vec::new()));
    assert_eq!(s.take_restart(), None, "asked once");
    // Played away from: the screen closes when its condition stops holding.
    s.run("var.set", &json!({"name": "phase", "value": 1}))
        .unwrap();
    assert!(s.sync_menus());
    assert!(!s.menu_open());
    assert!(!s.menu_pauses());
    // The engine's own pause menu neither waits nor follows a condition: opened by hand, it
    // stays until it is closed.
    s.run("ui.open", &json!({"screen": "pause"})).unwrap();
    assert!(!s.menu_pauses());
    assert!(!s.sync_menus());
    assert!(s.menu_open());
}
