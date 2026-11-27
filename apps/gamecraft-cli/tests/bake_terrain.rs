//! `gamecraft-cli project bake-terrain DIR`: bakes the project's terrain edits into its
//! heightmap and saves, in one step; the project opens again with the same ground, and only
//! the tiles an edit touched are rewritten.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Samples a side of the test's heightmap: 257 over 512 m, 2 m apart, four tiles.
const N: usize = 257;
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

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// Runs the binary; it must exit with code 0 and print one JSON answer.
fn json_of(args: &[&str]) -> Value {
    let ran = run(args);
    assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
    serde_json::from_str(ran.out.trim()).unwrap_or_else(|e| panic!("{args:?}: not JSON: {e}"))
}

/// A `serve` session that may read and write in `temp`.
fn server(temp: &Temp) -> Server {
    let root = text(&temp.0);
    Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &temp.0,
    )
}

/// Makes a project with a heightmap of four tiles and a crater in tile (0, 0), through a
/// `serve` session.
fn project_with_a_crater(temp: &Temp) -> PathBuf {
    fs::write(temp.path("dem.pgm"), pgm16(N, N, raw)).unwrap();
    let mut server = server(temp);
    server.ok("file.new", json!({"name": "Map", "seed": 1}));
    let imported = server.ok(
        "terrain.import",
        json!({"path": "dem.pgm", "scale_m": 0.5, "offset_m": -10.0, "size_m": 512}),
    );
    assert_eq!(imported["tiles"], 4, "{imported}");
    server.ok(
        "terrain.sculpt",
        json!({"op": "raise", "center": [-128, -128], "radius_m": 10, "strength_m": 5}),
    );
    let crater = server.ok("query.ground_height", json!({"x": -128, "z": -128}))["height_m"]
        .as_f64()
        .unwrap();
    assert_eq!(crater, metres(64, 64) + 5.0);
    let map = text(&temp.path("map"));
    let made = server.ok(
        "project.new",
        json!({"path": map, "id": "map", "name": "Map", "world": "main"}),
    );
    assert_eq!(made["terrain"]["heightmap"]["tiles"], 4, "{made}");
    assert!(server.finish());
    temp.path("map")
}

fn tile(map: &Path, tx: usize, tz: usize) -> PathBuf {
    map.join(format!("worlds/main/terrain/heightmap/tile_{tx}_{tz}.bin"))
}

fn bake_terrain(map: &Path, more: &[&str]) -> Ran {
    let dir = text(map);
    let mut args = vec!["project", "bake-terrain", dir.as_str()];
    args.extend(more.iter().copied());
    run(&args)
}

#[test]
fn bake_terrain_bakes_and_saves_in_one_step() {
    let temp = Temp::new("bake-terrain");
    let map = project_with_a_crater(&temp);
    let mut before: Vec<Vec<u8>> = Vec::new();
    for tz in 0..2 {
        for tx in 0..2 {
            before.push(fs::read(tile(&map, tx, tz)).unwrap());
        }
    }
    let long_ago = SystemTime::UNIX_EPOCH + LONG_AGO;
    for (tx, tz) in [(1, 0), (0, 1), (1, 1)] {
        fs::OpenOptions::new()
            .write(true)
            .open(tile(&map, tx, tz))
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
    }

    let dir = text(&map);
    let out = json_of(&["project", "bake-terrain", dir.as_str(), "--world", "main"]);
    assert_eq!(out["path"], text(&map), "{out}");
    assert_eq!(out["world"], "main", "{out}");
    let bake = &out["bake"];
    assert_eq!(bake["source_before"], "heightmap", "{out}");
    assert_eq!(bake["edits_baked"], 1, "{out}");
    assert_eq!(bake["edits_kept"], 0, "{out}");
    assert_eq!(bake["tiles"], 4, "{out}");
    assert_eq!(bake["tiles_changed"], 1, "{out}");
    assert_eq!(bake["samples_differing"], 0, "{out}");
    let content = bake["content"].as_str().expect("the content hash");
    assert_eq!(content.len(), 16, "{out}");
    assert_eq!(out["heightmap_tiles_written"], 1, "{out}");
    assert_eq!(out["unchanged"], false, "{out}");
    let written: Vec<&str> = out["written"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(written.contains(&"worlds/main/world.json"), "{out}");

    // The crater's tile alone is rewritten.
    assert_ne!(fs::read(tile(&map, 0, 0)).unwrap(), before[0]);
    for (tx, tz) in [(1, 0), (0, 1), (1, 1)] {
        assert_eq!(fs::read(tile(&map, tx, tz)).unwrap(), before[tz * 2 + tx]);
        assert_eq!(
            fs::metadata(tile(&map, tx, tz))
                .unwrap()
                .modified()
                .unwrap(),
            long_ago,
            "tile ({tx}, {tz}) was not rewritten"
        );
    }
    let world_json = fs::read_to_string(map.join("worlds/main/world.json")).unwrap();
    assert!(world_json.contains(content), "{world_json}");

    // The project opens again with the same ground and no height edit.
    let mut server = server(&temp);
    let opened = server.ok("project.open", json!({"path": text(&map)}));
    assert_eq!(
        opened["terrain"]["heightmap"]["error"],
        Value::Null,
        "{opened}"
    );
    assert_eq!(
        opened["terrain"]["heightmap"]["content"], content,
        "{opened}"
    );
    let crater = server.ok("query.ground_height", json!({"x": -128, "z": -128}))["height_m"]
        .as_f64()
        .unwrap();
    assert_eq!(crater, metres(64, 64) + 5.0);
    let edits = server.ok("terrain.edits", json!({}));
    assert_eq!(edits["edits"].as_array().unwrap().len(), 0, "{edits}");
    assert!(server.finish());

    // Again: nothing to take up, no tile written, nothing changed.
    let out = json_of(&["project", "bake-terrain", &text(&map)]);
    assert_eq!(out["bake"]["edits_baked"], 0, "{out}");
    assert_eq!(out["bake"]["tiles_changed"], 0, "{out}");
    assert_eq!(out["heightmap_tiles_written"], 0, "{out}");
    assert_eq!(out["unchanged"], true, "{out}");
    for (tx, tz) in [(1, 0), (0, 1), (1, 1)] {
        assert_eq!(
            fs::metadata(tile(&map, tx, tz))
                .unwrap()
                .modified()
                .unwrap(),
            long_ago,
            "tile ({tx}, {tz}) was not rewritten"
        );
    }
}

#[test]
fn bake_terrain_needs_a_project_folder() {
    let temp = Temp::new("bake-terrain-usage");
    let ran = bake_terrain(&temp.path("nowhere"), &[]);
    assert_ne!(ran.code, 0);
    assert!(ran.err.contains("nowhere"), "{}", ran.err);
    // Without a folder: the usage, naming the folder.
    let ran = run(&["project", "bake-terrain"]);
    assert_ne!(ran.code, 0);
    assert!(ran.err.contains("project folder DIR"), "{}", ran.err);
    let ran = run(&["project", "frobnicate"]);
    assert_ne!(ran.code, 0);
    assert!(ran.err.contains("bake-terrain"), "{}", ran.err);
    let ran = run(&["project", "--help"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("bake-terrain"), "{}", ran.out);
}
