//! The save root (`docs/design/save.md`, *The save root*): the relative `path` of `sim.save`,
//! `sim.load` and `sim.saves` lies in one folder, whichever host asks: the open project's
//! `saves/<world>/`, else a folder of the user's data for the open world; an exported game's
//! window names its own. An absolute path is where it was.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, err, host_in, ok};
use gamecraft_automation::saves::{game_root, user_root};
use serde_json::{Value, json};
use std::path::Path;

/// The paths of the saves `sim.saves` lists, in its order.
fn listed(h: &mut gamecraft_automation::Host) -> (Value, Vec<String>) {
    let reply = ok(h, "sim.saves", json!({}));
    let paths = reply
        .get("saves")
        .and_then(Value::as_array)
        .expect("saves is an array")
        .iter()
        .map(|save| {
            save.get("path")
                .and_then(Value::as_str)
                .expect("a path")
                .to_owned()
        })
        .collect();
    (reply.get("root").cloned().expect("root"), paths)
}

fn text(path: &Path) -> String {
    path.display().to_string()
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

    // Listed by its path in the root, sorted; the `.gitignore` is no save.
    ok(&mut h, "sim.save", json!({"path": "a.json"}));
    std::fs::write(root.join("notes.txt"), "no save").unwrap();
    let (shown, paths) = listed(&mut h);
    assert_eq!(shown, json!(root));
    assert_eq!(paths, ["a.json", "runs/quick.json"]);
    let reply = ok(&mut h, "sim.saves", json!({}));
    assert_eq!(
        reply["saves"][0]["bytes"],
        std::fs::metadata(root.join("a.json")).unwrap().len() as u64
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
    let (_, paths) = listed(&mut h);
    assert_eq!(
        paths,
        ["a.json", "runs/quick.json"],
        "outside the root is not listed"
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
    assert!(file_root.join("of-the-file.json").exists());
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
    assert_eq!(listed(&mut h).1, ["quick-save.json"]);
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
    assert!(root.join("one.json").exists());
    ok(&mut h, "sim.load", json!({"path": "one.json"}));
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
