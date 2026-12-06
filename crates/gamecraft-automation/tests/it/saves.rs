//! Saves (`docs/design/save.md`): by slot and by relative path, in one folder, the **save
//! root**, whichever host asks: the open project's `saves/<world>/`, else a folder of the user's
//! data for the open world; an exported game's window names its own. `sim.saves` names the
//! folder and lists the slots. A data menu's Save button, Load button and `saves` item send the
//! commands. An empty slot, a bad name, a broken save, `..` and another extension are refused
//! naming the parameter, and the refusal is the menu's and the JSON reply's.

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
use gamecraft_automation::saves::{MemorySlots, game_root, user_root};
use serde_json::{Value, json};
use std::path::Path;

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
    // The store is no folder a person can open: `sim.saves` names none.
    assert_eq!(
        ok(&mut h, "sim.saves", json!({})),
        json!({"root": null, "saves": []})
    );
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

/// The save root `sim.saves` says, and the names of the slots it lists, in its order.
fn listed(h: &mut Host) -> (Value, Vec<String>) {
    let reply = ok(h, "sim.saves", json!({}));
    let slots = reply
        .get("saves")
        .and_then(Value::as_array)
        .expect("saves is an array")
        .iter()
        .map(|save| {
            save.get("slot")
                .and_then(Value::as_str)
                .expect("a slot")
                .to_owned()
        })
        .collect();
    (reply.get("root").cloned().expect("root"), slots)
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// The slots of a host that was given no store lie in its save root. Without a project that is
/// a folder of the user's data for the open world, which the test names so that nothing touches
/// the account's own.
fn host_with_data(dir: &TempDir) -> (Host, std::path::PathBuf) {
    let mut h = host_in(dir);
    let data = dir.join("data");
    h.set_data_dir(data.clone());
    let root = user_root(&data, &h.save_key());
    (h, root)
}

#[test]
fn a_host_s_save_root_lists_the_saved_games_newest_first_and_leaves_the_rest_out() {
    let dir = TempDir::new("slots");
    let (mut h, root) = host_with_data(&dir);
    assert_eq!(h.save_root(), Some(root.clone()));
    assert_eq!(
        listed(&mut h),
        (json!(root), vec![]),
        "nothing yet, and the root"
    );
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 3}));
    ok(&mut h, "sim.save", json!({"slot": "1"}));
    ok(&mut h, "sim.step", json!({"ticks": 4}));
    ok(&mut h, "sim.save", json!({"slot": "2"}));
    assert!(root.join("1.json").is_file());
    assert!(root.join("2.json").is_file());
    assert!(
        !dir.join("saves").exists() && !dir.join("1.json").exists(),
        "not the write root: the save root"
    );
    let saves = ok(&mut h, "sim.saves", json!({}));
    assert_eq!(saves["root"], json!(root), "{saves}");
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
    std::fs::write(root.join("notes.json"), "[1, 2, 3]").unwrap();
    let whole = std::fs::read_to_string(root.join("2.json")).unwrap();
    std::fs::write(
        root.join("3.json"),
        whole.chars().take(whole.len() / 2).collect::<String>(),
    )
    .unwrap();
    let (_, slots) = listed(&mut h);
    assert_eq!(slots, ["2", "1"], "{slots:?}");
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
    // The same file by its path: a slot is a plain name in the save root.
    ok(&mut h, "sim.step", json!({"ticks": 5}));
    let loaded = ok(&mut h, "sim.load", json!({"path": "1.json"}));
    assert_eq!(loaded["tick"], json!(3), "{loaded}");
    // A host that was given no store and knows no folder of the user's data with no project
    // open keeps none by slot where nothing names that folder: in the page. Natively the
    // platform's own data folder is the rule, as it is for a relative path.
    let mut bare = host();
    assert!(bare.keeps_saves(), "a native host has a save root");
    bare.set_data_dir(dir.join("data-bare"));
    let (shown, slots) = listed(&mut bare);
    assert_ne!(shown, json!(root), "another data folder, another root");
    assert_eq!(slots, Vec::<String>::new());
    ok(&mut bare, "sim.start", json!({}));
    ok(&mut bare, "sim.save", json!({"slot": "1"}));
    assert!(
        std::path::PathBuf::from(shown.as_str().unwrap())
            .join("1.json")
            .is_file(),
        "{shown}"
    );
}

