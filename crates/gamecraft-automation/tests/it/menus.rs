//! Menus as data, on the host's side (`docs/design/ui.md`): `ui.act` with `open`, `command`
//! and `back` on the data menus; a rebinding through `ui.act` reaches `input.actions` and the
//! rows are named by key; `view.render` with any menu's id; a pack's menu replaces the
//! engine's, and a `command` button the host does not have refuses the project.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{err, host, host_in, host_with_pictures, ok};
use gamecraft_automation::Host;
use serde_json::{Value, json};
use std::fs;

fn act(h: &mut Host, params: Value) -> Value {
    ok(h, "ui.act", params)
}

fn state(h: &mut Host) -> Value {
    ok(h, "ui.state", json!({}))
}

/// A menu with one button sending `command`.
fn command_menu(id: &str, command: &str) -> gamecraft_project::menu::Catalog {
    let text = json!({"gamecraft_menu": 1, "id": id, "screens": [{
        "id": "main", "title": "Commands", "columns": [{"items": [
            {"kind": "button", "id": "go", "text": "Go",
             "act": {"op": "command", "command": command, "params": {"hud_profiles": ["builtin"]}}}
        ]}], "foot": {"refusal": true, "items": []}
    }]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "pack",
        &[std::sync::Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "pack/menus/x.json").unwrap(),
        )],
    );
    catalog
}

#[test]
fn a_button_opens_another_menu_and_back_returns_to_the_one_it_replaced() {
    let mut h = host();
    let shown = ok(&mut h, "ui.open", json!({"menu": "start"}));
    assert_eq!(shown["menu"], json!("start"));
    assert!(
        shown["actions"].as_array().is_some_and(|a| !a.is_empty()),
        "the host lists the controls from the start"
    );
    // What the Settings button sends.
    let answer = act(&mut h, json!({"op": "open", "menu": "settings"}));
    assert_eq!(
        answer["sent"],
        json!([]),
        "nothing is sent: the menu is the window's"
    );
    assert_eq!(answer["menu"], json!("settings"));
    assert_eq!(answer["screen"], json!("settings"));
    assert_eq!(
        answer["actions"].as_array().unwrap().len(),
        h.controls().listed().len()
    );
    assert_eq!(h.session().open_menu(), Some(("settings", "settings")));
    let e = err(&mut h, "ui.act", json!({"op": "open", "menu": "nope"}));
    assert!(
        e.contains("`menu`") && e.contains("nope") && e.contains("settings"),
        "{e}"
    );
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "open", "menu": "settings", "screen": "nope"}),
    );
    assert!(e.contains("`screen`") && e.contains("nope"), "{e}");
    assert_eq!(
        h.session().open_menu(),
        Some(("settings", "settings")),
        "unchanged"
    );
    // The memory is the menu's own: a scroll of the settings is not the start's.
    act(&mut h, json!({"op": "scroll", "by": 2}));
    assert_eq!(state(&mut h)["scroll"], json!(2));
    let answer = act(&mut h, json!({"op": "back"}));
    assert_eq!(answer["menu"], json!("start"), "where it came from");
    assert_eq!(answer["scroll"], json!(0));
    let closed = act(&mut h, json!({"op": "back"}));
    assert_eq!(closed["open"], json!(false));
    assert_eq!(h.session().open_menu(), None);
    // Opening the same menu again is no step back.
    ok(&mut h, "ui.open", json!({"menu": "settings"}));
    act(&mut h, json!({"op": "open", "menu": "settings"}));
    let closed = act(&mut h, json!({"op": "back"}));
    assert_eq!(closed["open"], json!(false));
}

#[test]
fn a_command_button_sends_its_command_as_an_agent_would_and_a_refusal_is_the_menu_s() {
    let mut h = host();
    h.session_mut().set_menus(command_menu("x", "view.set"));
    ok(&mut h, "ui.open", json!({"menu": "x"}));
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "view.set", "params": {"hud_profiles": ["builtin"]}}),
    );
    assert_eq!(answer["sent"][0]["command"], json!("view.set"), "{answer}");
    assert_eq!(answer["sent"][0]["ok"], json!(true));
    assert_eq!(
        answer["sent"][0]["params"],
        json!({"hud_profiles": ["builtin"]})
    );
    assert_eq!(answer["refusal"], Value::Null);
    // What the command refuses is the menu's refusal.
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "hud.set", "params": {"profile": "nope"}}),
    );
    assert_eq!(answer["sent"][0]["ok"], json!(false), "{answer}");
    assert_eq!(answer["refusal"], answer["sent"][0]["error"]);
    // A command there is not is sent and refused like any other: a host may have it.
    let answer = act(&mut h, json!({"op": "command", "command": "nope.nothing"}));
    assert_eq!(answer["sent"][0]["ok"], json!(false), "{answer}");
    assert!(
        answer["refusal"].as_str().unwrap().contains("nope.nothing"),
        "{answer}"
    );
    // The op's own parameters are checked as the command's.
    let e = err(&mut h, "ui.act", json!({"op": "command"}));
    assert!(e.contains("`command`"), "{e}");
    let e = err(&mut h, "ui.act", json!({"op": "open"}));
    assert!(e.contains("`menu`"), "{e}");
}

