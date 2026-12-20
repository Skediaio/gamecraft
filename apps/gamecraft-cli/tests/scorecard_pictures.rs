//! The HUD demo's score card, the menu with the text fields (`docs/design/ui.md`, *A text
//! field*; 2026-12-20): the screen as its file gives it, a value set by command with the field
//! focused (its caret), a field left empty (its placeholder), and the same in Dutch at a text
//! size of 150 %. They need a GPU. Without an adapter these tests print one line and pass,
//! unless `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter into a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Copies a directory tree (`examples/hud-demo` into the server's read root).
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn example(name: &str) -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join(name)
}

/// Whether this machine can draw; prints why not, or fails when a GPU is required.
fn has_gpu(error: &str) -> bool {
    if error.contains("no GPU was found") {
        assert!(
            std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
            "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {error}"
        );
        println!("skipped: no GPU adapter on this machine");
        return false;
    }
    true
}

/// The HUD demo with its score card open, the game playing.
fn open(dir: &Temp) -> Server {
    let root = dir.0.display().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    );
    copy_tree(&example("hud-demo"), &dir.path("hud-demo"));
    s.ok("project.open", json!({"path": "hud-demo"}));
    s.ok("sim.start", json!({}));
    let shown = s.ok("ui.open", json!({"menu": "scorecard"}));
    assert_eq!(shown["menu"], json!("scorecard"), "{shown}");
    s
}

/// How many rows the open screen has, as `ui.state` lists them.
fn rows(state: &Value) -> u64 {
    state["columns"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c.as_array().unwrap())
        .map(|e| e["rows"].as_array().unwrap().len() as u64)
        .sum::<u64>()
        + state["foot"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["rows"].as_array().unwrap().len() as u64)
            .sum::<u64>()
}

#[test]
fn the_score_card_shows_its_text_fields() {
    let dir = Temp::new("scorecard-stills");
    let mut s = open(&dir);
    let still = |file: &str| json!({"width": 1280, "height": 720, "path": file, "ui": "scorecard"});
    // The screen as its file gives it: both defaults, nothing focused.
    let first = s.reply("view.render", still("defaults.png"));
    if first["ok"] != true && !has_gpu(first["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["result"]["problems"], json!([]), "{first}");
    assert_eq!(first["result"]["ui"]["menu"], json!("scorecard"), "{first}");
    let state = s.ok("ui.state", json!({}));
    assert_eq!(first["result"]["ui"]["drawn"].as_u64(), Some(rows(&state)));
    let field = |state: &Value, id: &str| {
        state["columns"][0]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap_or_else(|| panic!("no element {id}: {state}"))
            .clone()
    };
    assert_eq!(
        field(&state, "callsign")["rows"][0]["text"],
        json!("Shooter")
    );
    assert_eq!(field(&state, "callsign")["max_chars"], json!(16));
    assert_eq!(field(&state, "hits")["rows"][0]["text"], json!("1"));
    assert_eq!(state["focus"], Value::Null);
    // A value set by command, and the field focused: its caret is in the picture.
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "callsign", "value": "Raven"}),
    );
    s.ok("ui.act", json!({"op": "focus", "field": "callsign"}));
    let typed = s.ok("view.render", still("typed.png"));
    assert_eq!(typed["problems"], json!([]), "{typed}");
    assert_eq!(
        s.ok("ui.state", json!({}))["focus"],
        json!("callsign"),
        "the picture changed nothing"
    );
    // Left empty: the field shows its placeholder.
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "callsign", "value": ""}),
    );
    let empty = s.ok("view.render", still("empty.png"));
    assert_eq!(empty["problems"], json!([]), "{empty}");
    // In Dutch, at a text size of 150 %: the longer words still fit (no problem is reported).
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "callsign", "value": "Raven"}),
    );
    s.ok("ui.act", json!({"op": "language", "lang": "nl-BE"}));
    s.ok("ui.act", json!({"op": "text_size", "ui_scale": 1.5}));
    let dutch = s.ok("view.render", still("nl-150.png"));
    assert_eq!(dutch["problems"], json!([]), "{dutch}");
    // The buttons read the fields: the hits typed are added to the score.
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "hits", "value": "3"}),
    );
    let added = s.ok(
        "ui.act",
        json!({"op": "command", "command": "var.set",
               "params": {"name": "hits", "add": {"bind": "field.hits"}}}),
    );
    assert_eq!(added["sent"][0]["ok"], json!(true), "{added}");
    let hits = s.ok("world.inspect", json!({"entities": false}))["vars"]["hits"].clone();
    assert_eq!(hits.as_f64(), Some(3.0), "{hits}");
    assert!(s.finish());
    // The stills, for a person to look at: in `GAMECRAFT_OUT_DIR`, else the work's evidence
    // folder next to the checkout (outside git).
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/scorecard-evidence"),
        PathBuf::from,
    );
    if std::fs::create_dir_all(&out).is_ok() {
        for name in ["defaults", "typed", "empty", "nl-150"] {
            let _ = std::fs::copy(
                dir.path(&format!("{name}.png")),
                out.join(format!("{name}.png")),
            );
        }
    }
}