#[test]
fn a_project_saves_in_its_own_saves_folder_by_relative_path() {
    let dir = TempDir::new("save-root");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    let root = dir.path().join("game/saves/village");
    assert_eq!(h.save_root(), Some(root.clone()));
    assert_eq!(
        listed(&mut h),
        (json!(root), vec![]),
        "nothing yet, and the root"
    );

    // A subfolder is made; the project's `saves/` says git must ignore it.
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 3}));
    let saved = ok(&mut h, "sim.save", json!({"path": "runs/quick.json"}));
    assert_eq!(saved["tick"], json!(3));
    let bytes = std::fs::read(root.join("runs/quick.json")).unwrap();
    assert_eq!(saved["bytes"], json!(bytes.len()));
    assert!(
        std::fs::read_to_string(dir.path().join("game/saves/.gitignore"))
            .unwrap()
            .contains('*')
    );
    assert!(
        !dir.path().join("runs").exists(),
        "not the write root: the save root"
    );

    // A save of the root's own folder with a plain name is a slot, listed; a `.txt` file is
    // no save, and a subfolder's is no slot.
    ok(&mut h, "sim.save", json!({"path": "a.json"}));
    std::fs::write(root.join("notes.txt"), "no save").unwrap();
    let (shown, slots) = listed(&mut h);
    assert_eq!(shown, json!(root));
    assert_eq!(slots, ["a"], "runs/quick.json is no slot: a path loads it");
    let reply = ok(&mut h, "sim.saves", json!({}));
    assert_eq!(
        reply["saves"][0]["slot"],
        json!("a"),
        "a slot's row says its tick: {}",
        reply["saves"][0]
    );

    // `..` would leave the root: refused, naming `path`.
    let e = err(&mut h, "sim.save", json!({"path": "../out.json"}));
    assert!(
        e.starts_with("sim.save: ")
            && e.contains("`path`")
            && e.contains("..")
            && e.contains("save root"),
        "{e}"
    );
    assert!(!dir.path().join("out.json").exists());
    // Another extension is no save.
    let e = err(&mut h, "sim.save", json!({"path": "a.txt"}));
    assert!(e.contains("`path`") && e.contains(".json"), "{e}");
    // An existing file needs `overwrite`.
    let e = err(&mut h, "sim.save", json!({"path": "a.json"}));
    assert!(e.contains("overwrite"), "{e}");
    // A save made a second time with `overwrite` replaces it.
    ok(
        &mut h,
        "sim.save",
        json!({"path": "a.json", "overwrite": true}),
    );

    // Loaded from the same root, into the saved tick and hash.
    ok(&mut h, "sim.step", json!({"ticks": 5}));
    ok(&mut h, "sim.load", json!({"path": "runs/quick.json"}));
    let state = ok(&mut h, "sim.state", json!({}));
    assert_eq!(state["tick"], saved["tick"]);
    assert_eq!(state["hash"], saved["hash"]);
    // A file that is not there says so, naming `path`.
    let e = err(&mut h, "sim.load", json!({"path": "nope.json"}));
    assert!(
        e.starts_with("sim.load: ") && e.contains("`path`") && e.contains("nope.json"),
        "{e}"
    );
    let e = err(&mut h, "sim.load", json!({"path": "runs/none/a.json"}));
    assert!(e.contains("`path`") && e.contains("runs/none"), "{e}");

    // An absolute path is where it was: inside the write root, else refused naming `path`.
    let absolute = dir.path().join("elsewhere/abs.json");
    std::fs::create_dir_all(absolute.parent().unwrap()).unwrap();
    let saved_abs = ok(&mut h, "sim.save", json!({"path": text(&absolute)}));
    assert_eq!(saved_abs["tick"], json!(3));
    assert!(absolute.exists());
    let (_, slots) = listed(&mut h);
    assert_eq!(
        slots,
        ["a"],
        "outside the root is not listed, and `runs/quick.json` is no slot"
    );
    let e = err(
        &mut h,
        "sim.save",
        json!({"path": "/outside/of/every/root.json"}),
    );
    assert!(e.contains("`path`") && e.contains("outside"), "{e}");
    // `..` in an absolute path is refused too.
    let e = err(
        &mut h,
        "sim.save",
        json!({"path": format!("{}/../x.json", text(dir.path()))}),
    );
    assert!(e.contains("`path`") && e.contains(".."), "{e}");
}

