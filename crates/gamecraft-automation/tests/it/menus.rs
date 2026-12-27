//! Menus as data, on the host's side (`docs/design/ui.md`): `ui.act` with `open`, `command`,
//! `back` and `press` on the data menus; a rebinding through `ui.act` reaches `input.actions` and the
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

use common::{TempDir, err, host, host_in, host_with_pictures, ok};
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
        // Every one but the keys of a menu's tabs, which no menu here has (2026-12-23).
        h.controls().listed().len() - 2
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

/// A screen a condition opens (the won screen of a game played in turns), whose *Next level*
/// button is a command and a move (`move: true` in its `act`).
fn won_screen_with_a_move() -> gamecraft_project::menu::Catalog {
    let text = json!({"gamecraft_menu": 1, "id": "won", "pause": true,
        "opens": {"var": "phase", "op": "==", "value": 2},
        "screens": [{"id": "main", "title": "Lit", "columns": [{"items": [
            {"kind": "button", "id": "next", "text": "Next level",
             "act": {"op": "command", "command": "var.set", "params": {"name": "next", "value": 1}, "move": true}},
            {"kind": "button", "id": "plain", "text": "No move",
             "act": {"op": "command", "command": "var.set", "params": {"name": "next", "value": 2}}}
        ]}], "foot": {"refusal": true, "items": []}}]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "pack",
        &[std::sync::Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "pack/menus/won.json").unwrap(),
        )],
    );
    catalog
}

/// A `command` button whose `act` says `move: true` is the move of a world played in turns
/// (`docs/design/turns.md`): once its command went through, the host sends `sim.step {ticks:
/// 1, move: true}` as an agent would, so the rules of what the command changed run and the
/// tick comes though no record was sent. A button without `move` sends its command alone, a
/// refused one moves nothing, and `move` is checked as the command's parameters are.
#[test]
fn a_command_button_that_is_a_move_sends_the_step_of_a_move_after_its_command() {
    let mut h = host();
    h.session_mut().set_menus(won_screen_with_a_move());
    // A rule of the button's command: `next` 1 leaves the won screen (`phase` 1) and asks
    // for the turn that follows; the tick of the move is where its rule is seen.
    ok(
        &mut h,
        "script.add",
        json!({"id": "leave", "when": {"event": "var", "name": "next"},
               "source": "if variable(\"next\") == 1 { emit(\"var.set\", #{name: \"phase\", value: 1}); }"}),
    );
    ok(&mut h, "view.set", json!({"turn_based": true}));
    let started = ok(&mut h, "sim.start", json!({}));
    assert_eq!(started["hash"], ok(&mut h, "sim.state", json!({}))["hash"]);
    assert_eq!(
        ok(&mut h, "sim.step", json!({"ticks": 1}))["tick"],
        json!(0),
        "no move, no tick"
    );
    ok(&mut h, "var.set", json!({"name": "phase", "value": 2}));
    assert_eq!(h.session().open_menu(), Some(("won", "main")));
    assert!(h.session().menu_pauses());
    // The button's row says what a click sends.
    let shown = state(&mut h);
    assert_eq!(
        shown["columns"][0][0]["act"],
        json!({"op": "command", "command": "var.set", "params": {"name": "next", "value": 1}, "move": true})
    );
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "var.set", "params": {"name": "next", "value": 1}, "move": true}),
    );
    let sent = answer["sent"].as_array().unwrap();
    assert_eq!(sent.len(), 2, "{answer}");
    assert_eq!(sent[0]["command"], json!("var.set"), "{answer}");
    assert_eq!(sent[0]["ok"], json!(true));
    assert_eq!(sent[1]["command"], json!("sim.step"), "{answer}");
    assert_eq!(sent[1]["params"], json!({"ticks": 1, "move": true}));
    assert_eq!(sent[1]["ok"], json!(true), "{answer}");
    assert_eq!(sent[1]["result"]["tick"], json!(1), "{answer}");
    // The rules of the command ran on that step: the screen's condition no longer holds, and
    // the screen closed by itself.
    assert_eq!(answer["open"], json!(false), "{answer}");
    assert_eq!(h.session().open_menu(), None);
    let now = ok(&mut h, "sim.state", json!({"hash": false}));
    assert_eq!(now["tick"], json!(1), "the move's tick: {now}");
    assert_eq!(now["move_pending"], json!(false));
    assert_eq!(now["turns"], json!(1), "a turn, as a press's");
    assert_eq!(
        ok(&mut h, "sim.step", json!({"ticks": 1}))["tick"],
        json!(1),
        "nothing else moves"
    );
    // A button without `move` sends its command alone: the world changes, and the screen it
    // closes stays until a step runs the rules.
    ok(&mut h, "var.set", json!({"name": "phase", "value": 2}));
    assert!(h.session().menu_open());
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "var.set", "params": {"name": "next", "value": 2}}),
    );
    assert_eq!(answer["sent"].as_array().unwrap().len(), 1, "{answer}");
    assert!(h.session().menu_open(), "nothing ran the rule yet");
    // A refused command is the menu's refusal and moves nothing.
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "hud.set", "params": {"profile": "nope"}, "move": true}),
    );
    let sent = answer["sent"].as_array().unwrap();
    assert_eq!(sent.len(), 1, "{answer}");
    assert_eq!(sent[0]["ok"], json!(false));
    assert_eq!(answer["refusal"], sent[0]["error"]);
    assert_eq!(
        ok(&mut h, "sim.state", json!({"hash": false}))["tick"],
        json!(1)
    );
    // `move` is true or false, and is named when it is not.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "command", "command": "var.set", "move": "yes"}),
    );
    assert!(
        e.contains("`move` must be boolean, got the string \"yes\""),
        "{e}"
    );
    let refused = gamecraft_project::menu::Menu::parse(
        &json!({"gamecraft_menu": 1, "id": "x", "screens": [{"id": "main", "title": "Go",
            "columns": [{"items": [
            {"kind": "button", "id": "b", "text": "Go",
             "act": {"op": "command", "command": "view.set", "move": 1}}]}]}]})
        .to_string(),
        "pack/menus/x.json",
    )
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("pack/menus/x.json")
            && refused.contains("items[0].act: `move` is 1; it is true or false"),
        "a menu file's button with a `move` that is not true or false is refused, naming it: {refused}"
    );
    // In a world that steps by the clock the step is a tick, as any step.
    let mut h = host();
    h.session_mut().set_menus(won_screen_with_a_move());
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "var.set", json!({"name": "phase", "value": 2}));
    assert!(h.session().menu_open());
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "var.set", "params": {"name": "next", "value": 1}, "move": true}),
    );
    let sent = answer["sent"].as_array().unwrap();
    assert_eq!(sent[1]["command"], json!("sim.step"), "{answer}");
    assert_eq!(sent[1]["result"]["tick"], json!(1), "{answer}");
    // Without a simulation the step is refused as any step, and said: the menu's refusal.
    let mut h = host();
    h.session_mut().set_menus(won_screen_with_a_move());
    ok(&mut h, "var.set", json!({"name": "phase", "value": 2}));
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "var.set", "params": {"name": "next", "value": 1}, "move": true}),
    );
    let sent = answer["sent"].as_array().unwrap();
    assert_eq!(sent[1]["ok"], json!(false), "{answer}");
    assert!(
        sent[1]["error"]
            .as_str()
            .unwrap()
            .contains("no simulation is running"),
        "{answer}"
    );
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
    // A pick leaves the pad's button (2026-12-27, *A pick keeps the other device's keys*);
    // before, the picked key was the action's only one on every device.
    assert_eq!(jump["keys"], json!(["J", "PadSouth"]));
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
    // The pad's button stands beside the picked key, in either language.
    assert_eq!(row["keys"], json!(["J", "Pad A"]));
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
        // Every one but the keys of a menu's tabs, which no menu here has (2026-12-23).
        h.controls().listed().len() - 2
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

