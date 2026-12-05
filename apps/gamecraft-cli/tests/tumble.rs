//! Tumble, the physics puzzle of `examples/tumble`, through the built binary: the level is
//! what its `build.json` builds, its `playthrough.json` wins it with a pinned state hash that a
//! second run repeats, three wasted balls lose it, and its HUD profile reads the game's
//! variables through the pack.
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

/// The example's directory.
fn game() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join("tumble")
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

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

/// Runs the binary and parses its one JSON answer; it must exit with code 0.
fn json_of(args: &[&str]) -> Value {
    let ran = run(args);
    assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
    serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{args:?}: not JSON: {e}"))
}

/// Plays the committed world with a script on to `seconds`: the final state.
fn play(script: &str, seconds: &str) -> Value {
    json_of(&[
        "play",
        &text(&game().join("world.gamecraft")),
        "--script",
        script,
        "--seconds",
        seconds,
    ])
}

fn status(state: &Value, id: &str) -> String {
    state["objectives"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .unwrap_or_else(|| panic!("no objective {id}: {state}"))["status"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn tumble_world_is_what_its_build_script_builds() {
    let dir = game();
    let temp = Temp::new("tumble-build");
    let built = temp.path("world.gamecraft");
    let ran = run(&[
        "run",
        "--new",
        r#"{"name": "Tumble", "seed": 3}"#,
        "--script",
        &text(&dir.join("build.json")),
        "--out",
        &text(&built),
    ]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let fresh = run(&["info", &text(&built)]);
    let committed = run(&["info", &text(&dir.join("world.gamecraft"))]);
    assert_eq!(fresh.code, 0, "{}", fresh.err);
    assert_eq!(committed.code, 0, "{}", committed.err);
    assert!(
        fresh.out == committed.out,
        "tumble: world.gamecraft is not what build.json builds; rebuild it with the command in the README"
    );
}

/// The state hash after the Tumble playthrough (three throws, the last at 11 s) and 30 s in
/// all. A change means the simulation, the triggers or the world of the example changed.
const TUMBLE_HASH: &str = "a02146b404e4b4e6";

/// The state hash after three balls lobbed at the foot of the plinth and 30 s in all.
const TUMBLE_LOST_HASH: &str = "266e16708cfcbce3";

#[test]
fn tumble_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game().join("playthrough.json"));
    let first = play(&script, "30");
    assert_eq!(status(&first, "clear"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]));
    assert_eq!(first["problems"], json!([]));
    assert_eq!(first["hash"], TUMBLE_HASH, "golden hash changed");
    let second = play(&script, "30");
    assert_eq!(first["hash"], second["hash"]);
}

/// The project folder is the same world as the file: it plays to the same hash.
#[test]
fn tumble_as_a_project_plays_to_the_same_hash() {
    let script = text(&game().join("playthrough.json"));
    let state = json_of(&[
        "play",
        &text(&game()),
        "--script",
        &script,
        "--seconds",
        "30",
    ]);
    assert_eq!(status(&state, "clear"), "done", "{state}");
    assert_eq!(state["hash"], TUMBLE_HASH, "{state}");
}

#[test]
fn tumble_is_lost_by_three_wasted_balls() {
    let temp = Temp::new("tumble-lose");
    // Three soft lobs that land at the foot of the plinth.
    let script = temp.write(
        "lose.json",
        &json!([
            ["sim.step", {"seconds": 1}],
            ["body.impulse", {"entity": "Ball 1", "impulse_ns": [0, 60, -20]}],
            ["sim.step", {"seconds": 5}],
            ["body.impulse", {"entity": "Ball 2", "impulse_ns": [0, 60, -20]}],
            ["sim.step", {"seconds": 5}],
            ["body.impulse", {"entity": "Ball 3", "impulse_ns": [0, 60, -20]}]
        ])
        .to_string(),
    );
    let state = play(&text(&script), "30");
    assert_eq!(status(&state, "clear"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]));
    assert_eq!(state["hash"], TUMBLE_LOST_HASH, "golden hash changed");
}

/// The value a profile's widget reads for a binding, and its text.
fn widget(state: &Value, bind: &str) -> (Value, String) {
    let widget = state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"));
    (
        widget["value"].clone(),
        widget["text"].as_str().unwrap_or("").to_owned(),
    )
}

#[test]
fn tumble_hud_shows_the_balls_and_the_crates_that_are_left() {
    let dir = Temp::new("tumble-hud");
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
    copy_tree(&game(), &dir.path("tumble"));
    s.ok("project.open", json!({"path": "tumble"}));
    // Before the first throw the profile reads the document's variables.
    let before = s.ok("hud.state", json!({"profile": "tumble"}));
    assert_eq!(
        widget(&before, "var.balls_left"),
        (json!(3.0), "Balls left: 3".to_owned()),
        "{before}"
    );
    assert_eq!(
        widget(&before, "var.crates_on"),
        (json!(11.0), "Crates on the plinth: 11".to_owned()),
        "{before}"
    );
    assert_eq!(
        widget(&before, "var.off"),
        (json!(0.0), "Bodies off: 0".to_owned()),
        "{before}"
    );
    // The playthrough, command by command.
    s.ok("sim.start", json!({}));
    let script: Value =
        serde_json::from_str(&std::fs::read_to_string(game().join("playthrough.json")).unwrap())
            .unwrap();
    for step in script.as_array().unwrap() {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    s.ok("sim.step", json!({"seconds": 1}));
    let after = s.ok("hud.state", json!({"profile": "tumble"}));
    assert_eq!(
        widget(&after, "var.balls_left"),
        (json!(0.0), "Balls left: 0".to_owned()),
        "{after}"
    );
    assert_eq!(
        widget(&after, "var.crates_on"),
        (json!(0.0), "Crates on the plinth: 0".to_owned()),
        "{after}"
    );
    assert_eq!(
        widget(&after, "var.off"),
        (json!(13.0), "Bodies off: 13".to_owned()),
        "{after}"
    );
    assert!(
        after["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["drawn"] == true),
        "{after}"
    );
    assert!(s.finish());
}
