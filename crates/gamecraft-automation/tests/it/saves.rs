//! Saves by slot, on the host's side (`docs/design/save.md`): `sim.save` and `sim.load` with a
//! `slot`, `sim.saves`, and a data menu whose Save button, Load button and `saves` item send
//! them. An empty slot, a bad name and a broken save are refused naming `slot`, and the refusal
//! is the menu's and the JSON reply's.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, err, host, host_in, ok};
use gamecraft_automation::Host;
use gamecraft_automation::saves::MemorySlots;
use serde_json::{Value, json};

/// A pack's menu, as data: a Save button and a Load button (each a `command` with its slot),
/// and under them the list of the saves to pick from; Back in the foot.
fn save_menu() -> gamecraft_project::menu::Catalog {
    let text = json!({"gamecraft_menu": 1, "id": "saves", "screens": [{
        "id": "main", "title": "Saved games", "columns": [{"items": [
            {"kind": "button", "id": "save", "text": "Save in slot 1",
             "act": {"op": "command", "command": "sim.save", "params": {"slot": "1"}}},
            {"kind": "button", "id": "load", "text": "Load slot 1",
             "act": {"op": "command", "command": "sim.load", "params": {"slot": "1"}}},
            {"kind": "saves", "id": "list", "heading": "Saved games", "max_rows": 4}
        ]}], "foot": {"refusal": true, "items": [
            {"kind": "button", "id": "back", "text": "Back", "act": {"op": "back"}}
        ]}
    }]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "pack",
        &[std::sync::Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "pack/menus/saves.json").unwrap(),
        )],
    );
    catalog
}

/// A host keeping its saves in memory, the menu open, the game playing.
fn playing() -> Host {
    let mut h = host();
    h.set_saves(Box::new(MemorySlots::new()));
    h.session_mut().set_menus(save_menu());
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 60}));
    ok(&mut h, "ui.open", json!({"menu": "saves"}));
    h
}

fn act(h: &mut Host, params: Value) -> Value {
    ok(h, "ui.act", params)
}

fn state(h: &mut Host) -> Value {
    ok(h, "ui.state", json!({}))
}

fn hash(h: &mut Host) -> Value {
    ok(h, "sim.state", json!({}))["hash"].clone()
}

/// The `saves` item of the open menu, as `ui.state` lists it.
fn list(h: &mut Host) -> Value {
    let shown = state(h);
    shown["columns"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c.as_array().unwrap().iter())
        .find(|e| e["id"] == "list")
        .cloned()
        .unwrap_or_else(|| panic!("{shown}"))
}

/// The ticks of a state that goes on while the menu is open.
fn on(h: &mut Host, ticks: u64) {
    ok(h, "sim.step", json!({"ticks": ticks}));
}

