//! `terrain.bake` in a project: the sample tiles under `worlds/<world>/terrain/heightmap/`
//! follow at `project.save`, only the tiles an edit touched are rewritten, and the project
//! opens again with the same ground.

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
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// The side of a heightmap tile in cells; a tile holds one more sample per side.
const TILE_CELLS: usize = 128;
/// Samples a side of the test's heightmap: 257 over 512 m, 2 m apart, four tiles.
const N: usize = 2 * TILE_CELLS + 1;
/// Bytes of a tile file: the header, the tile's place, and the samples (f32).
const TILE_BYTES: usize = 10 + 8 + (TILE_CELLS + 1) * (TILE_CELLS + 1) * 4;
/// A time long before this test: a tile that keeps it was not rewritten.
const LONG_AGO: Duration = Duration::from_secs(1_000_000_000);

/// A 16-bit PGM (P5, big-endian samples) of `cols` x `rows`: `raw(c, r)`.
fn pgm16(cols: usize, rows: usize, raw: impl Fn(usize, usize) -> u16) -> Vec<u8> {
    let mut out = format!("P5\n# made by a test\n{cols} {rows}\n65535\n").into_bytes();
    for r in 0..rows {
        for c in 0..cols {
            out.extend_from_slice(&raw(c, r).to_be_bytes());
        }
    }
    out
}

fn raw(c: usize, r: usize) -> u16 {
    (c * 131 + r * 7) as u16
}

/// The source's sample `(c, r)` in metres: raw * 0.5 - 10.
fn metres(c: usize, r: usize) -> f64 {
    f64::from(raw(c, r)) * 0.5 - 10.0
}

/// World `x` (or `z`) of sample `i`.
fn at(i: usize) -> f64 {
    -256.0 + (i * 2) as f64
}

fn ground(h: &mut gamecraft_automation::Host, x: f64, z: f64) -> Value {
    ok(h, "query.ground_height", json!({"x": x, "z": z}))["height_m"].clone()
}

/// The names of the files in `folder`, sorted.
fn read_names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Sets a file's modification time.
fn set_mtime(path: &Path, when: SystemTime) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