/// A menu of several screens (`ui.act` with `open` goes from one to the next; a game's Host
/// and Join screens, 2026-12-20): `view.render` with `screen` names the one to draw, its id as
/// `ui.state`'s `screen` gives it; left out, the menu's first screen, as before. With the menu
/// open on that screen the picture shows what it remembers (a field typed into, the focus);
/// closed, or on another screen, it is at rest. A screen the menu lacks is refused naming
/// `screen` and the screens there are, a menu that is not naming `ui`, and `screen` goes with
/// a menu's `ui` only.
#[test]
fn a_picture_of_one_screen_of_a_menu_is_view_render_with_its_id_and_screen() {
    let text = json!({"gamecraft_menu": 1, "id": "rooms", "screens": [
        {"id": "main", "title": "Rooms", "columns": [{"items": [
            {"kind": "button", "id": "more", "text": "More",
             "act": {"op": "open", "menu": "rooms", "screen": "more"}}]}],
         "foot": {"refusal": true, "items": []}},
        {"id": "more", "title": "More", "columns": [{"items": [
            {"kind": "field", "id": "name", "label": "Your name", "value": "Liese", "max_chars": 16},
            {"kind": "button", "id": "go", "text": "Go",
             "act": {"op": "command", "command": "var.set",
                     "params": {"name": "player", "value": {"bind": "field.name"}}}}]}],
         "foot": {"refusal": true, "items": [
            {"kind": "button", "id": "back", "text": "Back", "act": {"op": "back"}}]}}
    ]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "pack",
        &[std::sync::Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "pack/menus/rooms.json").unwrap(),
        )],
    );
    let (mut h, seen) = host_with_pictures(host());
    h.session_mut().set_menus(catalog);
    let last_view = |seen: &std::cell::RefCell<Vec<common::Seen>>| {
        let request = seen.borrow().last().unwrap().request.clone();
        let menu = request.menu.expect("the menu over the picture");
        menu.view
    };
    // Left out: the menu's first screen, as before.
    let picture = ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "rooms"}),
    );
    assert_eq!(picture["ui"]["screen"], json!("main"), "{picture}");
    assert_eq!(last_view(&seen).screen, "main");
    // The second screen, while no menu is open: at rest, the field's default.
    let picture = ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "rooms", "screen": "more"}),
    );
    assert_eq!(picture["ui"]["menu"], json!("rooms"), "{picture}");
    assert_eq!(picture["ui"]["screen"], json!("more"), "{picture}");
    let view = last_view(&seen);
    assert_eq!(view.screen, "more");
    assert_eq!(view.element("name").unwrap().rows[0].text, "Liese");
    assert_eq!(view.focus, None);
    // Open on that screen, a name typed and the field focused: the picture shows both.
    ok(
        &mut h,
        "ui.open",
        json!({"menu": "rooms", "screen": "more"}),
    );
    act(
        &mut h,
        json!({"op": "type", "field": "name", "value": "Raven"}),
    );
    act(&mut h, json!({"op": "focus", "field": "name"}));
    ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "rooms", "screen": "more"}),
    );
    let view = last_view(&seen);
    assert_eq!(view.element("name").unwrap().rows[0].text, "Raven");
    assert_eq!(view.focus.as_deref(), Some("name"));
    // The menu's first screen while the second is open: that screen, and nothing of this one.
    ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "rooms", "screen": "main"}),
    );
    let view = last_view(&seen);
    assert_eq!(view.screen, "main");
    assert!(view.element("name").is_none());
    assert!(view.element("more").is_some());
    assert_eq!(
        state(&mut h)["screen"],
        json!("more"),
        "the picture opened nothing"
    );
    // A screen the menu lacks: naming `screen` and the screens there are.
    let e = err(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "rooms", "screen": "nope"}),
    );
    assert!(
        e.contains("`screen`") && e.contains("nope") && e.contains("main, more"),
        "{e}"
    );
    // Hostile values of `screen`: a number, empty, a control character and a long one are
    // refused naming the parameter, never a crash, and the host lives on.
    for screen in [json!(5), json!(""), json!("\u{0}"), json!("x".repeat(5000))] {
        let e = err(
            &mut h,
            "view.render",
            json!({"width": 1280, "height": 720, "ui": "rooms", "screen": screen}),
        );
        assert!(e.contains("`screen`") || e.contains("main, more"), "{e}");
    }
    let alive = ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "rooms"}),
    );
    assert_eq!(alive["ui"]["menu"], json!("rooms"), "{alive}");
    // A menu that is not: naming `ui`, as before, whatever `screen` says.
    let e = err(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "nope", "screen": "more"}),
    );
    assert!(
        e.contains("`ui`") && e.contains("nope") && !e.contains("`screen`"),
        "{e}"
    );
    // `screen` goes with a menu's `ui` only.
    for params in [
        json!({"width": 1280, "height": 720, "screen": "more"}),
        json!({"width": 1280, "height": 720, "ui": "inventory", "screen": "more"}),
    ] {
        let e = err(&mut h, "view.render", params.clone());
        assert!(
            e.contains("`screen`") && e.contains("`ui`"),
            "{params}: {e}"
        );
    }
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
fn a_pack_s_menu_replaces_the_engine_s_and_a_command_button_the_host_lacks_is_a_problem() {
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
    // A command nobody has (2026-12-22): the project opens, the problem names the menu's file,
    // the button and the nearest command, and pressing the button says why under it.
    let (_dir, mut h) = project_with_menus(Some("view.sett"));
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    let named = |list: &Value| {
        list.as_array().unwrap().iter().any(|p| {
            let p = p.as_str().unwrap();
            p.contains("game/menus/tools.json")
                && p.contains("screens[0].columns[0].items[0].act.command")
                && p.contains("the closest is \"view.set\"")
        })
    };
    assert!(named(&opened["warnings"]), "{opened}");
    let list = ok(&mut h, "menu.list", json!({}));
    assert!(named(&list["problems"]), "{list}");
    ok(&mut h, "ui.open", json!({"menu": "tools"}));
    let pressed = act(&mut h, json!({"op": "activate", "element": "go"}));
    assert_eq!(pressed["result"]["ok"], json!(false), "{pressed}");
}

