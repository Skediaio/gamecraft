//! The host's project commands on real folders: `project.new`, `project.open`,
//! `project.save`, `project.export`, `project.info`, `pack.add_dependency`, `project.query`.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, err, host_in, ok};
use gamecraft_automation::{Host, Indexer, ProjectIndex};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Every file under `dir` (but the index) with its text, by relative path.
fn files(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel.starts_with(".gamecraft-index") || rel.contains("/terrain/cache") {
                continue;
            }
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                out.insert(rel, fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// A host in `dir` holding a small game world with layers, saved as the project `game/`.
fn game(dir: &TempDir) -> Host {
    let mut h = host_in(dir);
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "prefab.add",
        json!({"id": "soldier", "components": [{"type": "tags", "tags": ["enemy"]}]}),
    );
    for (name, x) in [("Hut", 0), ("Barn", 10)] {
        ok(
            &mut h,
            "entity.add",
            json!({"name": name, "position": [x, 0, 0], "layer": "village"}),
        );
    }
    ok(
        &mut h,
        "prefab.spawn",
        json!({"prefab": "soldier", "position": [5, 0, 5], "name": "Guard", "layer": "enemies"}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Sign", "position": [1, 0, 1]}),
    );
    let made = ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    assert_eq!(made["id"], json!("game"));
    h
}

#[test]
fn project_open_reads_the_pack_ammo_catalog() {
    let dir = TempDir::new("project-ammo");
    let mut h = game(&dir);
    fs::write(
        dir.join("game/ammo.json"),
        r#"{"ammo":[{"id":"ball","name":"a round","calibre":"standard","muzzle_velocity_mps":800.0,"mass_kg":0.01,"ballistic_coefficient":200.0}]}"#,
    )
    .unwrap();
    fs::write(
        dir.join("game/prefabs/item.json"),
        r#"{"id":"item","components":[{"type":"launcher","ammo":"ball"}]}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    fs::write(dir.join("game/ammo.json"), r#"{"ammo":[]}"#).unwrap();
    let error = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        error.to_string().contains("item") && error.to_string().contains("ball"),
        "{error}"
    );
}

#[test]
fn project_open_hands_the_pack_s_markings_to_the_session() {
    let dir = TempDir::new("project-markings");
    let mut h = game(&dir);
    fs::write(
        dir.join("game/markings.json"),
        r#"{"markings":[{"id": "bus-lane", "color": [0.9, 0.3, 0.1], "pattern": {"dash_m": 1.0, "gap_m": 2.0}}, {"id": "centre", "color": [0.9, 0.75, 0.1]}]}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    let listed = ok(&mut h, "marking.list", json!({}));
    let kinds: Vec<(String, String)> = listed["markings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| {
            (
                k["id"].as_str().unwrap().to_string(),
                k["source"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("bus-lane".into(), "pack".into()),
            ("centre".into(), "pack".into()),
            ("centre-dashed".into(), "engine".into()),
            ("lane-dashed".into(), "engine".into()),
            ("edge-left".into(), "engine".into()),
            ("edge-right".into(), "engine".into()),
        ]
    );
    // A road may name the pack's kind; it is kept when the project is saved and opened again.
    let added = ok(
        &mut h,
        "road.add",
        json!({"name": "Marked road", "points": [[0, 0], [40, 0]], "markings": [{"kind": "bus-lane"}, {"kind": "centre"}]}),
    );
    assert!(added["id"].is_u64(), "{added}");

    ok(&mut h, "project.save", json!({}));
    ok(&mut h, "project.open", json!({"path": "game"}));
    let road = ok(&mut h, "entity.get", json!({"id": "Marked road"}));
    assert_eq!(
        road["components"][0]["markings"],
        json!([{"kind": "bus-lane"}, {"kind": "centre"}]),
        "{road}"
    );
    // A broken catalog refuses the open, naming the file and the kind's field.
    fs::write(
        dir.join("game/markings.json"),
        r#"{"markings":[{"id": "wide", "width_m": 9.0}]}"#,
    )
    .unwrap();
    let error = err(&mut h, "project.open", json!({"path": "game"}));
    let text = error.to_string();
    assert!(
        text.contains("markings.json") && text.contains("markings[0]") && text.contains("width_m"),
        "{text}"
    );
}

/// The names of the layers of an `audio.ambience.state` answer, and one layer by name.
fn layers_of(state: &Value) -> (Vec<&str>, Option<&Value>) {
    let layers = state["layers"].as_array().unwrap();
    (
        layers.iter().map(|l| l["name"].as_str().unwrap()).collect(),
        layers.iter().find(|l| l["name"] == "birds"),
    )
}

/// Gives the pack of the project `game` two ambience layers under `sounds.ambience`, and
/// their files with a licence record each (`design/sound.md`, *Ambience*).
fn ambience_in(dir: &Path) {
    let path = dir.join("game/pack.json");
    let mut manifest: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    manifest["sounds"] = json!({"ambience": [
        {"name": "rain", "files": ["assets/sounds/amb_rain_a.wav"], "volume_db": -6,
         "bus": "ambience", "fade_s": 3, "weather": {"rain": [0.2, 0.8]}},
        {"name": "birds", "files": ["assets/sounds/amb_birds_a.wav"], "fade_s": 4,
         "weather": {"time_of_day_h": [5, 21]}}
    ]});
    fs::write(&path, serde_json::to_string_pretty(&manifest).unwrap()).unwrap();
    fs::create_dir_all(dir.join("game/assets/sounds")).unwrap();
    for file in ["amb_rain_a.wav", "amb_birds_a.wav"] {
        fs::write(dir.join(format!("game/assets/sounds/{file}")), b"RIFF").unwrap();
        fs::write(
            dir.join(format!("game/assets/sounds/{file}.license.json")),
            r#"{"license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org/amb"}"#,
        )
        .unwrap();
    }
}

/// A pack's ambience layers (`sounds.ambience`) are the session's from the moment its pack is
/// opened, as the window hands them over from its bank: `project.open` hands the project's
/// pack, `file.open` the world file's pack, and a world without one hands none; so
/// `audio.ambience.state` answers the same headless as in the window, with the mixer's clock.
#[test]
fn a_pack_s_ambience_layers_are_handed_to_the_session_when_it_opens() {
    let dir = TempDir::new("pack-ambience");
    let mut h = game(&dir);
    // The new project's pack names none: nothing is handed over, and the state says why.
    let state = ok(&mut h, "audio.ambience.state", json!({}));
    assert_eq!(state["layers"], json!([]), "{state}");
    assert!(
        state["why"].as_str().unwrap().contains("no ambience layer"),
        "{state}"
    );

    ambience_in(dir.path());
    let made = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(made["packs"], json!(["game"]), "{made}");
    // Outdoors, at two in the afternoon: the birds are on their way up over their four
    // seconds, the rain waits for rain. Nothing of it is the window's own.
    let outside = json!({"at": [30, 1.5, 0]});
    let state = ok(&mut h, "audio.ambience.state", outside.clone());
    let (names, birds) = layers_of(&state);
    assert_eq!(names, ["rain", "birds"], "in the pack's order: {state}");
    assert!(state.get("why").is_none(), "{state}");
    let birds = birds.unwrap();
    assert_eq!(
        (
            birds["gain"].as_f64().unwrap(),
            birds["target"].as_f64().unwrap()
        ),
        (0.0, 1.0)
    );
    assert_eq!(birds["fade_s"], 4.0);
    assert_eq!(birds["bus"], "effects", "the default bus");
    assert_eq!(
        birds["fade"],
        json!({"elapsed_s": 0.0, "duration_s": 4.0, "remaining_s": 4.0})
    );
    let rain = &state["layers"][0];
    assert_eq!(
        (
            rain["gain"].as_f64().unwrap(),
            rain["target"].as_f64().unwrap()
        ),
        (0.0, 0.0)
    );
    assert_eq!(rain["volume_db"], -6.0);
    assert_eq!(rain["bus"], "ambience");
    assert_eq!(rain["fade_s"], 3.0);
    // The clock is the session's: two seconds of play bring the birds halfway.
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 120}));
    let state = ok(&mut h, "audio.ambience.state", outside.clone());
    let (_, birds) = layers_of(&state);
    assert_eq!(birds.unwrap()["gain"], 0.5, "{state}");

    // A world file with that pack (`file.open`), opened over a host that was given the pack
    // as the window's `--pack`: the same layers.
    ok(&mut h, "file.save", json!({"path": "valley.gamecraft"}));
    let mut filed = host_in(&dir).with_pack(dir.join("game"));
    ok(&mut filed, "file.open", json!({"path": "valley.gamecraft"}));
    let state = ok(&mut filed, "audio.ambience.state", outside.clone());
    let (names, _) = layers_of(&state);
    assert_eq!(names, ["rain", "birds"], "{state}");
    // Without the pack (`pack: null`): none, and a new world forgets them.
    ok(
        &mut filed,
        "file.open",
        json!({"path": "valley.gamecraft", "pack": null}),
    );
    let state = ok(&mut filed, "audio.ambience.state", outside.clone());
    assert_eq!(state["layers"], json!([]), "{state}");
    assert!(
        state["why"].as_str().unwrap().contains("no ambience layer"),
        "{state}"
    );
    ok(
        &mut filed,
        "file.open",
        json!({"path": "valley.gamecraft", "pack": "game"}),
    );
    let state = ok(&mut filed, "audio.ambience.state", outside.clone());
    assert_eq!(layers_of(&state).0, ["rain", "birds"], "{state}");
    ok(&mut filed, "file.new", json!({"name": "Elsewhere"}));
    let state = ok(&mut filed, "audio.ambience.state", outside.clone());
    assert_eq!(state["layers"], json!([]), "{state}");
}

#[test]
fn project_new_writes_the_folder_and_the_project_is_open_and_clean() {
    let dir = TempDir::new("project-new");
    let mut h = game(&dir);
    let on_disk = files(&dir.join("game"));
    let paths: Vec<&str> = on_disk.keys().map(String::as_str).collect();
    assert_eq!(
        paths,
        vec![
            "pack.json",
            "prefabs/soldier.json",
            "worlds/village/layers/enemies.json",
            "worlds/village/layers/main.json",
            "worlds/village/layers/village.json",
            "worlds/village/world.json",
        ]
    );
    assert!(!h.is_dirty());
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["root"], json!("game"));
    assert_eq!(info["changes"]["files"], json!([]));
    let saved = ok(&mut h, "project.save", json!({}));
    assert_eq!(saved["unchanged"], json!(true));
    assert_eq!(
        files(&dir.join("game")),
        on_disk,
        "an unchanged save writes nothing"
    );
    // The document carries the layers it got from the files: a layer of its own by name, the
    // default layer as none (the documented answer of `entity.get`).
    for (name, layer) in [
        ("Sign", Value::Null),
        ("Hut", json!("village")),
        ("Guard", json!("enemies")),
    ] {
        let got = ok(&mut h, "entity.get", json!({"id": name}));
        assert_eq!(got["layer"], layer, "{name}");
    }
    // An existing, non-empty folder is refused.
    let e = err(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Again"}),
    );
    assert!(e.contains("not empty"), "{e}");
}