#[test]
fn a_rebinding_through_the_menu_reaches_input_actions_and_the_rows_are_named_by_key() {
    let mut h = host();
    ok(&mut h, "ui.open", json!({"menu": "settings"}));
    let shown = state(&mut h);
    let jump = shown["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "jump")
        .cloned()
        .unwrap();
    assert_eq!(jump["label"], json!("Jump"));
    assert_eq!(jump["label_key"], json!("action.jump"));
    act(
        &mut h,
        json!({"op": "rebind", "action": "jump", "key": "KeyJ"}),
    );
    let listed = ok(&mut h, "input.actions", json!({}));
    let jump = listed["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "jump")
        .cloned()
        .unwrap();
    assert_eq!(
        jump["bindings"][0]["input"],
        json!("KeyJ"),
        "input.bind went through: {jump}"
    );
    assert_eq!(jump["source"], json!("user"));
    let shown = state(&mut h);
    let jump = shown["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "jump")
        .cloned()
        .unwrap();
    assert_eq!(jump["keys"], json!(["J"]));
    // In Dutch the engine's action is its key's word; a language the keys lack shows the label.
    act(&mut h, json!({"op": "language", "lang": "nl-BE"}));
    let shown = state(&mut h);
    let springen = shown["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "jump")
        .cloned()
        .unwrap();
    assert_eq!(springen["label"], json!("Springen"), "{springen}");
    // The bindings of the settings menu carry the keyed rows' words.
    let pause = ok(&mut h, "ui.open", json!({"menu": "pause"}));
    let bindings = pause["columns"][2]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "bindings")
        .cloned()
        .unwrap();
    let row = bindings["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "jump")
        .cloned()
        .unwrap_or_else(|| panic!("{bindings}"));
    assert_eq!(
        row["text"],
        json!("Springen"),
        "the row is named in the language in use"
    );
    assert_eq!(row["keys"], json!(["J"]));
    assert_eq!(row["act"], json!({"op": "rebind", "action": "jump"}));
    assert_eq!(pause["title"], json!("Gepauzeerd"));
}

#[test]
fn a_picture_of_any_menu_is_view_render_with_its_id() {
    let (mut h, seen) = host_with_pictures(host());
    let picture = ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "settings"}),
    );
    assert_eq!(picture["ui"]["menu"], json!("settings"));
    assert_eq!(picture["ui"]["screen"], json!("settings"));
    let request = seen.borrow().last().unwrap().request.clone();
    let menu = request
        .menu
        .as_ref()
        .expect("the settings menu over the picture");
    assert_eq!(menu.view.menu, "settings");
    assert_eq!(menu.view.rebinding, None, "closed: at rest");
    assert_eq!(
        menu.view.actions.as_ref().unwrap().len(),
        h.controls().listed().len()
    );
    // Open with a rebind waiting: the picture of that menu shows it, another's does not.
    ok(&mut h, "ui.open", json!({"menu": "settings"}));
    act(&mut h, json!({"op": "rebind", "action": "jump"}));
    ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "settings"}),
    );
    let request = seen.borrow().last().unwrap().request.clone();
    assert_eq!(
        request.menu.as_ref().unwrap().view.rebinding.as_deref(),
        Some("jump")
    );
    ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "start"}),
    );
    let request = seen.borrow().last().unwrap().request.clone();
    let start = request.menu.as_ref().unwrap();
    assert_eq!(start.view.menu, "start");
    assert_eq!(
        start.view.rebinding, None,
        "another menu's memory is its own"
    );
    let e = err(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "nope"}),
    );
    assert!(
        e.contains("`ui`") && e.contains("nope") && e.contains("settings"),
        "{e}"
    );
}