/// The project of [`project_with_menus`] with a picture behind its pause menu and one on its
/// panel, both of a style file, and a menu `own` whose second screen has a backdrop of its
/// own that no pack has.
fn project_with_pictured_menus() -> (common::TempDir, Host) {
    let (dir, h) = project_with_menus(None);
    let game = dir.join("game");
    fs::create_dir_all(game.join("assets/ui")).unwrap();
    for image in ["back", "panel"] {
        let file = game.join(format!("assets/ui/{image}.png"));
        fs::write(&file, common::PNG_1X1).unwrap();
        fs::write(
            game.join(format!("assets/ui/{image}.png.license.json")),
            json!({"license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org"})
                .to_string(),
        )
        .unwrap();
    }
    let screen = |id: &str, style: Value| {
        json!({"id": id, "title": id, "style": style, "columns": [{"items": [
            {"kind": "button", "id": "resume", "text": "Resume", "act": {"op": "resume"}}
        ]}]})
    };
    for (id, text) in [
        (
            "default",
            json!({"gamecraft_menu_style": 1, "id": "default",
                   "backdrop_image": "ui/back.png", "panel_image": "ui/panel.png"}),
        ),
        (
            "own",
            json!({"gamecraft_menu": 1, "id": "own", "screens": [
                screen("first", json!({})),
                screen("second", json!({"backdrop_image": "ui/gone.png"})),
            ]}),
        ),
    ] {
        fs::write(game.join(format!("menus/{id}.json")), text.to_string()).unwrap();
    }
    (dir, h)
}

/// The pictures of the menus' styles reach the renderer with the project's first hand-over,
/// before any menu is open, and are listed as used.
#[test]
fn the_images_of_the_menus_styles_are_handed_over_before_a_menu_opens() {
    let (_dir, mut h) = project_with_pictured_menus();
    ok(&mut h, "project.open", json!({"path": "game"}));
    let mut handed = Vec::new();
    h.hand_over_assets(&mut |path, bytes| handed.push((path.to_string(), bytes)));
    for image in ["ui/back.png", "ui/panel.png"] {
        assert!(
            handed
                .iter()
                .any(|(path, bytes)| path == image && bytes == common::PNG_1X1),
            "{image}: {:?}",
            handed.iter().map(|(path, _)| path).collect::<Vec<_>>()
        );
    }
    let list = ok(&mut h, "asset.list", json!({}));
    for image in ["ui/back.png", "ui/panel.png"] {
        let row = list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == json!(image))
            .unwrap_or_else(|| panic!("{image}: {list}"));
        assert_eq!(
            row["used_by_menus"],
            json!(["game/menus/default.json"]),
            "{row}"
        );
    }
}

/// An image no pack has is named by the check of the menu that draws it, and by the opening
/// of the project; a menu whose images are there has no problem.
#[test]
fn a_menu_image_no_pack_has_is_a_problem_of_the_menu_that_draws_it() {
    let (_dir, mut h) = project_with_pictured_menus();
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        opened["warnings"].to_string().contains("ui/gone.png"),
        "{opened}"
    );
    let check = ok(&mut h, "menu.check", json!({"id": "own"}));
    assert_eq!(check["ok"], json!(false), "{check}");
    let problems = check["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{check}");
    let problem = problems[0].as_str().unwrap();
    assert!(
        problem.contains("game/menus/own.json") && problem.contains("`ui/gone.png`"),
        "{problem}"
    );
    let check = ok(&mut h, "menu.check", json!({"id": "pause"}));
    assert_eq!(check["ok"], json!(true), "{check}");
}

