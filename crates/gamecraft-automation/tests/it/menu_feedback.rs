//! A menu's feedback, on the host's side (`docs/design/ui.md`, *Feedback*; 2026-12-22): a
//! press of a row through `ui.act` with `activate` (busy while it waits, `settle` runs it),
//! a confirm dialog and its yes or no, the line under an item that failed, a disabled row, a
//! notice for a row with `done`, the selection the keys move (`nav`), the pointer (`hover`)
//! and the sound cues. Everything `ui.state` reports, as a window would see it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{err, host, host_with_pictures, ok};
use gamecraft_automation::Host;
use gamecraft_project::menu::{Catalog, Menu};
use serde_json::{Value, json};
use std::sync::Arc;

fn act(h: &mut Host, params: Value) -> Value {
    ok(h, "ui.act", params)
}

fn state(h: &mut Host) -> Value {
    ok(h, "ui.state", json!({}))
}

/// A menu of two columns: Save (a command that goes through, with a notice), Break (a
/// command that is refused), Wipe (asks first), Locked (disabled while `var.open` is not 1)
/// and a foot with Quit.
fn feedback_menu() -> Catalog {
    let text = json!({"gamecraft_menu": 1, "id": "work", "screens": [{
        "id": "main", "title": "Work", "columns": [
            {"items": [
                {"kind": "button", "id": "save", "text": "Save",
                 "act": {"op": "command", "command": "var.set", "params": {"name": "saved", "value": 1}},
                 "done": "Saved to slot 2"},
                {"kind": "button", "id": "break", "text": "Break",
                 "act": {"op": "command", "command": "hud.set", "params": {"profile": "nope"}}},
                {"kind": "button", "id": "wipe", "text": "Wipe",
                 "act": {"op": "command", "command": "var.set", "params": {"name": "wiped", "value": 1}},
                 "confirm": {"text": "Wipe everything?", "yes": "Wipe", "no": "Keep"}}
            ]},
            {"items": [
                {"kind": "button", "id": "locked", "text": "Locked",
                 "act": {"op": "command", "command": "var.set", "params": {"name": "in", "value": 1}},
                 "enabled": {"var": "open", "op": "==", "value": 1}},
                {"kind": "button", "id": "other", "text": "Other", "act": {"op": "resume"}}
            ]}
        ], "foot": {"refusal": true, "items": [
            {"kind": "button", "id": "quit", "text": "Quit", "act": {"op": "quit"}}
        ]}
    }]})
    .to_string();
    let mut catalog = Catalog::engine();
    catalog.add_pack(
        "pack",
        &[Arc::new(
            Menu::parse(&text, "pack/menus/work.json").unwrap(),
        )],
    );
    catalog
}

fn opened() -> Host {
    let mut h = host();
    h.session_mut().set_menus(feedback_menu());
    ok(&mut h, "ui.open", json!({"menu": "work"}));
    h
}

fn var(h: &mut Host, name: &str) -> Value {
    h.session()
        .current_world()
        .vars
        .get(name)
        .map_or(Value::Null, |v| v.to_json())
}