#[test]
fn a_data_menu_s_save_button_writes_a_slot_its_load_button_brings_the_same_state_back() {
    let mut h = playing();
    // Nothing is saved yet: the list says so in the words of the menu.
    let none = list(&mut h);
    assert_eq!(none["kind"], json!("saves"));
    assert_eq!(none["rows"].as_array().unwrap().len(), 1, "{none}");
    assert_eq!(none["rows"][0]["id"], json!("none"));
    assert_eq!(none["rows"][0]["text"], json!("No saved games yet"));
    assert_eq!(
        none["rows"][0]["act"],
        Value::Null,
        "the words send nothing"
    );
    assert_eq!(ok(&mut h, "sim.saves", json!({})), json!({"saves": []}));
    // The Save button: its command is sent with its slot, and the answer names the slot.
    let saved_hash = hash(&mut h);
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "sim.save", "params": {"slot": "1"}}),
    );
    assert_eq!(answer["refusal"], Value::Null, "{answer}");
    assert_eq!(answer["sent"][0]["command"], json!("sim.save"));
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    assert_eq!(answer["sent"][0]["params"], json!({"slot": "1"}));
    assert_eq!(
        answer["sent"][0]["result"],
        json!({"slot": "1", "tick": 60, "hash": saved_hash}),
        "{answer}"
    );
    // The list shows it from then on, in the answer of the click itself: the slot, when it
    // was written, the game's progress, and the click of the row loads the slot.
    let saves = ok(&mut h, "sim.saves", json!({}));
    assert_eq!(saves["saves"].as_array().unwrap().len(), 1, "{saves}");
    assert_eq!(saves["saves"][0]["slot"], json!("1"));
    assert_eq!(saves["saves"][0]["tick"], json!(60));
    assert_eq!(saves["saves"][0]["hash"], saved_hash);
    assert!(
        saves["saves"][0]["saved_at"].is_i64(),
        "the host tells when: {saves}"
    );
    let shown = list(&mut h);
    let rows = shown["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{shown}");
    assert_eq!(rows[0]["id"], json!("1"));
    assert_eq!(rows[0]["act"]["command"], json!("sim.load"));
    assert_eq!(rows[0]["act"]["params"], json!({"slot": "1"}));
    let when = gamecraft_project::menu::civil_utc(saves["saves"][0]["saved_at"].as_i64().unwrap());
    assert_eq!(rows[0]["text"], json!(format!("1 — {when}")), "{shown}");
    // The game goes on under the menu; the Load button brings the saved tick and its hash back.
    on(&mut h, 90);
    assert_ne!(hash(&mut h), saved_hash, "the game went on");
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "sim.load", "params": {"slot": "1"}}),
    );
    assert_eq!(answer["refusal"], Value::Null, "{answer}");
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    assert_eq!(
        answer["sent"][0]["result"],
        json!({"tick": 60, "hash": saved_hash}),
        "{answer}"
    );
    assert_eq!(hash(&mut h), saved_hash);
    assert!(h.session().menu_open(), "the menu stays open over the game");
    // A row of the list sends the same: `ui.act` takes the row's own operation.
    on(&mut h, 5);
    let row = rows[0]["act"].clone();
    let answer = act(&mut h, row);
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    assert_eq!(hash(&mut h), saved_hash);
    // The direct commands answer the same, and a save replaces what its slot held.
    let written = ok(&mut h, "sim.save", json!({"slot": "1"}));
    assert_eq!(written["tick"], json!(60));
    ok(&mut h, "sim.save", json!({"slot": "2"}));
    let saves = ok(&mut h, "sim.saves", json!({}));
    let slots: Vec<&str> = saves["saves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["slot"].as_str().unwrap())
        .collect();
    assert_eq!(slots, ["2", "1"], "the latest written first: {saves}");
    let loaded = ok(&mut h, "sim.load", json!({"slot": "2"}));
    assert_eq!(loaded["hash"], saved_hash);
}

#[test]
fn a_slot_that_is_empty_bad_or_broken_is_refused_naming_slot_as_the_menu_s_and_the_json_s() {
    let mut h = playing();
    // An empty slot: the error names the parameter, the slot, and what to do.
    let e = err(&mut h, "sim.load", json!({"slot": "9"}));
    assert!(e.starts_with("sim.load:"), "{e}");
    assert!(
        e.contains("`slot`") && e.contains("\"9\"") && e.contains("sim.save"),
        "{e}"
    );
    // Through the menu's Load button: the command's error is the menu's refusal, in JSON.
    let answer = act(
        &mut h,
        json!({"op": "command", "command": "sim.load", "params": {"slot": "9"}}),
    );
    assert_eq!(answer["sent"][0]["ok"], json!(false), "{answer}");
    assert!(answer["refusal"].is_string(), "{answer}");
    assert!(
        answer["refusal"]
            .as_str()
            .unwrap()
            .contains("`slot` is \"9\""),
        "{answer}"
    );
    assert_eq!(answer["open"], json!(true), "the menu stays to show it");
    // With one saved, the empty slot's error names the slots that hold one.
    ok(&mut h, "sim.save", json!({"slot": "1"}));
    let e = err(&mut h, "sim.load", json!({"slot": "9"}));
    assert!(e.contains("`slot`") && e.contains("are `1`"), "{e}");
    // A name that is no slot's: the parameter, the name and what a name is.
    let e = err(&mut h, "sim.save", json!({"slot": "../escape"}));
    assert!(
        e.starts_with("sim.save:") && e.contains("`slot` is \"../escape\""),
        "{e}"
    );
    // A parameter that is not a string, one there is not, and two ways at once.
    let e = err(&mut h, "sim.save", json!({"slot": 1}));
    assert!(e.contains("`slot`"), "{e}");
    let e = err(&mut h, "sim.save", json!({"slot": "1", "slots": "1"}));
    assert!(e.contains("`slots`"), "{e}");
    let e = err(&mut h, "sim.save", json!({"slot": "1", "path": "a.json"}));
    assert!(e.contains("`slot`") && e.contains("`path`"), "{e}");
    let e = err(
        &mut h,
        "sim.load",
        json!({"slot": "1", "save": {"tick": 0}}),
    );
    assert!(e.contains("`slot`") && e.contains("`save`"), "{e}");
    // Saving while nothing plays is the engine's refusal, by slot as by value.
    ok(&mut h, "sim.stop", json!({}));
    let e = err(&mut h, "sim.save", json!({"slot": "3"}));
    assert!(e.starts_with("sim.save:"), "{e}");
}