/// A menu file that is read again and now has an `image` item and a screen with a backdrop of
/// its own: both reach the renderer with the next hand-over, and one no pack has is said.
#[test]
fn the_images_of_a_menu_read_again_are_handed_over_too() {
    let (dir, mut h) = project_with_pictured_menus();
    let game = dir.join("game");
    for name in ["map", "night"] {
        for end in ["png", "png.license.json"] {
            fs::copy(
                game.join(format!("assets/ui/back.{end}")),
                game.join(format!("assets/ui/{name}.{end}")),
            )
            .unwrap();
        }
    }
    ok(&mut h, "project.open", json!({"path": "game"}));
    let mut handed = Vec::new();
    h.hand_over_assets(&mut |path, _| handed.push(path.to_string()));
    assert!(!handed.contains(&"ui/map.png".to_string()), "{handed:?}");
    let menu = |map: &str| {
        json!({"gamecraft_menu": 1, "id": "own", "screens": [{"id": "first", "title": "Own",
            "style": {"backdrop_image": "ui/night.png"},
            "columns": [{"items": [{"kind": "image", "id": "map", "image": map}]}]}]})
        .to_string()
    };
    fs::write(game.join("menus/own.json"), menu("ui/map.png")).unwrap();
    let again = ok(&mut h, "menu.reload", json!({}));
    assert_eq!(again["problems"], json!([]), "{again}");
    let mut handed = Vec::new();
    h.hand_over_assets(&mut |path, _| handed.push(path.to_string()));
    handed.sort();
    assert_eq!(handed, ["ui/map.png", "ui/night.png"]);
    fs::write(game.join("menus/own.json"), menu("ui/lost.png")).unwrap();
    let again = ok(&mut h, "menu.reload", json!({}));
    assert!(
        again["problems"].to_string().contains("`ui/lost.png`"),
        "{again}"
    );
    let check = ok(&mut h, "menu.check", json!({"id": "own"}));
    assert!(
        check["problems"].to_string().contains("`ui/lost.png`"),
        "{check}"
    );
}

/// An export with its assets takes the menus' pictures and their records along, and the world
/// file opened beside them hands them over as the project does.
#[test]
fn an_export_with_its_assets_takes_the_menus_images_along() {
    let (dir, mut h) = project_with_pictured_menus();
    ok(&mut h, "project.open", json!({"path": "game"}));
    fs::create_dir_all(dir.join("out")).unwrap();
    let with = ok(
        &mut h,
        "project.export",
        json!({"path": "out/village.gamecraft", "with_assets": true}),
    );
    for image in ["back", "panel"] {
        for file in [
            format!("assets/ui/{image}.png"),
            format!("assets/ui/{image}.png.license.json"),
        ] {
            assert!(dir.join("out").join(&file).is_file(), "{file}: {with}");
        }
    }
    let mut h = host_in(&dir);
    ok(
        &mut h,
        "file.open",
        json!({"path": "out/village.gamecraft"}),
    );
    let mut handed = Vec::new();
    h.hand_over_assets(&mut |path, _| handed.push(path.to_string()));
    assert!(
        handed.contains(&"ui/back.png".to_string()) && handed.contains(&"ui/panel.png".to_string()),
        "{handed:?}"
    );
    let check = ok(&mut h, "menu.check", json!({"id": "own"}));
    assert!(
        check["problems"].to_string().contains("ui/gone.png"),
        "{check}"
    );
}

/// A broken menu file of a pack (2026-12-22): the project opens, the engine's menu of that id
/// is shown, and `project.open`, `menu.list` and `menu.check` say the file and the field.
#[test]
fn a_broken_menu_file_never_refuses_the_project_and_the_host_says_what_is_wrong() {
    let (dir, mut h) = project_with_menus(None);
    let menus = dir.join("game/menus");
    fs::write(menus.join("pause.json"), "{\"gamecraft_menu\": 1, \"id\": ").unwrap();
    // Longer than a menu may be: the file is read and said, not refused by its size.
    fs::write(menus.join("long.json"), " ".repeat(70_000)).unwrap();
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    let warnings = opened["warnings"].to_string();
    assert!(
        warnings.contains("game/menus/pause.json") && warnings.contains("game/menus/long.json"),
        "{opened}"
    );
    let shown = ok(&mut h, "ui.open", json!({"screen": "pause"}));
    assert!(
        shown["columns"].as_array().unwrap().len() == 3,
        "the engine's pause menu: {shown}"
    );
    let list = ok(&mut h, "menu.list", json!({}));
    assert_eq!(list["menus"][0]["pack"], Value::Null, "{list}");
    assert_eq!(list["problems"].as_array().unwrap().len(), 2, "{list}");
    for id in ["pause", "long"] {
        let check = ok(&mut h, "menu.check", json!({"id": id}));
        assert_eq!(check["ok"], json!(false), "{check}");
        assert!(
            check["problems"]
                .to_string()
                .contains(&format!("game/menus/{id}.json")),
            "{check}"
        );
    }
    // One that never was a file is still an error that lists the menus.
    let e = err(&mut h, "menu.check", json!({"id": "nowhere"}));
    assert!(e.contains("the menus are pause"), "{e}");
    let e = err(&mut h, "ui.open", json!({"menu": "long"}));
    assert!(
        e.contains("game/menus/long.json"),
        "it says why it is not there: {e}"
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

/// The names of the actions that share an input, as `input.conflicts` lists them.
fn conflicts(h: &mut Host) -> Vec<(String, Vec<String>)> {
    let listed = ok(h, "input.conflicts", json!({}));
    let text = |v: &Value| v.as_str().unwrap().to_string();
    listed["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let actions = c["actions"].as_array().unwrap();
            let ids = actions.iter().map(|a| text(&a["action"])).collect();
            (text(&c["input"]), ids)
        })
        .collect()
}

/// The row of `id` in the controls list the menu shows.
fn listed_row(shown: &Value, id: &str) -> Value {
    shown["columns"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|column| column.as_array().unwrap())
        .filter(|e| e["kind"] == "bindings")
        .flat_map(|e| e["rows"].as_array().unwrap())
        .find(|row| row["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("{id} is a row: {shown}"))
}

/// A key another action has is no refusal: the menu names the other action and asks. Nothing
/// is bound until it is answered; another key, both, or the key off the other action.
#[test]
fn a_key_another_action_has_is_asked_about_in_the_menu() {
    let mut h = host();
    ok(&mut h, "ui.open", json!({"menu": "pause"}));
    act(&mut h, json!({"op": "rebind", "action": "jump"}));
    let asked = h.press_for_rebind("KeyW").unwrap();
    assert_eq!(
        asked["asked"],
        json!({"action": "jump", "key": "KeyW", "name": "W", "with": ["move_forward"]})
    );
    let shown = state(&mut h);
    let dialog = &shown["confirm"];
    assert_eq!(
        dialog["text"],
        json!("W is also the key of: Walk forward. One press then does both.")
    );
    assert_eq!(
        [&dialog["yes"], &dialog["only"], &dialog["no"]],
        [
            &json!("Keep both"),
            &json!("Only Jump"),
            &json!("Another key")
        ]
    );
    assert_eq!(dialog["clash"], asked["asked"]);
    assert_eq!(dialog["title"], json!("Jump"), "the action, not the menu");
    assert_eq!(shown["refusal"], json!(null), "asked, not refused");
    assert!(conflicts(&mut h).is_empty(), "nothing is bound yet");
    // Another key: the menu waits for it.
    let answer = act(&mut h, json!({"op": "confirm", "yes": false}));
    assert_eq!(answer["sent"], json!([]));
    assert_eq!(answer["rebinding"], json!("jump"));
    assert_eq!(answer["confirm"], json!(null));
    // Both: the pair is made, and the list and `input.conflicts` name it.
    h.press_for_rebind("KeyW").unwrap();
    let answer = act(&mut h, json!({"op": "confirm", "yes": true}));
    assert_eq!(
        answer["sent"][0]["command"],
        json!("input.bind"),
        "{answer}"
    );
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    assert_eq!(answer["rebinding"], json!(null));
    assert_eq!(
        conflicts(&mut h),
        [(
            "KeyW".to_string(),
            vec!["move_forward".to_string(), "jump".to_string()]
        )]
    );
    let shown = state(&mut h);
    let jump = listed_row(&shown, "jump");
    // The pick kept the pad's button too (2026-12-27).
    assert_eq!(jump["keys"], json!(["W (also: Walk forward)", "Pad A"]));
    assert_eq!(jump["clash"], json!(true));
    let forward = listed_row(&shown, "move_forward");
    assert_eq!(forward["keys"][0], json!("W (also: Jump)"));
    assert_eq!(listed_row(&shown, "fire").get("clash"), None);
    // Only here: the other action loses that key and keeps its others.
    let answer = act(
        &mut h,
        json!({"op": "rebind", "action": "jump", "key": "KeyW"}),
    );
    assert_eq!(answer["sent"], json!([]), "asked again: {answer}");
    let answer = act(&mut h, json!({"op": "confirm", "yes": true, "take": true}));
    assert_eq!(
        answer["sent"][1]["command"],
        json!("input.unbind"),
        "{answer}"
    );
    assert!(conflicts(&mut h).is_empty());
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(
        bound(&listed, "jump")["bindings"][0]["input"],
        json!("KeyW")
    );
    let left = bound(&listed, "move_forward")["bindings"].clone();
    let left: Vec<&str> = left
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["input"].as_str().unwrap())
        .collect();
    assert!(
        !left.contains(&"KeyW") && left.contains(&"KeyS"),
        "{left:?}"
    );
    // `take` answers no other question, and a wrong value names the parameter.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "confirm", "yes": true, "take": true}),
    );
    assert!(e.contains("no confirm dialog is open"), "{e}");
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "rebind", "action": "jump", "key": "KeyW", "take": "yes"}),
    );
    assert!(e.contains("take"), "{e}");
}