#[test]
fn a_deferred_press_is_busy_until_it_settles_and_refuses_a_second_press_meanwhile() {
    let mut h = opened();
    let answer = act(
        &mut h,
        json!({"op": "activate", "element": "save", "defer": true}),
    );
    assert_eq!(answer["busy"], json!({"element": "save", "row": 0}));
    assert_eq!(answer["sent"], json!([]), "nothing ran yet");
    assert_eq!(var(&mut h, "saved"), Value::Null);
    assert_eq!(state(&mut h)["busy"]["element"], json!("save"));
    // One press at a time: the second is refused with a sentence naming what runs.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "activate", "element": "break"}),
    );
    assert!(
        e.contains("`save` is still running") && e.contains("settle"),
        "{e}"
    );
    // settle runs it: the command went through, the busy row is gone, the notice came.
    let settled = act(&mut h, json!({"op": "settle"}));
    assert_eq!(settled["busy"], Value::Null);
    assert_eq!(settled["sent"][0]["command"], json!("var.set"));
    assert_eq!(settled["sent"][0]["ok"], json!(true));
    assert_eq!(var(&mut h, "saved"), json!(1.0));
    assert_eq!(settled["notice"]["text"], json!("Saved to slot 2"));
    assert_eq!(settled["notice"]["ok"], json!(true));
    let seq = settled["notice"]["seq"].as_u64().unwrap();
    // A settle with nothing waiting does nothing.
    assert_eq!(act(&mut h, json!({"op": "settle"}))["sent"], json!([]));
    // The next notice counts up.
    act(&mut h, json!({"op": "activate", "element": "save"}));
    assert_eq!(state(&mut h)["notice"]["seq"].as_u64(), Some(seq + 1));
    // The cues a window plays: the clicks and the notices.
    let cues = state(&mut h)["cues"].clone();
    let cues: Vec<&str> = cues
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        cues.contains(&"click") && cues.contains(&"notice"),
        "{cues:?}"
    );
    assert_eq!(h.session_mut().take_menu_cues().len(), cues.len());
    assert_eq!(state(&mut h)["cues"], json!([]), "taken once");
}

#[test]
fn a_row_that_asks_first_opens_its_confirm_and_only_its_yes_runs_it() {
    let mut h = opened();
    let answer = act(&mut h, json!({"op": "activate", "element": "wipe"}));
    assert_eq!(
        answer["confirm"],
        json!({"element": "wipe", "row": 0, "text": "Wipe everything?", "yes": "Wipe", "no": "Keep"})
    );
    assert_eq!(answer["sent"], json!([]));
    // While it is open nothing else is pressed.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "activate", "element": "save"}),
    );
    assert!(e.contains("confirm dialog is open"), "{e}");
    // No: closed, nothing ran.
    let no = act(&mut h, json!({"op": "confirm", "yes": false}));
    assert_eq!(no["confirm"], Value::Null);
    assert_eq!(var(&mut h, "wiped"), Value::Null);
    // Yes: it runs.
    act(&mut h, json!({"op": "activate", "element": "wipe"}));
    let yes = act(&mut h, json!({"op": "confirm", "yes": true}));
    assert_eq!(yes["confirm"], Value::Null);
    assert_eq!(yes["sent"][0]["ok"], json!(true));
    assert_eq!(var(&mut h, "wiped"), json!(1.0));
    // An answer with no dialog open names what opens one; `yes` is needed.
    let e = err(&mut h, "ui.act", json!({"op": "confirm", "yes": true}));
    assert!(e.contains("no confirm dialog is open"), "{e}");
    let e = err(&mut h, "ui.act", json!({"op": "confirm"}));
    assert!(e.contains("`yes`"), "{e}");
    // The engine's pause menu asks before Quit, in the engine's words.
    ok(&mut h, "ui.open", json!({"menu": "pause"}));
    let asked = act(&mut h, json!({"op": "activate", "element": "quit"}));
    assert!(
        asked["confirm"]["text"]
            .as_str()
            .unwrap()
            .starts_with("Quit the game?"),
        "{asked}"
    );
    assert_eq!(asked["confirm"]["yes"], json!("Yes"));
    assert_eq!(asked["quit"], json!(false), "not before the yes");
    let quit = act(&mut h, json!({"op": "confirm", "yes": true}));
    assert_eq!(quit["quit"], json!(true));
}