/// A slot is `<slot>.json` of the save root, and a relative `path` names a file of the same
/// folder: the two doors lead to the same file, whichever the host asks first.
#[test]
fn a_slot_and_a_relative_path_name_the_same_file_in_the_save_root() {
    let dir = TempDir::new("save-one-root");
    let (mut h, root) = host_with_data(&dir);
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 3}));
    let by_slot = ok(&mut h, "sim.save", json!({"slot": "1"}));
    assert!(root.join("1.json").is_file(), "{}", root.display());
    assert!(
        !root.join(".gitignore").exists(),
        "no project: nothing for git"
    );
    // The same file by its path.
    ok(&mut h, "sim.step", json!({"ticks": 5}));
    let by_path = ok(&mut h, "sim.load", json!({"path": "1.json"}));
    assert_eq!(by_path["tick"], by_slot["tick"], "{by_path} / {by_slot}");
    assert_eq!(by_path["hash"], by_slot["hash"]);
    // A path save with a plain name is a slot from then on.
    ok(&mut h, "sim.step", json!({"ticks": 2}));
    let two_tick = ok(&mut h, "sim.state", json!({}))["tick"].clone();
    ok(&mut h, "sim.save", json!({"path": "two.json"}));
    let (shown, slots) = listed(&mut h);
    assert_eq!(shown, json!(root));
    let mut sorted = slots.clone();
    sorted.sort();
    assert_eq!(sorted, ["1", "two"], "{slots:?}");
    ok(&mut h, "sim.step", json!({"ticks": 7}));
    let loaded = ok(&mut h, "sim.load", json!({"slot": "two"}));
    assert_eq!(
        loaded["tick"], two_tick,
        "the slot is the file the path wrote"
    );
    // A save by slot replaces its file by path, and the other way round.
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    let again = ok(&mut h, "sim.save", json!({"slot": "two"}));
    let by_path = ok(&mut h, "sim.load", json!({"path": "two.json"}));
    assert_eq!(by_path["tick"], again["tick"], "{by_path} / {again}");
    // A slot is never a path: a name with a folder in it is refused naming `slot`, and the
    // save of a subfolder loads by its path only.
    let e = err(&mut h, "sim.save", json!({"slot": "runs/one"}));
    assert!(e.starts_with("sim.save:") && e.contains("`slot`"), "{e}");
    ok(&mut h, "sim.step", json!({"ticks": 4}));
    let three_tick = ok(&mut h, "sim.state", json!({}))["tick"].clone();
    ok(&mut h, "sim.save", json!({"path": "runs/three.json"}));
    let (_, slots) = listed(&mut h);
    let mut sorted = slots.clone();
    sorted.sort();
    assert_eq!(sorted, ["1", "two"], "{slots:?}");
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    ok(&mut h, "sim.load", json!({"path": "runs/three.json"}));
    assert_eq!(
        ok(&mut h, "sim.state", json!({}))["tick"],
        three_tick,
        "the save of the subfolder loaded"
    );
}