#[test]
fn an_edit_saves_one_line_and_reopening_gives_the_edited_world() {
    let dir = TempDir::new("project-edit");
    let mut h = game(&dir);
    let before = files(&dir.join("game"));
    ok(
        &mut h,
        "entity.set",
        json!({"id": "Barn", "position": [12.5, 0, 0]}),
    );
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["changes"]["entities_changed"], json!(1));
    assert_eq!(
        info["changes"]["files"],
        json!(["worlds/village/layers/village.json"])
    );
    let saved = ok(&mut h, "project.save", json!({}));
    assert_eq!(
        saved["written"],
        json!(["worlds/village/layers/village.json"])
    );
    let after = files(&dir.join("game"));
    let changed: Vec<&String> = before.keys().filter(|k| before[*k] != after[*k]).collect();
    assert_eq!(changed, vec!["worlds/village/layers/village.json"]);
    let (a, b) = (
        &before["worlds/village/layers/village.json"],
        &after["worlds/village/layers/village.json"],
    );
    let diff: Vec<(&str, &str)> = a.lines().zip(b.lines()).filter(|(x, y)| x != y).collect();
    assert_eq!(diff.len(), 1, "{diff:?}");
    assert!(!h.is_dirty());
    let mut other = host_in(&dir);
    ok(&mut other, "project.open", json!({"path": "game"}));
    let barn = ok(&mut other, "entity.get", json!({"id": "Barn"}));
    assert_eq!(barn["position"], json!([12.5, 0.0, 0.0]));
}