/// The pack's key the player gave to another action: the list says where it went, and the menu
/// still asks when it is chosen there.
#[test]
fn the_controls_list_says_which_key_went_to_the_player_s_choice() {
    let mut h = host();
    let pack = r#"{"gamecraft_controls": 1, "bindings": {"stance_cycle": ["KeyC"]}}"#;
    let pack = gamecraft_engine::controls::Layer::parse(pack).unwrap();
    h.controls_mut().set_pack(pack);
    let bound_now = ok(
        &mut h,
        "input.bind",
        json!({"action": "crouch", "binding": "KeyC"}),
    );
    assert_eq!(bound_now["took_from"], json!(["stance_cycle"]));
    assert!(conflicts(&mut h).is_empty());
    ok(&mut h, "ui.open", json!({"menu": "pause"}));
    let shown = state(&mut h);
    let cycle = listed_row(&shown, "stance_cycle");
    assert_eq!(cycle["keys"], json!(["C went to: Crouch"]), "{cycle}");
    assert_eq!(cycle.get("clash"), None);
    assert_eq!(listed_row(&shown, "crouch")["keys"], json!(["C"]));
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(
        bound(&listed, "stance_cycle")["gave_way"],
        json!([{"input": "KeyC", "to": ["crouch"]}])
    );
    // A key that would only take from a pack is asked about too: both may be meant.
    ok(&mut h, "input.reset", json!({"action": "crouch"}));
    act(&mut h, json!({"op": "rebind", "action": "crouch"}));
    let asked = h.press_for_rebind("KeyC").unwrap();
    assert_eq!(asked["asked"]["with"], json!(["stance_cycle"]));
    act(&mut h, json!({"op": "confirm", "yes": true}));
    assert_eq!(conflicts(&mut h).len(), 1, "kept with both");
}

/// The case of the play test: a stance key on the key that cycles the stance. Every press of
/// it does both. An agent decides in one call, and reads the pair as a person does.
#[test]
fn a_stance_key_on_the_key_that_cycles_the_stance_is_named_and_a_tap_beside_a_hold_is_not() {
    let mut h = host();
    ok(
        &mut h,
        "input.bind",
        json!({"action": "stance_cycle", "binding": "KeyC"}),
    );
    ok(&mut h, "ui.open", json!({"menu": "pause"}));
    let answer = act(
        &mut h,
        json!({"op": "rebind", "action": "crouch", "key": "KeyC", "take": false}),
    );
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    let pair = conflicts(&mut h);
    assert_eq!(pair.len(), 1, "{pair:?}");
    assert_eq!(pair[0].0, "KeyC");
    let with = |id: &str| pair[0].1.contains(&id.to_string());
    assert!(with("crouch") && with("stance_cycle"), "{pair:?}");
    let shown = state(&mut h);
    for id in ["crouch", "stance_cycle"] {
        let keys = listed_row(&shown, id)["keys"][0].clone();
        let keys = keys.as_str().unwrap();
        assert!(keys.starts_with("C (also: "), "{id}: {keys}");
    }
    // "Keep both" is the player's word, and the file has it.
    assert_eq!(
        h.controls().user().to_json()["bindings"]["crouch"][0]["shared"],
        json!(true)
    );
    // Taken off the other, in one call.
    let answer = act(
        &mut h,
        json!({"op": "rebind", "action": "crouch", "key": "KeyC", "take": true}),
    );
    assert_eq!(answer["sent"].as_array().unwrap().len(), 2, "{answer}");
    assert!(conflicts(&mut h).is_empty());
    // A tap and a hold on one key are one press or the other: no clash, no mark.
    for (action, trigger) in [("reload", "tap"), ("hold_breath", "hold")] {
        ok(
            &mut h,
            "input.bind",
            json!({"action": action, "replace": true,
                   "binding": {"input": "KeyJ", "trigger": trigger}}),
        );
    }
    assert!(conflicts(&mut h).is_empty());
    assert_eq!(listed_row(&state(&mut h), "reload").get("clash"), None);
}