#[test]
fn a_host_s_folder_of_saves_lists_the_saved_games_newest_first_and_leaves_the_rest_out() {
    // A host with a write root and no store keeps its saves under the write root.
    let dir = TempDir::new("slots");
    let mut h = host_in(&dir);
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 3}));
    ok(&mut h, "sim.save", json!({"slot": "1"}));
    ok(&mut h, "sim.step", json!({"ticks": 4}));
    ok(&mut h, "sim.save", json!({"slot": "2"}));
    assert!(dir.join("saves").join("1.json").is_file());
    assert!(dir.join("saves").join("2.json").is_file());
    let saves = ok(&mut h, "sim.saves", json!({}));
    let slots: Vec<&str> = saves["saves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["slot"].as_str().unwrap())
        .collect();
    assert_eq!(slots, ["2", "1"], "{saves}");
    assert_eq!(saves["saves"][1]["tick"], json!(3));
    assert_eq!(saves["saves"][0]["tick"], json!(7));
    assert!(
        saves["saves"][0]["saved_at"].is_i64(),
        "the file's time: {saves}"
    );
    // A file that is no checkpoint, or a save that is cut, is left out of the list; loaded by
    // its slot, each is refused naming it.
    std::fs::write(dir.join("saves").join("notes.json"), "[1, 2, 3]").unwrap();
    let whole = std::fs::read_to_string(dir.join("saves").join("2.json")).unwrap();
    std::fs::write(
        dir.join("saves").join("3.json"),
        whole.chars().take(whole.len() / 2).collect::<String>(),
    )
    .unwrap();
    let saves = ok(&mut h, "sim.saves", json!({}));
    let slots: Vec<&str> = saves["saves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["slot"].as_str().unwrap())
        .collect();
    assert_eq!(slots, ["2", "1"], "{saves}");
    let e = err(&mut h, "sim.load", json!({"slot": "3"}));
    assert!(
        e.starts_with("sim.load:") && e.contains("slot `3`"),
        "the broken save by its slot: {e}"
    );
    let e = err(&mut h, "sim.load", json!({"slot": "notes"}));
    assert!(
        e.contains("slot `notes`") && e.contains("broken"),
        "a file that is no checkpoint: {e}"
    );
    // A host that keeps no saves by slot has none to show, and a save by slot says so
    // there, and what to give.
    let mut bare = host();
    let listed = ok(&mut bare, "sim.saves", json!({}));
    assert_eq!(listed, json!({"saves": []}), "{listed}");
    ok(&mut bare, "sim.start", json!({}));
    let e = err(&mut bare, "sim.save", json!({"slot": "1"}));
    assert!(e.starts_with("sim.save:") && e.contains("`path`"), "{e}");
}