#[test]
fn a_mod_over_the_game_takes_the_edits_of_game_entities_as_overrides() {
    let dir = TempDir::new("project-mod");
    drop(game(&dir));
    fs::create_dir_all(dir.join("night/worlds/village/layers")).unwrap();
    fs::write(
        dir.join("night/pack.json"),
        r#"{"gamecraft_pack": 1, "id": "night", "depends": [{"id": "game", "path": "../game"}]}"#,
    )
    .unwrap();
    fs::write(
        dir.join("night/worlds/village/world.json"),
        r#"{"gamecraft_world": 1, "environment": {"time_of_day_h": 23.0}}"#,
    )
    .unwrap();
    let game_before = files(&dir.join("game"));
    let mut h = host_in(&dir);
    let opened = ok(&mut h, "project.open", json!({"path": "night"}));
    assert_eq!(opened["packs"], json!(["game", "night"]));
    assert_eq!(opened["world"], json!("village"));
    let inspect = ok(&mut h, "world.inspect", json!({"entities": false}));
    assert_eq!(inspect["environment"]["time_of_day_h"], json!(23.0));
    ok(
        &mut h,
        "entity.set",
        json!({"id": "Hut", "position": [0, 0, 3]}),
    );
    ok(&mut h, "entity.remove", json!({"id": "Sign"}));
    let saved = ok(&mut h, "project.save", json!({}));
    assert_eq!(
        saved["written"],
        json!([
            "worlds/village/layers/main.json",
            "worlds/village/layers/village.json"
        ])
    );
    assert_eq!(
        files(&dir.join("game")),
        game_before,
        "the game is never edited"
    );
    let village = fs::read_to_string(dir.join("night/worlds/village/layers/village.json")).unwrap();
    assert!(
        village.contains("\"id\":\"hut\"") && !village.contains("\"id\":\"barn\""),
        "{village}"
    );
    let main = fs::read_to_string(dir.join("night/worlds/village/layers/main.json")).unwrap();
    assert!(main.contains(r#"{"id":"sign","removed":true}"#), "{main}");
    // Exported as one file, the world keeps its layers.
    let out = ok(&mut h, "project.export", json!({"path": "night.gamecraft"}));
    assert_eq!(out["entities"], json!(3));
    let text = fs::read_to_string(dir.join("night.gamecraft")).unwrap();
    assert!(text.contains("\"layer\": \"village\""));
    let e = err(&mut h, "project.export", json!({"path": "night.gamecraft"}));
    assert!(e.contains("overwrite"), "{e}");
}

#[test]
fn add_dependency_layers_a_pack_below_and_refuses_what_cannot_load() {
    let dir = TempDir::new("project-deps");
    drop(game(&dir));
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Tools"}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "tools", "id": "tools", "name": "Tools"}),
    );
    let manifest_before = fs::read_to_string(dir.join("tools/pack.json")).unwrap();
    let e = err(
        &mut h,
        "pack.add_dependency",
        json!({"id": "nature", "path": "../nature"}),
    );
    assert!(
        e.contains("`nature` is missing") && e.contains("tools -> nature"),
        "{e}"
    );
    assert_eq!(
        fs::read_to_string(dir.join("tools/pack.json")).unwrap(),
        manifest_before
    );
    let e = err(
        &mut h,
        "pack.add_dependency",
        json!({"id": "other", "path": "../game"}),
    );
    assert!(e.contains("`game`") && e.contains("other"), "{e}");
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Unsaved", "position": [0, 0, 0]}),
    );
    let e = err(
        &mut h,
        "pack.add_dependency",
        json!({"id": "game", "path": "../game"}),
    );
    assert!(e.contains("unsaved"), "{e}");
    ok(&mut h, "edit.undo", json!({}));
    ok(&mut h, "project.save", json!({}));
    let added = ok(
        &mut h,
        "pack.add_dependency",
        json!({"id": "game", "path": "../game"}),
    );
    assert_eq!(added["packs"], json!(["game", "tools"]));
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(dir.join("tools/pack.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["depends"],
        json!([{"id": "game", "path": "../game"}])
    );
    // A cycle: the game depending on the tools.
    let mut g = host_in(&dir);
    ok(&mut g, "project.open", json!({"path": "game"}));
    let e = err(
        &mut g,
        "pack.add_dependency",
        json!({"id": "tools", "path": "../tools"}),
    );
    assert!(e.contains("cycle: game -> tools -> game"), "{e}");
}

#[test]
fn hostile_folders_are_refused_and_the_session_stays() {
    let dir = TempDir::new("project-hostile");
    drop(game(&dir));
    let mut h = host_in(&dir);
    let before = ok(&mut h, "world.inspect", json!({"entities": false}));
    let e = err(&mut h, "project.open", json!({"path": "../somewhere"}));
    assert!(e.contains("`..` is not allowed"), "{e}");
    let e = err(&mut h, "project.open", json!({"path": "missing"}));
    assert!(e.contains("does not exist"), "{e}");
    fs::create_dir_all(dir.join("empty")).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "empty"}));
    assert!(e.contains("no pack.json"), "{e}");
    // A layer that is a link out of the pack.
    let outside = TempDir::new("project-outside");
    fs::write(
        outside.join("evil.json"),
        r#"{"gamecraft_layer": 1, "entities": []}"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            outside.join("evil.json"),
            dir.join("game/worlds/village/layers/evil.json"),
        )
        .unwrap();
        let e = err(&mut h, "project.open", json!({"path": "game"}));
        assert!(e.contains("link that leads out of its pack"), "{e}");
        fs::remove_file(dir.join("game/worlds/village/layers/evil.json")).unwrap();
    }
    // Truncated JSON names the file.
    let layer = dir.join("game/worlds/village/layers/village.json");
    let text = fs::read_to_string(&layer).unwrap();
    fs::write(&layer, &text[..text.len() / 2]).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains("village.json") && e.contains("not a valid layer file"),
        "{e}"
    );
    fs::write(&layer, &text).unwrap();
    // A dependency outside the read root.
    fs::create_dir_all(dir.join("far")).unwrap();
    fs::write(
        dir.join("far/pack.json"),
        format!(
            r#"{{"gamecraft_pack": 1, "id": "far", "depends": [{{"id": "x", "path": "{}"}}]}}"#,
            outside.path().display()
        ),
    )
    .unwrap();
    fs::create_dir_all(outside.join("x")).unwrap();
    fs::write(
        outside.join("x/pack.json"),
        r#"{"gamecraft_pack": 1, "id": "x", "worlds": ["w"]}"#,
    )
    .unwrap();
    let e = err(&mut h, "project.open", json!({"path": "far"}));
    assert!(e.contains("outside the read root"), "{e}");
    assert_eq!(
        ok(&mut h, "world.inspect", json!({"entities": false})),
        before
    );
    let e = err(&mut h, "project.info", json!({}));
    assert!(e.contains("no project is open"), "{e}");
}