#[test]
fn a_press_that_fails_says_why_under_its_item_and_a_foot_s_in_the_refusal_line() {
    let mut h = opened();
    let answer = act(&mut h, json!({"op": "activate", "element": "break"}));
    assert_eq!(answer["result"]["element"], json!("break"));
    assert_eq!(answer["result"]["ok"], json!(false));
    let why = answer["result"]["text"].as_str().unwrap().to_string();
    assert!(why.contains("nope"), "the command's own sentence: {why}");
    // The line under the item, in the column, right after it.
    let column = answer["columns"][0].as_array().unwrap();
    let ids: Vec<&str> = column.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["save", "break", "break.result", "wipe"]);
    assert_eq!(column[2]["tone"], json!("error"));
    assert_eq!(column[2]["text"], json!(why));
    assert_eq!(
        answer["refusal"],
        json!(why),
        "the refusal is kept as before"
    );
    // A press that goes through clears it.
    let next = act(&mut h, json!({"op": "activate", "element": "save"}));
    assert_eq!(next["result"], Value::Null);
    assert_eq!(next["columns"][0].as_array().unwrap().len(), 3);
    // An element the screen lacks is an error naming the parameter and the elements there.
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "activate", "element": "nope"}),
    );
    assert!(
        e.contains("`element`") && e.contains("save") && e.contains("quit"),
        "{e}"
    );
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "activate", "element": "save", "row": 3}),
    );
    assert!(e.contains("`row` 3"), "{e}");
    let e = err(&mut h, "ui.act", json!({"op": "activate", "element": 4}));
    assert!(e.contains("`element`"), "{e}");
}

#[test]
fn a_disabled_row_is_drawn_so_and_its_press_is_refused_with_a_sentence() {
    let mut h = opened();
    let shown = state(&mut h);
    let locked = &shown["columns"][1][0];
    assert_eq!(locked["id"], json!("locked"));
    assert_eq!(locked["disabled"], json!(true));
    let answer = act(&mut h, json!({"op": "activate", "element": "locked"}));
    assert_eq!(answer["result"]["ok"], json!(false));
    assert_eq!(answer["result"]["text"], json!("Locked cannot be used now"));
    assert_eq!(answer["sent"], json!([]));
    assert_eq!(var(&mut h, "in"), Value::Null);
    // Once its condition holds it is pressed.
    ok(&mut h, "var.set", json!({"name": "open", "value": 1}));
    let shown = state(&mut h);
    assert!(
        shown["columns"][1][0].get("disabled").is_none(),
        "{}",
        shown["columns"][1][0]
    );
    act(&mut h, json!({"op": "activate", "element": "locked"}));
    assert_eq!(var(&mut h, "in"), json!(1.0));
}

#[test]
fn the_keys_move_the_selection_over_the_rows_and_enter_presses_the_selected_one() {
    let mut h = opened();
    // Nothing selected: Enter has no row.
    let e = err(&mut h, "ui.act", json!({"op": "activate"}));
    assert!(e.contains("no row is selected"), "{e}");
    let down = act(&mut h, json!({"op": "nav", "dir": "down"}));
    assert_eq!(
        down["selected"],
        json!({"element": "save", "row": 0}),
        "the first row"
    );
    act(&mut h, json!({"op": "nav", "dir": "down"}));
    assert_eq!(state(&mut h)["selected"]["element"], json!("break"));
    // Up from the first goes round to the column's last; the disabled row is passed by.
    act(&mut h, json!({"op": "nav", "dir": "up"}));
    act(&mut h, json!({"op": "nav", "dir": "up"}));
    assert_eq!(state(&mut h)["selected"]["element"], json!("wipe"));
    // Right: the other column, whose rows are Other and the foot's Quit.
    act(&mut h, json!({"op": "nav", "dir": "right"}));
    let at = state(&mut h)["selected"]["element"].clone();
    assert!(at == json!("other") || at == json!("quit"), "{at}");
    act(&mut h, json!({"op": "nav", "dir": "left"}));
    assert!(state(&mut h)["selected"]["element"].as_str().is_some());
    // Tab goes on in reading order over the columns and the foot.
    for _ in 0..8 {
        act(&mut h, json!({"op": "nav", "dir": "next"}));
    }
    assert!(state(&mut h)["selected"].is_object());
    // Enter presses the selected row: select Save and press it.
    act(&mut h, json!({"op": "nav", "dir": "left"}));
    while state(&mut h)["selected"]["element"] != json!("save") {
        act(&mut h, json!({"op": "nav", "dir": "down"}));
    }
    act(&mut h, json!({"op": "activate"}));
    assert_eq!(var(&mut h, "saved"), json!(1.0));
    // On a confirm dialog the keys go to its buttons, the safe one first.
    while state(&mut h)["selected"]["element"] != json!("wipe") {
        act(&mut h, json!({"op": "nav", "dir": "down"}));
    }
    act(&mut h, json!({"op": "activate"}));
    assert_eq!(state(&mut h)["selected"]["element"], json!("confirm_no"));
    act(&mut h, json!({"op": "nav", "dir": "prev"}));
    assert_eq!(state(&mut h)["selected"]["element"], json!("confirm_yes"));
    act(&mut h, json!({"op": "activate"}));
    assert_eq!(var(&mut h, "wiped"), json!(1.0));
    assert_eq!(
        state(&mut h)["selected"]["element"],
        json!("wipe"),
        "back on the row that asked"
    );
    let e = err(&mut h, "ui.act", json!({"op": "nav", "dir": "sideways"}));
    assert!(e.contains("`dir`") && e.contains("down"), "{e}");
}