/// A project `game/` whose pack gives `menus/pause.json` (replacing the engine's) and, when
/// `command` is some, `menus/tools.json` with a button sending that command.
fn project_with_menus(command: Option<&str>) -> (common::TempDir, Host) {
    let dir = common::TempDir::new("project-menus");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    let menus = dir.join("game/menus");
    fs::create_dir_all(&menus).unwrap();
    fs::write(
        menus.join("pause.json"),
        json!({"gamecraft_menu": 1, "id": "pause", "screens": [{
            "id": "pause", "title": {"key": "menu.paused"}, "columns": [{"items": [
                {"kind": "button", "id": "resume", "text": {"key": "menu.resume"}, "act": {"op": "resume"}}
            ]}], "foot": {"refusal": false, "items": []}
        }]})
        .to_string(),
    )
    .unwrap();
    if let Some(command) = command {
        fs::write(
            menus.join("tools.json"),
            json!({"gamecraft_menu": 1, "id": "tools", "screens": [{
                "title": "Tools", "columns": [{"items": [
                    {"kind": "button", "id": "go", "text": "Go",
                     "act": {"op": "command", "command": command, "params": {}}}
                ]}], "foot": {"refusal": false, "items": []}
            }]})
            .to_string(),
        )
        .unwrap();
    }
    (dir, h)
}

#[test]
fn a_pack_s_menu_replaces_the_engine_s_and_a_command_button_the_host_lacks_refuses_the_project() {
    let (_dir, mut h) = project_with_menus(None);
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(opened["root"], json!("game"));
    let list = ok(&mut h, "menu.list", json!({}));
    let menus = list["menus"].as_array().unwrap();
    let ids: Vec<&str> = menus.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["pause", "start", "settings"], "{}", list);
    assert_eq!(
        menus[0]["pack"],
        json!("game"),
        "the pack's replaced the engine's"
    );
    let shown = ok(&mut h, "ui.open", json!({"screen": "pause"}));
    assert_eq!(
        shown["columns"][0].as_array().unwrap().len(),
        1,
        "the pack's one button"
    );
    let check = ok(&mut h, "menu.check", json!({"id": "pause"}));
    assert_eq!(check["ok"], json!(true), "{check}");
    // A command the engine has: the project opens, and the button sends it.
    let (_dir, mut h) = project_with_menus(Some("view.set"));
    ok(&mut h, "project.open", json!({"path": "game"}));
    ok(&mut h, "ui.open", json!({"menu": "tools"}));
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "view.set", "params": {}}),
    );
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    // A command of the host's own is known too.
    let (_dir, mut h) = project_with_menus(Some("project.open"));
    ok(&mut h, "project.open", json!({"path": "game"}));
    // A command nobody has refuses the project, naming the menu's file and the button.
    let (_dir, mut h) = project_with_menus(Some("nope.nothing"));
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains("game/menus/tools.json")
            && e.contains("screens[0].columns[0].items[0].act.command")
            && e.contains("nope.nothing"),
        "{e}"
    );
}

