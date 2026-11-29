//! A world file exported with its assets plays from the command line: `run FILE` opens it
//! through `file.open`, which reads the tiles of its heightmap beside the file, so the same
//! steps end on the state hash of the project the file came from; without the tiles the run
//! says which is missing, and the step that needs the ground fails.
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
use std::path::Path;

/// Samples a side of the test's heightmap: 257 over 512 m, 2 m apart, four tiles.
const N: usize = 257;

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

/// The steps every run plays: the start, a walk of three seconds, the state.
const STEPS: [&str; 8] = [
    "--cmd",
    "sim.start",
    "--cmd",
    "sim.input",
    "--params",
    r#"{"entity": "Scout", "forward": 1}"#,
    "--cmd",
    "sim.step",
];

/// `gamecraft-cli run FILE` with [`STEPS`] and a `sim.state` at the end: it must exit with
/// 0; its stdout lines as JSON (one per step, the state the last).
fn played(dir: &Path, file: &Path) -> Vec<Value> {
    let file = file.display().to_string();
    let mut args: Vec<&str> = vec!["run", &file];
    args.extend(STEPS);
    args.extend(["--params", r#"{"ticks": 180}"#, "--cmd", "sim.state"]);
    let ran = run_in(dir, &args);
    assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
    ran.json_lines()
}

#[test]
fn run_plays_an_export_on_the_tiles_beside_it_to_the_projects_state_hash() {
    let dir = Temp::new("world-file-heightmap");
    fs::write(dir.path("dem.pgm"), pgm16(N, N, raw)).unwrap();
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
    s.ok("file.new", json!({"name": "Map", "seed": 1}));
    let imported = s.ok(
        "terrain.import",
        json!({"path": "dem.pgm", "scale_m": 0.5, "offset_m": -10.0, "size_m": 512}),
    );
    assert_eq!(imported["tiles"], 4, "{imported}");
    s.ok(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"}]}),
    );
    let map = dir.path("map");
    let made = s.ok(
        "project.new",
        json!({"path": map.display().to_string(), "id": "map", "name": "Map", "world": "main"}),
    );
    assert_eq!(made["terrain"]["heightmap"]["tiles"], 4, "{made}");
    // The same world as two files: one with its assets (the tiles beside it), one alone.
    fs::create_dir_all(dir.path("out")).unwrap();
    let file = dir.path("out/map.gamecraft");
    let exported = s.ok(
        "project.export",
        json!({"path": file.display().to_string(), "with_assets": true}),
    );
    assert_eq!(
        exported["heightmap"]["files"].as_array().map(Vec::len),
        Some(4),
        "{exported}"
    );
    let bare = dir.path("bare.gamecraft");
    let alone = s.ok(
        "project.export",
        json!({"path": bare.display().to_string()}),
    );
    assert_eq!(alone["heightmap"], Value::Null, "{alone}");
    assert!(s.finish());

    // From the project, and from the file beside its tiles: the same walk, the same hash.
    let from_project = played(&dir.0, &map);
    let from_file = played(&dir.0, &file);
    assert_eq!(from_project.len(), 4, "{from_project:?}");
    assert_eq!(from_file.len(), 4, "{from_file:?}");
    assert_eq!(from_project[3]["playing"], true, "{from_project:?}");
    assert_eq!(from_file[3]["hash"], from_project[3]["hash"]);
    assert_eq!(from_file[3]["characters"], from_project[3]["characters"]);
    // The walk was on the ground: the Scout left its place, at a height of the heightmap.
    let position = &from_file[3]["characters"][0]["position"];
    assert!(
        position[0].as_f64() != Some(0.0) || position[2].as_f64() != Some(0.0),
        "{position}"
    );
    let y = position[1].as_f64().expect("a number");
    assert!(
        metres(0, 0) - 1.0 <= y && y <= metres(N - 1, N - 1) + 3.0,
        "{y}"
    );

    // Without the tiles beside the file: the run says which tile is missing, and the step
    // that needs the ground fails with the reason there is none.
    let ran = run_in(
        &dir.0,
        &["run", bare.to_str().unwrap(), "--cmd", "sim.start"],
    );
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(
        ran.err.contains("tile (0, 0) (`tile_0_0.bin`)")
            && ran.err.contains("terrain/heightmap/tile_0_0.bin")
            && ran.err.contains("no ground"),
        "{}",
        ran.err
    );
    assert!(ran.err.contains("heightmap has no samples"), "{}", ran.err);
    assert!(ran.out.trim().is_empty(), "nothing was played: {}", ran.out);
}