/// No two actions share an input in the controls the examples ship; in a game with keys of its
/// own for a car, none of the game's is on one of the driver's seat either.
#[test]
fn the_examples_controls_have_no_clash() {
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut found = Vec::new();
    let mut folders: Vec<_> = std::fs::read_dir(&examples)
        .unwrap()
        .map(|e| e.unwrap().path())
        .flat_map(|p| [p.join("project"), p])
        .filter(|p| p.join("controls.json").is_file())
        .collect();
    folders.sort();
    assert!(folders.len() >= 10, "{folders:?}");
    for folder in folders {
        let text = std::fs::read_to_string(folder.join("controls.json")).unwrap();
        let mut map = gamecraft_engine::controls::ActionMap::defaults();
        map.set_pack(gamecraft_engine::controls::Layer::parse(&text).unwrap());
        if text.contains("\"throttle\"") {
            let mut seated = map.clone();
            gamecraft_engine::controls::install_driving(&mut seated, true);
            let shared = seated.clashes();
            assert!(
                shared.is_empty(),
                "{} driving: {shared:?}",
                folder.display()
            );
        }
        for conflict in map.conflicts() {
            let name = folder
                .strip_prefix(&examples)
                .unwrap()
                .display()
                .to_string();
            let conflict = conflict.to_json();
            let actions: Vec<_> = conflict["actions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["action"].as_str().unwrap())
                .collect();
            let input = conflict["input"].as_str().unwrap();
            found.push(format!("{name}: {input} is {}", actions.join(" and ")));
        }
    }
    assert_eq!(found, Vec::<String>::new());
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

/// `restart` with `then`: the commands run on the new world, so a start menu that opens on a
/// variable they set is not open after it; a plain `restart` opens it. A command that changes no
/// world is refused before anything restarts, and `menu.check` names it.
#[test]
fn a_restart_runs_its_commands_on_the_new_world() {
    let start = json!({"gamecraft_menu": 1, "id": "start", "pause": true,
        "opens": {"var": "phase", "op": "==", "value": 0},
        "screens": [{"id": "main", "title": "T", "columns": [{"items": [
            {"kind": "button", "id": "play", "text": "Play",
             "act": {"op": "command", "command": "var.set",
                     "params": {"name": "phase", "value": 1}}}]}]}]});
    let mut catalog = gameover_screen_menu();
    catalog.add_pack(
        "own",
        &[std::sync::Arc::new(
            gamecraft_project::menu::Menu::parse(&start.to_string(), "own/menus/start.json")
                .unwrap(),
        )],
    );
    let mut h = host();
    h.session_mut().set_menus(catalog);
    ok(&mut h, "var.set", json!({"name": "phase", "value": 0}));
    let document = h.session().document().clone();
    let play_again = json!({"op": "restart", "then": [
        {"command": "var.set", "params": {"name": "phase", "value": 1}},
        {"command": "var.set", "params": {"name": "level", "value": 3}}]});
    let over = |h: &mut Host| {
        ok(h, "var.set", json!({"name": "phase", "value": 2}));
        assert_eq!(h.session().open_menu(), Some(("gameover", "main")));
    };
    ok(&mut h, "sim.start", json!({}));
    over(&mut h);
    let answer = act(&mut h, play_again.clone());
    let sent: Vec<(Value, Value)> = answer["sent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["command"].clone(), s["ok"].clone()))
        .collect();
    assert_eq!(
        sent,
        ["sim.stop", "sim.start", "var.set", "var.set"].map(|c| (json!(c), json!(true))),
        "{answer}"
    );
    assert_eq!(h.session().open_menu(), None, "straight into play");
    let vars = json!(h.session().current_world().vars);
    assert_eq!(
        (&vars["phase"], &vars["level"]),
        (&json!(1.0), &json!(3.0)),
        "{vars}"
    );
    assert_eq!(ok(&mut h, "sim.state", json!({}))["tick"], json!(0));
    assert!(
        *h.session().document() == document,
        "the document is as it was"
    );
    // Without commands it is the way to the start menu.
    over(&mut h);
    act(&mut h, json!({"op": "restart"}));
    assert_eq!(h.session().open_menu(), Some(("start", "main")));
    // A refused one: the new world stays at its start menu, which says why.
    act(
        &mut h,
        json!({"op": "command", "command": "var.set",
                       "params": {"name": "phase", "value": 1}}),
    );
    over(&mut h);
    let answer = act(
        &mut h,
        json!({"op": "restart", "then": [
        {"command": "entity.remove", "params": {"id": "Nobody"}},
        {"command": "var.set", "params": {"name": "phase", "value": 1}}]}),
    );
    assert_eq!(answer["sent"].as_array().unwrap().len(), 3, "{answer}");
    assert_eq!(answer["sent"][2]["ok"], json!(false), "{answer}");
    let shown = state(&mut h);
    assert_eq!(shown["menu"], json!("start"));
    assert!(shown["refusal"].to_string().contains("Nobody"), "{shown}");
    // No restart for a command that changes no world.
    let wrong = json!({"op": "restart", "then": [{"command": "sim.stop"}]});
    let why = h.execute("ui.act", &wrong).unwrap_err();
    assert!(
        why.contains("then[0].command") && why.contains("sim.stop"),
        "{why}"
    );
    assert!(h.session().is_playing());
    let menu = json!({"gamecraft_menu": 1, "id": "again", "screens": [{"title": "T",
        "columns": [{"items": [
            {"kind": "button", "id": "good", "text": "A", "act": play_again},
            {"kind": "button", "id": "bad", "text": "B", "act": wrong}]}]}]});
    let checked = ok(&mut h, "menu.check", json!({"menu": menu}));
    let problems = checked["problems"].as_array().unwrap();
    assert_eq!(checked["ok"], json!(false), "{checked}");
    assert!(
        problems
            .iter()
            .any(|p| p.as_str().unwrap().contains("items[1].act.then[0].command")),
        "{checked}"
    );
    assert!(!checked.to_string().contains("items[0].act"), "{checked}");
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

/// A project whose pack declares one action (`again`, Enter) and whose world has two
/// characters on flat ground: Scout first.
fn pressing_host(dir: &TempDir) -> Host {
    let mut h = host_in(dir);
    ok(&mut h, "file.new", json!({"name": "Press", "seed": 3}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "press", "id": "press", "name": "Press"}),
    );
    fs::write(
        dir.path().join("press").join("controls.json"),
        r#"{"gamecraft_controls": 1, "actions": [{"name": "again", "kind": "button", "label": "Again",
        "bindings": [{"input": "Enter"}]}]}"#,
    )
    .unwrap();
    let opened = ok(&mut h, "project.open", json!({"path": "press"}));
    assert_eq!(opened["warnings"], json!([]), "{opened}");
    for (name, x) in [("Scout", 0.0), ("Guide", 3.0)] {
        ok(
            &mut h,
            "entity.add",
            json!({"name": name, "position": [x, 0.0, 0.0], "components": [{"type": "character"}]}),
        );
    }
    ok(&mut h, "sim.start", json!({}));
    h
}