#[test]
fn query_needs_an_index_and_file_open_closes_the_project() {
    let dir = TempDir::new("project-query");
    let mut h = game(&dir);
    let e = err(&mut h, "project.query", json!({"sql": "SELECT 1"}));
    assert!(e.contains("no project index"), "{e}");
    ok(&mut h, "file.save", json!({"path": "plain.gamecraft"}));
    ok(&mut h, "file.open", json!({"path": "plain.gamecraft"}));
    let e = err(&mut h, "project.save", json!({}));
    assert!(e.contains("no project is open"), "{e}");
}

#[test]
fn project_open_cannot_be_part_of_an_atomic_batch() {
    let dir = TempDir::new("project-atomic");
    drop(game(&dir));
    let mut h = host_in(&dir);
    let reply = common::ask(
        &mut h,
        json!({"id": 1, "method": "batch", "params": {"atomic": true, "steps": [
            {"command": "project.open", "params": {"path": "game"}}
        ]}}),
    );
    let text = reply.to_string();
    assert!(text.contains("cannot be part of an atomic batch"), "{text}");
}

#[test]
fn a_project_in_cells_on_disk_opens_in_part_and_switches_layout() {
    let dir = TempDir::new("cells");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({}));
    for (name, x, z) in [("A", 10.0, 10.0), ("B", 100.0, 10.0), ("C", -10.0, 200.0)] {
        ok(
            &mut h,
            "entity.add",
            json!({"name": name, "position": [x, 0.0, z]}),
        );
    }
    let err_size = err(
        &mut h,
        "project.new",
        json!({"path": "p", "id": "p", "name": "P", "cell_size_m": 3}),
    );
    assert!(err_size.contains("cell_size_m"), "{err_size}");
    ok(
        &mut h,
        "project.new",
        json!({"path": "p", "id": "p", "name": "P", "cell_size_m": 64}),
    );
    let layer = dir.join("p/worlds/main/layers/main");
    let mut cells: Vec<String> = std::fs::read_dir(&layer)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    cells.sort();
    assert_eq!(cells, ["-1_3.json", "0_0.json", "1_0.json"]);

    let area = ok(
        &mut h,
        "project.cells",
        json!({"center": [0, 0], "radius_m": 70}),
    );
    assert_eq!(area["cell_size_m"], 64.0);
    assert_eq!(area["count"], 16);
    let e = err(&mut h, "project.cells", json!({"min": [0, 0]}));
    assert!(e.contains("center"), "{e}");

    let part = ok(
        &mut h,
        "project.open",
        json!({"path": "p", "cells": [[0, 0], [1, 0]]}),
    );
    assert_eq!(part["entities"], 2);
    assert_eq!(part["cells"], json!([[0, 0], [1, 0]]));
    let e = err(&mut h, "project.save", json!({}));
    assert!(e.contains("open it whole"), "{e}");
    let e = err(&mut h, "project.open", json!({"path": "p", "cells": [[0]]}));
    assert!(e.contains("cells[0]"), "{e}");

    let whole = ok(&mut h, "project.open", json!({"path": "p"}));
    assert_eq!(whole["entities"], 3);
    assert_eq!(whole["cell_size_m"], 64.0);
    let saved = ok(&mut h, "project.save", json!({"cell_size_m": 0}));
    assert_eq!(saved["removed"].as_array().unwrap().len(), 3, "{saved}");
    assert!(dir.join("p/worlds/main/layers/main.json").exists());
    assert_eq!(std::fs::read_dir(&layer).map_or(0, |d| d.count()), 0);
    let again = ok(&mut h, "project.open", json!({"path": "p"}));
    assert_eq!(again["entities"], 3);
    assert_eq!(again["cell_size_m"], Value::Null);
}