#[test]
fn the_pointer_s_row_is_kept_and_a_new_one_plays_the_hover_cue_once() {
    let mut h = opened();
    h.session_mut().take_menu_cues();
    act(&mut h, json!({"op": "hover", "element": "save"}));
    act(&mut h, json!({"op": "hover", "element": "save"}));
    assert_eq!(state(&mut h)["hover"], json!({"element": "save", "row": 0}));
    assert_eq!(h.session_mut().take_menu_cues(), ["hover"]);
    act(&mut h, json!({"op": "hover"}));
    assert_eq!(state(&mut h)["hover"], Value::Null);
    assert!(h.session_mut().take_menu_cues().is_empty());
}

#[test]
fn a_button_s_act_may_not_be_an_operation_of_the_window() {
    for op in [
        json!({"op": "activate", "element": "x"}),
        json!({"op": "nav", "dir": "down"}),
        json!({"op": "settle"}),
        json!({"op": "confirm", "yes": true}),
    ] {
        let text = json!({"gamecraft_menu": 1, "id": "bad", "screens": [{
            "title": "Bad", "columns": [{"items": [
                {"kind": "button", "id": "loop", "text": "Loop", "act": op}
            ]}]
        }]})
        .to_string();
        let e = Menu::parse(&text, "pack/menus/bad.json")
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("pack/menus/bad.json")
                && e.contains("screens[0].columns[0].items[0].act.op"),
            "{e}"
        );
    }
}

#[test]
fn a_preview_draws_any_menu_in_a_state_and_a_wrong_state_names_its_field() {
    let (mut h, seen) = host_with_pictures(opened());
    ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "work", "menu_state": {
            "selected": "save", "hover": {"element": "break"}, "pressed": "quit",
            "busy": "save", "confirm": "wipe",
            "result": {"element": "break", "ok": false, "text": "It broke"},
            "notice": {"text": "Saved"}
        }}),
    );
    let request = seen.borrow().last().unwrap().request.clone();
    let menu = request.menu.as_ref().unwrap();
    assert_eq!(menu.view.selected.as_ref().unwrap().element, "save");
    assert_eq!(menu.view.hover.as_ref().unwrap().element, "break");
    assert_eq!(menu.view.busy.as_ref().unwrap().element, "save");
    assert_eq!(menu.view.confirm.as_ref().unwrap().text, "Wipe everything?");
    assert_eq!(menu.view.result.as_ref().unwrap().text, "It broke");
    assert!(menu.view.element("break.result").is_some());
    assert_eq!(menu.pressed.as_ref().unwrap().element, "quit");
    assert!(menu.notice);
    // The open menu itself is untouched by a preview.
    assert_eq!(state(&mut h)["busy"], Value::Null);
    let e = err(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "work", "menu_state": {"wobble": 1}}),
    );
    assert!(
        e.contains("`menu_state.wobble`") && e.contains("selected"),
        "{e}"
    );
    let e = err(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "work", "menu_state": {"result": {"ok": false}}}),
    );
    assert!(e.contains("`menu_state.result.element`"), "{e}");
}