/// The actions on for the character `name` in `sim.state`.
fn actions_of(h: &mut Host, name: &str) -> Value {
    let state = ok(h, "sim.state", json!({}));
    let some = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {state}"))
        .clone();
    some.get("actions").cloned().unwrap_or(Value::Null)
}

#[test]
fn a_press_button_turns_a_declared_action_on_in_the_record_of_the_player() {
    let dir = TempDir::new("menu-press");
    let mut h = pressing_host(&dir);
    h.session_mut().set_menus(command_menu("x", "view.set"));
    ok(&mut h, "ui.open", json!({"menu": "x"}));
    let ids = ok(&mut h, "world.inspect", json!({"entities": true}));
    let id = |name: &str| {
        ids["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .unwrap()["id"]
            .clone()
    };
    let (scout, guide) = (id("Scout"), id("Guide"));
    // For the window's own character when the button names none: the first character of the
    // world; the record carries the action as a tap of its key makes it.
    let answer = act(&mut h, json!({"op": "press", "action": "again"}));
    assert_eq!(answer["sent"][0]["command"], json!("sim.input"), "{answer}");
    assert_eq!(
        answer["sent"][0]["ok"],
        json!(true),
        "{}",
        answer["sent"][0]["error"]
    );
    assert_eq!(answer["sent"][0]["params"]["entity"], scout);
    assert_eq!(
        answer["sent"][0]["params"]["actions"],
        json!({"again": true})
    );
    assert_eq!(answer["refusal"], Value::Null, "{answer}");
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    assert_eq!(actions_of(&mut h, "Scout"), json!({"again": 1.0}));
    assert_eq!(actions_of(&mut h, "Guide"), Value::Null);
    // Named, by name or by id: the other character.
    for who in [json!("Guide"), guide.clone()] {
        let answer = act(
            &mut h,
            json!({"op": "press", "action": "again", "for": who}),
        );
        assert_eq!(answer["sent"][0]["params"]["entity"], guide, "{who}");
        assert_eq!(answer["refusal"], Value::Null);
    }
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    assert_eq!(actions_of(&mut h, "Guide"), json!({"again": 1.0}));
    // The window's next record replaces the set, as every record does: its press is a tick.
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Scout", "actions": {}}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    assert_eq!(actions_of(&mut h, "Scout"), Value::Null);
    assert_eq!(actions_of(&mut h, "Guide"), json!({"again": 1.0}));
    // An action nobody declared is an error naming it; nothing is sent.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "press", "action": "nobody_declared_this"}),
    );
    assert!(
        e.contains("`action`") && e.contains("unknown action `nobody_declared_this`"),
        "{e}"
    );
    assert_eq!(actions_of(&mut h, "Guide"), json!({"again": 1.0}));
    // A character that is not one, and an id that is not whole, name the parameter.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "press", "action": "again", "for": "Nobody"}),
    );
    assert!(e.contains("`for`") && e.contains("Nobody"), "{e}");
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "press", "action": "again", "for": 2.5}),
    );
    assert!(e.contains("`for`") && e.contains("2.5"), "{e}");
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "press", "action": "Rematch"}),
    );
    assert!(e.contains("`action` is \"Rematch\""), "{e}");
    let e = err(&mut h, "ui.act", json!({"op": "press"}));
    assert!(e.contains("`action` is needed"), "{e}");
}

/// A menu with two text fields and a button for each that reads its field.
fn lobby_menu() -> gamecraft_project::menu::Catalog {
    let text = json!({"gamecraft_menu": 1, "id": "lobby", "screens": [{
        "id": "main", "title": "Lobby", "columns": [{"items": [
            {"kind": "field", "id": "name", "label": "Your name", "value": "Liese",
             "max_chars": 8},
            {"kind": "field", "id": "count", "value": "3"},
            {"kind": "button", "id": "go", "text": "Go",
             "act": {"op": "command", "command": "var.set",
                     "params": {"name": "player", "value": {"bind": "field.name"}}}},
            {"kind": "button", "id": "add", "text": "Add",
             "act": {"op": "command", "command": "var.set",
                     "params": {"name": "score", "add": {"bind": "field.count"}}}}
        ]}], "foot": {"refusal": true, "items": []}
    }]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "pack",
        &[std::sync::Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "pack/menus/lobby.json").unwrap(),
        )],
    );
    catalog
}