/// The row of `id` in `input.actions`' answer.
fn bound(listed: &Value, id: &str) -> Value {
    listed["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("{id} is an action: {listed}"))
}

/// A key another action has is refused in the menu with a sentence that names the action and
/// the way out: nothing is bound, `input.conflicts` stays empty, the menu shows why and the
/// wait goes on; once the key is freed there, the same press binds it.
#[test]
fn a_key_another_action_has_is_refused_in_the_menu_with_a_sentence() {
    let mut h = host();
    ok(&mut h, "ui.open", json!({"menu": "pause"}));
    act(&mut h, json!({"op": "rebind", "action": "jump"}));
    assert_eq!(state(&mut h)["rebinding"], json!("jump"));
    let answer = act(
        &mut h,
        json!({"op": "rebind", "action": "jump", "key": "KeyW"}),
    );
    assert_eq!(answer["sent"][0]["command"], json!("input.bind"));
    assert_eq!(answer["sent"][0]["ok"], json!(false), "{answer}");
    let error = answer["sent"][0]["error"].as_str().unwrap().to_string();
    assert!(
        error.contains("`KeyW` is bound to `move_forward`"),
        "names the key and the action: {error}"
    );
    assert!(
        error.contains("input.unbind {action: \"move_forward\", binding: \"KeyW\"}"),
        "names the way out: {error}"
    );
    assert_eq!(answer["refusal"], json!(error), "the menu shows it");
    assert_eq!(answer["rebinding"], json!("jump"), "the wait goes on");
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(
        bound(&listed, "move_forward")["bindings"][0]["input"],
        json!("KeyW")
    );
    assert_ne!(
        bound(&listed, "jump")["bindings"][0]["input"],
        json!("KeyW")
    );
    assert_eq!(
        ok(&mut h, "input.conflicts", json!({}))["conflicts"],
        json!([]),
        "nothing was made"
    );
    // Freed there, the same press binds it and the wait is over.
    ok(
        &mut h,
        "input.unbind",
        json!({"action": "move_forward", "binding": "KeyW"}),
    );
    let pressed = h.press_for_rebind("KeyW").unwrap();
    assert_eq!(pressed["ok"], json!(true), "{pressed}");
    assert_eq!(state(&mut h)["rebinding"], json!(null));
    assert_eq!(state(&mut h)["refusal"], json!(null));
    assert_eq!(
        bound(&ok(&mut h, "input.actions", json!({})), "jump")["bindings"][0]["input"],
        json!("KeyW")
    );
}

/// A game-over screen a condition opens: on a host no window draws, `restart` plays again at
/// once, and the screen follows the world after every command.
#[test]
fn a_restart_button_plays_again_at_once_on_a_host_without_a_window() {
    let catalog = gameover_screen_menu();
    let mut h = host();
    h.session_mut().set_menus(catalog);
    let mut en = gamecraft_project::locale::Table::new();
    en.insert("again.over".into(), "Over. {score}".into());
    let mut tables = std::collections::BTreeMap::new();
    tables.insert("en".into(), en);
    h.session_mut().set_locale_tables(&[tables]);
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 60}));
    assert_eq!(h.session().open_menu(), None);
    ok(&mut h, "var.set", json!({"name": "score", "value": 1200}));
    ok(&mut h, "var.set", json!({"name": "phase", "value": 2}));
    assert_eq!(h.session().open_menu(), Some(("gameover", "main")));
    let shown = state(&mut h);
    assert_eq!(shown["pause"], json!(true));
    assert_eq!(shown["columns"][0][0]["text"], json!("Over. 1200"));
    // Play again: the simulation stops and starts, both sent as an agent would.
    let answer = act(&mut h, json!({"op": "restart"}));
    assert_eq!(
        answer["sent"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["command"].clone())
            .collect::<Vec<_>>(),
        vec![json!("sim.stop"), json!("sim.start")],
        "{answer}"
    );
    assert!(
        answer["sent"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["ok"] == json!(true))
    );
    assert_eq!(
        state(&mut h)["open"],
        json!(false),
        "taken: the screen is gone"
    );
    assert_eq!(
        ok(&mut h, "sim.state", json!({}))["tick"],
        json!(0),
        "from the first tick"
    );
    assert!(h.session().is_playing());
    // The phase is the document's again: no screen opens until the game ends once more.
    assert_eq!(h.session().open_menu(), None);
    // A host a window draws leaves the request to the window.
    let mut w = common::host_with_frame(host(), json!({}));
    w.session_mut().set_menus(gameover_screen_menu());
    ok(&mut w, "sim.start", json!({}));
    ok(&mut w, "var.set", json!({"name": "phase", "value": 2}));
    let answer = act(&mut w, json!({"op": "restart"}));
    assert_eq!(answer["sent"], json!([]), "{answer}");
    assert_eq!(state(&mut w)["restart"], json!(true));
}

/// The game-over screen of a game: it shows itself when `phase` is 2, makes the game wait,
/// shows the score and offers Play again.
fn gameover_screen_menu() -> gamecraft_project::menu::Catalog {
    let text = json!({"gamecraft_menu": 1, "id": "gameover", "pause": true,
        "opens": {"var": "phase", "op": "==", "value": 2},
        "screens": [{"id": "main", "title": "Full", "columns": [{"items": [
            {"kind": "text", "id": "score",
             "text": {"key": "again.over", "args": {"score": {"bind": "var.score"}}}},
            {"kind": "button", "id": "again", "text": "Play again", "act": {"op": "restart"}}
        ]}], "foot": {"refusal": true, "items": []}}]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "pack",
        &[std::sync::Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "pack/menus/gameover.json").unwrap(),
        )],
    );
    catalog
}

fn gameover_menu() -> gamecraft_project::menu::Catalog {
    let text = json!({"gamecraft_menu": 1, "id": "gameover",
        "screens": [{"id": "main", "title": "Full", "columns": [{"items": [
            {"kind": "button", "id": "again", "text": "Play again", "act": {"op": "restart"}}
        ]}], "foot": {"refusal": true, "items": []}}]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "pack",
        &[std::sync::Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "pack/menus/gameover.json").unwrap(),
        )],
    );
    catalog
}