fn mtime(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn a_project_keeps_the_baked_ground_and_rewrites_the_touched_tiles_only() {
    let dir = TempDir::new("terrain-bake");
    fs::write(dir.join("dem.pgm"), pgm16(N, N, raw)).unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Map", "seed": 1}));
    let imported = ok(
        &mut h,
        "terrain.import",
        json!({"path": "dem.pgm", "scale_m": 0.5, "offset_m": -10.0, "size_m": 512}),
    );
    assert_eq!(imported["tiles"], 4, "{imported}");
    let old_content = imported["content"].as_str().unwrap().to_string();
    let made = ok(
        &mut h,
        "project.new",
        json!({"path": "map", "id": "map", "name": "Map", "world": "main"}),
    );
    assert_eq!(made["terrain"]["heightmap"]["tiles"], 4, "{made}");
    let folder = dir.join("map/worlds/main/terrain/heightmap");
    assert_eq!(
        read_names(&folder),
        [
            "tile_0_0.bin",
            "tile_0_1.bin",
            "tile_1_0.bin",
            "tile_1_1.bin"
        ]
    );

    // Paint, a rule, a crater in tile (0, 0), a flattening in tile (1, 1) and paint over
    // tile (0, 1).
    ok(
        &mut h,
        "terrain.layers",
        json!({"layers": [
            {"name": "grass", "color": [0.1, 0.4, 0.1]},
            {"name": "rock", "color": [0.3, 0.3, 0.3]},
            {"name": "dirt", "color": [0.3, 0.2, 0.1]}
        ]}),
    );
    ok(
        &mut h,
        "terrain.paint_rule",
        json!({"layer": "rock", "slope_min_deg": 20}),
    );
    ok(
        &mut h,
        "terrain.sculpt",
        json!({"op": "raise", "center": [-128, -128], "radius_m": 10, "strength_m": 5}),
    );
    ok(
        &mut h,
        "terrain.sculpt",
        json!({"op": "flatten", "center": [128, 128], "radius_m": 12, "height_m": 3.25}),
    );
    ok(
        &mut h,
        "terrain.paint",
        json!({"layer": "dirt", "center": [-100, 100], "radius_m": 15}),
    );
    let mut probes: Vec<[f64; 2]> = (0..N)
        .step_by(16)
        .flat_map(|i| [0, 1, 63, 127, 128, 200, 255].map(|j| [at(i), at(j)]))
        .collect();
    probes.extend([
        [-128.0, -128.0],
        [128.0, 128.0],
        [-123.5, 130.0],
        [0.0, 0.0],
    ]);
    let ground_before: Vec<Value> = probes.iter().map(|&[x, z]| ground(&mut h, x, z)).collect();
    let last = ground_before.len() - 4;
    assert_eq!(
        ground_before[last],
        metres(64, 64) + 5.0,
        "the crater's centre"
    );
    assert_eq!(ground_before[last + 1], 3.25, "flattened to its level");

    let tile = |tx: usize, tz: usize| folder.join(format!("tile_{tx}_{tz}.bin"));
    let before: Vec<Vec<u8>> = (0..2)
        .flat_map(|tz| (0..2).map(move |tx| fs::read(tile(tx, tz)).unwrap()))
        .collect();
    assert!(before.iter().all(|b| b.len() == TILE_BYTES));
    let long_ago = SystemTime::UNIX_EPOCH + LONG_AGO;
    for (tx, tz) in [(1, 0), (0, 1)] {
        set_mtime(&tile(tx, tz), long_ago);
    }

    // The bake changes the session; the project on disk still goes with its world.json.
    let r = ok(&mut h, "terrain.bake", json!({}));
    assert_eq!(r["source_before"], "heightmap", "{r}");
    assert_eq!(r["tiles"], 4, "{r}");
    assert_eq!(r["tiles_changed"], 2, "{r}");
    assert_eq!(r["edits_baked"], 2, "{r}");
    assert_eq!(r["edits_kept"], 1, "{r}");
    assert_eq!(r["samples_differing"], 0, "{r}");
    assert_eq!(r["undo"], "step", "{r}");
    let content = r["content"].as_str().unwrap().to_string();
    assert_ne!(content, old_content);
    for (tx, tz) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        assert_eq!(
            fs::read(tile(tx, tz)).unwrap(),
            before[tz * 2 + tx],
            "not saved yet: tile ({tx}, {tz})"
        );
    }
    for (i, &[x, z]) in probes.iter().enumerate() {
        assert_eq!(ground(&mut h, x, z), ground_before[i], "({x}, {z})");
    }

    // The save writes the document and, with it, the two tiles that changed.
    let saved = ok(&mut h, "project.save", json!({}));
    assert_eq!(saved["heightmap_tiles_written"], 2, "{saved}");
    assert_eq!(read_names(&folder).len(), 4, "no tile added, none removed");
    for (tx, tz) in [(0, 0), (1, 1)] {
        let bytes = fs::read(tile(tx, tz)).unwrap();
        assert_eq!(bytes.len(), TILE_BYTES);
        assert_ne!(bytes, before[tz * 2 + tx], "tile ({tx}, {tz}) is rewritten");
    }
    for (tx, tz) in [(1, 0), (0, 1)] {
        assert_eq!(fs::read(tile(tx, tz)).unwrap(), before[tz * 2 + tx]);
        assert_eq!(
            mtime(&tile(tx, tz)),
            long_ago,
            "tile ({tx}, {tz}) was not rewritten"
        );
    }
    let world_json = fs::read_to_string(dir.join("map/worlds/main/world.json")).unwrap();
    assert!(world_json.contains(&content), "{world_json}");
    assert!(world_json.contains("heightmap"), "{world_json}");
    assert!(!world_json.contains(&old_content), "{world_json}");
    let edits_json = dir.join("map/worlds/main/terrain/edits.json");
    let text = fs::read_to_string(&edits_json).unwrap_or_else(|e| format!("no edits file: {e}"));
    assert!(text.contains("paint"), "{text}");
    assert!(
        !text.contains("raise") && !text.contains("flatten"),
        "{text}"
    );

    // Opening the project again reads the baked tiles: the same ground, the same recipe.
    let mut h2 = host_in(&dir);
    let opened = ok(&mut h2, "project.open", json!({"path": "map"}));
    assert_eq!(
        opened["terrain"]["heightmap"]["error"],
        Value::Null,
        "{opened}"
    );
    assert_eq!(opened["terrain"]["heightmap"]["from"], "files", "{opened}");
    assert_eq!(
        opened["terrain"]["heightmap"]["content"], content,
        "{opened}"
    );
    assert_eq!(opened["terrain"]["error"], Value::Null, "{opened}");
    for (i, &[x, z]) in probes.iter().enumerate() {
        assert_eq!(ground(&mut h2, x, z), ground_before[i], "({x}, {z})");
    }
    let edits = ok(&mut h2, "terrain.edits", json!({}));
    assert_eq!(edits["edits"].as_array().unwrap().len(), 1, "{edits}");
    assert_eq!(edits["edits"][0]["op"], "paint", "{edits}");
    assert_eq!(edits["paint_rules"].as_array().unwrap().len(), 1, "{edits}");
    assert_eq!(edits["layers"].as_array().unwrap().len(), 3, "{edits}");
    assert_eq!(edits["source"]["content"], content, "{edits}");
    assert_eq!(edits["source"]["cols"], N, "{edits}");

    // A bake with nothing to take up writes no tile.
    let r = ok(&mut h2, "terrain.bake", json!({}));
    assert_eq!(r["edits_baked"], 0, "{r}");
    assert_eq!(r["tiles_changed"], 0, "{r}");
    assert_eq!(r["undo"], "none", "{r}");
    let saved = ok(&mut h2, "project.save", json!({}));
    assert_eq!(saved["heightmap_tiles_written"], 0, "{saved}");
    assert_eq!(saved["unchanged"], true, "{saved}");
    for (tx, tz) in [(1, 0), (0, 1)] {
        assert_eq!(
            mtime(&tile(tx, tz)),
            long_ago,
            "tile ({tx}, {tz}) was not rewritten"
        );
    }

    // Undo takes the bake off in the session; a save then writes the old tiles back.
    let r = ok(&mut h, "edit.undo", json!({}));
    assert_eq!(r["can_undo"], true, "{r}");
    let edits = ok(&mut h, "terrain.edits", json!({}));
    assert_eq!(edits["edits"].as_array().unwrap().len(), 3, "{edits}");
    assert_eq!(edits["source"]["content"], old_content, "{edits}");
    let saved = ok(&mut h, "project.save", json!({}));
    assert_eq!(saved["heightmap_tiles_written"], 2, "{saved}");
    for (tx, tz) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        assert_eq!(fs::read(tile(tx, tz)).unwrap(), before[tz * 2 + tx]);
    }
}