#[test]
fn project_open_answers_the_milliseconds_of_each_phase() {
    let dir = TempDir::new("timings");
    let mut h = game(&dir);
    // A project without a heightmap or a terrain, and a host without an indexer: those
    // phases are null, the others are numbers of milliseconds.
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    let timings = opened["timings_ms"].as_object().expect("timings_ms");
    let mut phases: Vec<&str> = timings.keys().map(String::as_str).collect();
    phases.sort_unstable();
    assert_eq!(
        phases,
        [
            "assets",
            "cells",
            "document",
            "heightmap",
            "index",
            "packs",
            "terrain",
            "total"
        ]
    );
    let number = |phase: &str| {
        timings
            .get(phase)
            .and_then(Value::as_f64)
            .unwrap_or_else(|| panic!("{phase} is not a number: {}", timings[phase]))
    };
    let mut sum = 0.0;
    for phase in ["packs", "cells", "assets", "document"] {
        let ms = number(phase);
        assert!(ms >= 0.0, "{phase}: {ms}");
        sum += ms;
    }
    assert_eq!(timings["heightmap"], Value::Null, "no heightmap");
    assert_eq!(
        timings["terrain"],
        Value::Null,
        "no terrain, so no tile cache"
    );
    assert_eq!(timings["index"], Value::Null, "no indexer in this host");
    let total = number("total");
    assert!(
        total + 0.2 >= sum,
        "the whole open ({total} ms) is at least the sum of its phases ({sum} ms)"
    );
    // A new project answers them too.
    let made = ok(
        &mut h,
        "project.new",
        json!({"path": "again", "id": "again", "name": "Again"}),
    );
    assert!(made["timings_ms"]["cells"].is_null(), "nothing to resolve");
    assert!(made["timings_ms"]["assets"].is_number());
    assert!(made["timings_ms"]["total"].is_number());
}