#[test]
fn a_world_that_is_no_project_saves_in_the_user_s_data_folder() {
    let dir = TempDir::new("save-user");
    let mut h = host_in(&dir);
    let data = dir.path().join("data");
    h.set_data_dir(data.clone());

    // A document without a source: a folder by its name and seed.
    ok(&mut h, "file.new", json!({"name": "Loose", "seed": 7}));
    let key = h.save_key();
    let root = user_root(&data, &key);
    assert_eq!(h.save_root(), Some(root.clone()));
    assert!(root.starts_with(data.join("gamecraft/saves/worlds")));
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.save", json!({"path": "one.json"}));
    assert!(root.join("one.json").exists());
    assert!(
        !data.join("gamecraft/saves/.gitignore").exists(),
        "no project: nothing for git"
    );
    // Another name or seed is another world; the same name and seed the same.
    assert_ne!(
        gamecraft_automation::save_key(&["document", "Loose", "8"]),
        key
    );
    assert_eq!(
        gamecraft_automation::save_key(&["document", "Loose", "7"]),
        key
    );
    let mut same = host_in(&dir);
    same.set_data_dir(data.clone());
    ok(&mut same, "file.new", json!({"name": "Loose", "seed": 7}));
    assert_eq!(same.save_root(), Some(root.clone()));

    // A world file: a folder by its path, and `sim.saves` says which.
    ok(&mut h, "sim.save", json!({"path": "two.json"}));
    ok(&mut h, "file.save", json!({"path": "w.gamecraft"}));
    ok(&mut h, "file.open", json!({"path": "w.gamecraft"}));
    let file_key = h.save_key();
    assert_ne!(file_key, key);
    let file_root = user_root(&data, &file_key);
    assert_eq!(h.save_root(), Some(file_root.clone()));
    ok(&mut h, "sim.start", json!({}));
    assert_eq!(listed(&mut h), (json!(file_root), vec![]));
    ok(&mut h, "sim.save", json!({"path": "of-the-file.json"}));
    assert!(file_root.join("of-the-file.json").is_file());
    assert!(root.join("one.json").exists() && !root.join("of-the-file.json").exists());
}

#[test]
fn an_exported_game_saves_under_its_id_not_in_its_bundle() {
    let dir = TempDir::new("save-game");
    let mut h = host_in(&dir);
    let data = dir.path().join("data");
    h.set_data_dir(data.clone());
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    // The window of an exported game names the root: the bundle it was started from may be
    // read-only, and the project's own folder is not written.
    let root = game_root(&data, "game", "village");
    h.set_save_root(Some(root.clone()));
    assert_eq!(h.save_root(), Some(root.clone()));
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.save", json!({"path": "quick-save.json"}));
    assert!(root.join("quick-save.json").exists());
    let (shown, slots) = listed(&mut h);
    assert_eq!(shown, json!(root));
    assert_eq!(slots, ["quick-save"]);
    // The slots of the store a host was not given lie there too: the same folder.
    ok(&mut h, "sim.save", json!({"slot": "quick"}));
    assert!(root.join("quick.json").is_file());
    let (_, slots) = listed(&mut h);
    let mut sorted = slots.clone();
    sorted.sort();
    assert_eq!(sorted, ["quick", "quick-save"], "{slots:?}");
    assert!(
        !dir.path().join("game/saves").exists(),
        "the bundle is not written"
    );

    // Without a named root the rule of what is open holds.
    h.set_save_root(None);
    assert_eq!(h.save_root(), Some(dir.path().join("game/saves/village")));
}

#[test]
fn a_relative_path_needs_no_write_root_but_an_absolute_one_does() {
    let dir = TempDir::new("save-bare");
    // A host with no read or write root at all: the save root is a folder of the user's data.
    let mut h = gamecraft_automation::Host::new(
        gamecraft_engine::example_world(),
        gamecraft_automation::Access::default(),
    );
    h.set_data_dir(dir.path().join("data"));
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.save", json!({"path": "one.json"}));
    let root = h.save_root().unwrap();
    assert!(root.join("one.json").is_file());
    ok(&mut h, "sim.load", json!({"path": "one.json"}));
    // A slot needs no write root either.
    ok(&mut h, "sim.save", json!({"slot": "1"}));
    assert!(root.join("1.json").is_file());
    // An absolute path is where it was: inside a write root, which this host has not.
    let e = err(
        &mut h,
        "sim.save",
        json!({"path": text(&dir.path().join("abs.json"))}),
    );
    assert!(e.contains("`path`") && e.contains("root"), "{e}");
    assert!(!dir.path().join("abs.json").exists());
    // Empty is no path.
    let e = err(&mut h, "sim.save", json!({"path": "  "}));
    assert!(e.contains("`path`") && e.contains("empty"), "{e}");
}