#[test]
fn without_a_project_the_bake_lives_in_the_session_and_bad_parameters_are_refused() {
    let dir = TempDir::new("terrain-bake-session");
    fs::write(dir.join("dem.pgm"), pgm16(N, N, raw)).unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Map", "seed": 1}));
    ok(
        &mut h,
        "terrain.import",
        json!({"path": "dem.pgm", "scale_m": 0.5, "offset_m": -10.0, "size_m": 512}),
    );
    ok(
        &mut h,
        "terrain.sculpt",
        json!({"op": "raise", "center": [-128, -128], "radius_m": 10, "strength_m": 5}),
    );
    let before: Vec<Value> = (0..N)
        .step_by(32)
        .map(|i| ground(&mut h, at(i), at(i)))
        .collect();
    let r = ok(&mut h, "terrain.bake", json!({}));
    assert_eq!(r["edits_baked"], 1, "{r}");
    assert_eq!(r["tiles_changed"], 1, "{r}");
    for (i, v) in (0..N).step_by(32).zip(&before) {
        assert_eq!(ground(&mut h, at(i), at(i)), *v, "{}", at(i));
    }
    // A project made afterwards keeps the baked tiles.
    let made = ok(
        &mut h,
        "project.new",
        json!({"path": "map", "id": "map", "name": "Map", "world": "main"}),
    );
    assert_eq!(made["terrain"]["heightmap"]["tiles"], 4, "{made}");
    let folder = dir.join("map/worlds/main/terrain/heightmap");
    assert_eq!(read_names(&folder).len(), 4);
    let world_json = fs::read_to_string(dir.join("map/worlds/main/world.json")).unwrap();
    assert!(
        world_json.contains(r["content"].as_str().unwrap()),
        "{world_json}"
    );

    // A parameter the command does not take is refused, and nothing changes.
    let edits = ok(&mut h, "terrain.edits", json!({}));
    let e = err(&mut h, "terrain.bake", json!({"bake": true}));
    assert!(
        e.starts_with("terrain.bake: bad parameters") && e.contains("bake"),
        "{e}"
    );
    assert_eq!(ok(&mut h, "terrain.edits", json!({})), edits);
}