#[test]
fn a_scatter_on_a_layer_is_saved_to_that_layers_file_and_reopens_on_it() {
    let dir = TempDir::new("project-scatter-layer");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Wood", "seed": 3}));
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "noise", "size_m": 128, "cell_m": 2, "relief_m": 4, "seed": 3}),
    );
    let scattered = ok(
        &mut h,
        "entity.scatter",
        json!({
            "count": 20,
            "name": "Oak",
            "seed": 5,
            "center": [0, 0],
            "radius_m": 50,
            "layer": "forest",
            "components": [{"type": "plant", "species": "quercus-robur", "growth": 1}]
        }),
    );
    assert_eq!(scattered["placed"], json!(20), "{scattered}");
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Sign", "position": [1, 0, 1]}),
    );
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    // Every copy is written to its layer's file; the default layer keeps the rest.
    let on_disk = files(&dir.join("game"));
    let forest = &on_disk["worlds/main/layers/forest.json"];
    assert_eq!(forest.matches("\"name\":\"Oak ").count(), 20, "{forest}");
    let main = &on_disk["worlds/main/layers/main.json"];
    assert!(
        main.contains("\"name\":\"Sign\"") && !main.contains("Oak"),
        "{main}"
    );
    let info = ok(&mut h, "project.info", json!({}));
    let listed: Vec<&Value> = info["layers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["name"] == json!("forest"))
        .collect();
    assert_eq!(listed.len(), 1, "{}", info["layers"]);
    assert_eq!(listed[0]["entities"], json!(20));
    // Reopened in another host, every copy answers with its layer.
    let mut other = host_in(&dir);
    ok(&mut other, "project.open", json!({"path": "game"}));
    for n in 1..=20 {
        let e = ok(&mut other, "entity.get", json!({"id": format!("Oak {n}")}));
        assert_eq!(e["layer"], json!("forest"), "{e}");
    }
    let sign = ok(&mut other, "entity.get", json!({"id": "Sign"}));
    // The default layer is no layer: an entity of the project's `main` answers null.
    assert_eq!(sign["layer"], Value::Null, "{sign}");
}

/// What the fake index below was asked, in order.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    /// Whether its rows are current for the files' number (an open).
    Current(u64),
    /// Brought up to date, for the files' number or for no files.
    Rebuild(Option<u64>),
}

/// A fake index that answers like `gamecraft-index` does: it says its rows are current for
/// the number they were last made for, and remembers what it was asked.
#[derive(Clone, Default)]
struct Fake {
    asked: Arc<Mutex<Vec<Asked>>>,
    holds: Arc<Mutex<Option<u64>>>,
}

struct FakeIndexer(Fake);

impl Indexer for FakeIndexer {
    fn open(&mut self, project_dir: Option<&Path>) -> Result<Box<dyn ProjectIndex>, String> {
        assert!(
            project_dir.is_some(),
            "the project folder is writable: on disk"
        );
        Ok(Box::new(FakeIndex(self.0.clone())))
    }
}