/// A text field of a data menu (`docs/design/ui.md`, *A text field*; 2026-12-20): `ui.act`
/// with `type` sets it and `focus` picks it, `ui.state` shows its value and the focus, a
/// wrong item or a control character is an error naming the parameter, a value past the
/// field's cap is refused, any other operation leaves the field, and a `command` button
/// reads the field through `{"bind": "field.<id>"}`: its text, or the number its parameter
/// takes.
#[test]
fn a_text_field_is_set_by_ui_act_shown_by_ui_state_and_read_by_a_command_button() {
    let mut h = host();
    h.session_mut().set_menus(lobby_menu());
    // No menu open: `ui.act` is the inventory screen's, as it is for every operation of a
    // menu then (`pause_menu.rs`): the ops are refused, naming `op` and the screen's own.
    for (bad, op) in [
        (json!({"op": "type", "field": "name", "value": "x"}), "type"),
        (json!({"op": "focus", "field": "name"}), "focus"),
    ] {
        let e = err(&mut h, "ui.act", bad.clone());
        assert!(
            e.contains("`op`") && e.contains(op) && e.contains("take_all"),
            "{bad}: {e}"
        );
    }
    ok(&mut h, "ui.open", json!({"menu": "lobby"}));
    let shown = state(&mut h);
    assert_eq!(shown["focus"], Value::Null);
    assert_eq!(
        shown["columns"][0][0]["rows"][0]["text"],
        json!("Liese"),
        "the file's default"
    );
    assert_eq!(shown["columns"][0][0]["max_chars"], json!(8));
    assert_eq!(shown["columns"][0][0]["placeholder"], Value::Null);
    // Typed: the whole value, shown by ui.state; nothing is sent.
    let answer = act(
        &mut h,
        json!({"op": "type", "field": "name", "value": "Senne"}),
    );
    assert_eq!(answer["sent"], json!([]));
    assert_eq!(answer["columns"][0][0]["rows"][0]["text"], json!("Senne"));
    assert_eq!(answer["focus"], Value::Null);
    // Focused, and the errors that name the item.
    let answer = act(&mut h, json!({"op": "focus", "field": "name"}));
    assert_eq!(answer["focus"], json!("name"));
    for bad in [
        json!({"op": "focus", "field": "nope"}),
        json!({"op": "type", "field": "nope", "value": "x"}),
    ] {
        let e = err(&mut h, "ui.act", bad.clone());
        assert!(
            e.contains("`field`")
                && e.contains("nope")
                && e.contains("the text fields of the screen are name, count"),
            "{e}"
        );
    }
    assert_eq!(
        state(&mut h)["focus"],
        json!("name"),
        "a refused op changes nothing"
    );
    // Past the cap: refused, and the value stays.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "type", "field": "name", "value": "123456789"}),
    );
    assert!(
        e.contains("`value`") && e.contains("9 characters") && e.contains("at most 8"),
        "{e}"
    );
    assert_eq!(
        state(&mut h)["columns"][0][0]["rows"][0]["text"],
        json!("Senne")
    );
    // A control character is refused by the op itself, wherever a menu is.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "type", "field": "name", "value": "a\u{b}b"}),
    );
    assert!(
        e.contains("`value`") && e.contains("control character") && e.contains("U+000B"),
        "{e}"
    );
    for bad in [
        json!({"op": "type", "field": "name", "value": 3}),
        json!({"op": "type", "field": "name"}),
        json!({"op": "type", "field": "a b", "value": "x"}),
        json!({"op": "focus", "field": "a b"}),
        json!({"op": "focus", "field": 7}),
    ] {
        let e = err(&mut h, "ui.act", bad.clone());
        assert!(e.contains("`value`") || e.contains("`field`"), "{bad}: {e}");
    }
    // The scroll leaves the focus; `focus` with no item leaves the field.
    act(&mut h, json!({"op": "scroll", "by": 0}));
    assert_eq!(state(&mut h)["focus"], json!("name"));
    let answer = act(&mut h, json!({"op": "focus"}));
    assert_eq!(answer["focus"], Value::Null);
    // Opened again, the screen is at rest: the default again.
    act(&mut h, json!({"op": "back"}));
    ok(&mut h, "ui.open", json!({"menu": "lobby"}));
    assert_eq!(
        state(&mut h)["columns"][0][0]["rows"][0]["text"],
        json!("Liese")
    );
    // A command button reads the field: the text for a parameter that takes any value, a
    // number for one that takes a number.
    act(
        &mut h,
        json!({"op": "type", "field": "name", "value": "Liese M"}),
    );
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "var.set",
               "params": {"name": "player", "value": {"bind": "field.name"}}}),
    );
    assert_eq!(
        answer["sent"][0]["params"],
        json!({"name": "player", "value": "Liese M"}),
        "{answer}"
    );
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "var.set",
               "params": {"name": "score", "add": {"bind": "field.count"}}}),
    );
    assert_eq!(
        answer["sent"][0]["params"],
        json!({"name": "score", "add": 3}),
        "{answer}"
    );
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    // A text that is not the number the parameter takes: the error names the parameter.
    act(
        &mut h,
        json!({"op": "type", "field": "count", "value": "loud"}),
    );
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "command", "command": "var.set",
               "params": {"name": "score", "add": {"bind": "field.count"}}}),
    );
    assert!(
        e.contains("`add`")
            && e.contains("loud")
            && e.contains("not a number")
            && e.contains("\"count\""),
        "{e}"
    );
    // A bind of another store is the command's to read, not the field's.
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "var.set",
               "params": {"name": "player", "value": {"bind": "var.score"}}}),
    );
    assert_eq!(
        answer["sent"][0]["params"]["value"],
        json!({"bind": "var.score"}),
        "{answer}"
    );
    // Any other operation leaves the field it typed into.
    act(&mut h, json!({"op": "focus", "field": "name"}));
    act(&mut h, json!({"op": "back"}));
    assert!(matches!(state(&mut h)["open"], Value::Bool(false)));
}