struct FakeIndex(Fake);

impl ProjectIndex for FakeIndex {
    fn rebuild(
        &mut self,
        _world: &gamecraft_world::World,
        _project: &gamecraft_project::Project,
        content: Option<u64>,
    ) -> Result<Value, String> {
        self.0.asked.lock().unwrap().push(Asked::Rebuild(content));
        *self.0.holds.lock().unwrap() = content;
        Ok(json!({"entities": 4, "prefabs": 1, "written": 4, "removed": 0, "anew": true}))
    }

    fn query(&mut self, _sql: &str, _max_rows: usize) -> Result<Value, String> {
        Ok(json!({"columns": ["n"], "rows": [[4]], "truncated": false}))
    }

    fn location(&self) -> Option<String> {
        Some("fake-index.db".into())
    }

    fn is_current(&mut self, content: u64) -> Result<bool, String> {
        self.0.asked.lock().unwrap().push(Asked::Current(content));
        Ok(*self.0.holds.lock().unwrap() == Some(content))
    }

    fn take_warning(&mut self) -> Option<String> {
        None
    }
}

/// A host with the fake index, holding the game of [`game`] saved as the project `game/`.
fn game_with_index(dir: &TempDir) -> (Host, Fake) {
    let fake = Fake::default();
    let mut h = host_in(dir).with_indexer(Box::new(FakeIndexer(fake.clone())));
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "prefab.add",
        json!({"id": "soldier", "components": [{"type": "tags", "tags": ["enemy"]}]}),
    );
    for (name, x) in [("Hut", 0), ("Barn", 10)] {
        ok(
            &mut h,
            "entity.add",
            json!({"name": name, "position": [x, 0, 0], "layer": "village"}),
        );
    }
    ok(
        &mut h,
        "prefab.spawn",
        json!({"prefab": "soldier", "position": [5, 0, 5], "name": "Guard", "layer": "enemies"}),
    );
    let made = ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    assert_eq!(made["index"]["rebuilt"], json!(true), "{made}");
    (h, fake)
}

#[test]
fn the_index_of_the_files_is_reused_and_the_sessions_changes_are_not_kept_as_the_files() {
    let dir = TempDir::new("index-reuse");
    let (mut h, fake) = game_with_index(&dir);
    let asked = || fake.asked.lock().unwrap().clone();
    let files = |n: usize| match asked().get(n) {
        Some(Asked::Rebuild(Some(content))) => *content,
        other => panic!("ask {n} is not a rebuild for the files: {other:?}"),
    };
    // A new project is built for its files (asked first whether they are current, as any
    // open does; a new index holds nothing).
    let made = files(1);
    assert_eq!(
        asked(),
        vec![Asked::Current(made), Asked::Rebuild(Some(made))]
    );
    // Opened again with the same files: the rows are current, nothing is rebuilt, and a
    // query right after asks for nothing more.
    let warm = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(warm["index"]["rebuilt"], json!(false), "{warm}");
    assert_eq!(warm["index"]["reused"], json!(true));
    assert_eq!(warm["index"]["location"], json!("fake-index.db"));
    assert_eq!(
        asked(),
        vec![
            Asked::Current(made),
            Asked::Rebuild(Some(made)),
            Asked::Current(made)
        ]
    );
    let answer = ok(
        &mut h,
        "project.query",
        json!({"sql": "SELECT count(*) AS n"}),
    );
    assert_eq!(answer["rows"], json!([[4]]));
    assert_eq!(answer["index"]["rebuilt"], json!(false));
    assert_eq!(asked().len(), 3, "nothing more was asked");
    // A command changes the world: the rows are brought up to date for the session's world,
    // which is not the files'.
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Tower", "position": [0, 0, 20]}),
    );
    let answer = ok(
        &mut h,
        "project.query",
        json!({"sql": "SELECT count(*) AS n"}),
    );
    assert_eq!(answer["index"]["rebuilt"], json!(true));
    assert_eq!(answer["index"]["reused"], json!(false));
    assert_eq!(
        asked(),
        vec![
            Asked::Current(made),
            Asked::Rebuild(Some(made)),
            Asked::Current(made),
            Asked::Rebuild(None),
        ]
    );
    // Again with the same world: nothing.
    ok(
        &mut h,
        "project.query",
        json!({"sql": "SELECT count(*) AS n"}),
    );
    assert_eq!(asked().len(), 4);
    // Saved: the rows follow the saved string ids, still for no files (the number of the
    // saved files is not known here).
    ok(&mut h, "project.save", json!({}));
    ok(
        &mut h,
        "project.query",
        json!({"sql": "SELECT count(*) AS n"}),
    );
    assert_eq!(
        asked(),
        vec![
            Asked::Current(made),
            Asked::Rebuild(Some(made)),
            Asked::Current(made),
            Asked::Rebuild(None),
            Asked::Rebuild(None),
        ]
    );
    // Opened again, the files are others now: another number, not current, rebuilt for them.
    let reopened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(reopened["index"]["rebuilt"], json!(true));
    assert_eq!(reopened["index"]["reused"], json!(false));
    let log = asked();
    assert_eq!(log.len(), 7, "{log:?}");
    let (Asked::Current(later), Asked::Rebuild(Some(built))) = (&log[5], &log[6]) else {
        panic!("{log:?}");
    };
    assert_ne!(*later, made, "the saved files are others");
    assert_eq!(later, built);
    // And current for them at the next open.
    let again = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(again["index"]["reused"], json!(true), "{again}");
    assert_eq!(asked()[7], Asked::Current(*later));
    // A save that writes nothing changes no file: the rows stay the files'.
    let saved = ok(&mut h, "project.save", json!({}));
    assert_eq!(saved["unchanged"], json!(true), "{saved}");
    ok(
        &mut h,
        "project.query",
        json!({"sql": "SELECT count(*) AS n"}),
    );
    assert_eq!(asked().len(), 8, "nothing was asked again: {:?}", asked());
    let after = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(after["index"]["reused"], json!(true), "{after}");
}

#[test]
fn the_number_of_the_files_follows_their_content_the_world_and_the_cells() {
    let dir = TempDir::new("index-content");
    let (mut h, fake) = game_with_index(&dir);
    let asked = || fake.asked.lock().unwrap().clone();
    let Asked::Rebuild(Some(first)) = asked()[1].clone() else {
        panic!("{:?}", asked());
    };
    // The same files with other times: the same number.
    let root = dir.path().join("game");
    for (relative, text) in files(&root) {
        std::thread::sleep(std::time::Duration::from_millis(5));
        std::fs::write(root.join(relative), text).unwrap();
    }
    let touched = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(touched["index"]["reused"], json!(true), "{touched}");
    assert_eq!(
        asked(),
        vec![
            Asked::Current(first),
            Asked::Rebuild(Some(first)),
            Asked::Current(first)
        ]
    );
    // One byte of content in a layer file: another number, rebuilt for it, one entity
    // differing.
    let layer = root.join("worlds/village/layers/village.json");
    let text = std::fs::read_to_string(&layer).unwrap();
    assert!(text.contains("\"Barn\""), "{text}");
    std::fs::write(&layer, text.replace("\"Barn\"", "\"Barn II\"")).unwrap();
    let changed = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(changed["index"]["rebuilt"], json!(true), "{changed}");
    let log = asked();
    let (Asked::Current(second), Asked::Rebuild(Some(made))) = (log[3].clone(), log[4].clone())
    else {
        panic!("{log:?}");
    };
    assert_ne!(second, first);
    assert_eq!(second, made);
    // Only some cells (a layer that is one file loads whole, so the world is the same): the
    // cells are part of what the rows describe.
    let part = ok(
        &mut h,
        "project.open",
        json!({"path": "game", "cells": [[0, 0]]}),
    );
    assert_eq!(part["index"]["rebuilt"], json!(true), "{part}");
    let log = asked();
    let (Asked::Current(cells), Asked::Rebuild(Some(made))) = (log[5].clone(), log[6].clone())
    else {
        panic!("{log:?}");
    };
    assert_ne!(cells, second);
    assert_eq!(cells, made);
    // Whole again: the number of before the cells.
    let whole = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(whole["index"]["rebuilt"], json!(true), "{whole}");
    assert_eq!(
        asked()[7],
        Asked::Current(second),
        "not current: the cells were made"
    );
    assert_eq!(asked()[8], Asked::Rebuild(Some(second)));
}

/// An indexer whose index cannot be opened, as one is while another process holds its file.
struct RefusingIndexer;

impl Indexer for RefusingIndexer {
    fn open(&mut self, project_dir: Option<&Path>) -> Result<Box<dyn ProjectIndex>, String> {
        assert!(project_dir.is_some());
        Err(
            "the index cannot open: Locking error: Failed locking file. File is locked by \
             another process"
                .into(),
        )
    }
}

#[test]
fn a_query_names_why_the_project_has_no_index() {
    let dir = TempDir::new("index-refused");
    let _ = game(&dir);
    let mut h = host_in(&dir).with_indexer(Box::new(RefusingIndexer));
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        opened["index"]["error"]
            .as_str()
            .is_some_and(|e| e.contains("locked by another process")),
        "{opened}"
    );
    let e = err(&mut h, "project.query", json!({"sql": "SELECT 1"}));
    assert!(
        e.contains("could not be opened with the project")
            && e.contains("locked by another process"),
        "{e}"
    );
}
