//! Tumble, the physics puzzle of `examples/tumble`, through the built binary: the level is
//! what its `build.json` builds, its `playthrough.json` (three `body.impulse` throws) wins it
//! with a pinned state hash that a second run repeats, `playthrough-person.json` wins it as a
//! person plays (`sim.input` only: `interact` takes a ball, the primary action charges and
//! throws), three wasted balls lose it, and its HUD profile reads the game's variables, what
//! the thrower holds and its aim arc through the pack.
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
const TUMBLE_HASH: &str = "bd4d9db471420654";

/// The state hash after three balls lobbed at the foot of the plinth and 30 s in all.
const TUMBLE_LOST_HASH: &str = "d80ddfc154e97718";

/// The state hash after the person's playthrough (`playthrough-person.json`: two balls taken
/// and thrown, the second clears the plinth) and 30 s in all. Re-pinned on 2026-12-19
/// (`24f3d7e1fc62b76e` before): a held body now hangs where the arms reach it
/// (`gamecraft_sim::HOLD_AHEAD_M` 0.25 to 0.10 m, and ahead by its reach towards the
/// character instead of its bounding radius; `design/characters.md`, *Carrying a body*), so
/// the throws leave from another point; the other two hashes hold nothing, and did not move
/// (and an item let go of still appears at arm's length, `LET_GO_AHEAD_M`).
const TUMBLE_PERSON_HASH: &str = "1af3104fe5794b3f";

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

/// A person wins: the thrower takes each ball with `interact`, aims with `face` and
/// `pitch_deg`, charges with the primary action and lets it go; the second throw clears the
/// plinth, the third ball is never needed. `sim.input` and `sim.step` only.
#[test]
fn tumble_is_won_by_a_person_who_picks_the_balls_up_and_throws_them() {
    let script = text(&game().join("playthrough-person.json"));
    let lines: Vec<(String, Value)> =
        serde_json::from_str(&std::fs::read_to_string(&script).unwrap()).unwrap();
    assert!(
        lines
            .iter()
            .all(|(c, _)| c == "sim.input" || c == "sim.step"),
        "a person plays with input only: {lines:?}"
    );
    let first = play(&script, "30");
    assert_eq!(status(&first, "clear"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]));
    assert_eq!(first["problems"], json!([]));
    assert_eq!(first["hash"], TUMBLE_PERSON_HASH, "golden hash changed");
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
fn tumble_hud_shows_the_counts_while_playing_and_what_the_thrower_holds() {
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
    // The profile reads the document's variables; the start menu is open (`phase` is 0), so
    // nothing of the game is drawn over it.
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
    let drawn = |state: &Value, bind: &str| {
        state["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bind"] == bind)
            .map(|w| w["drawn"].as_bool().unwrap())
            .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))
    };
    for bind in [
        "var.balls_left",
        "var.crates_on",
        "var.off",
        "held.body",
        "throw.charge",
    ] {
        assert!(
            !drawn(&before, bind),
            "{bind} drawn over the start menu: {before}"
        );
    }
    // Play: the counters show; what it holds shows while it holds a body.
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    let playing = s.ok("hud.state", json!({"profile": "tumble"}));
    for bind in ["var.balls_left", "var.crates_on", "var.off"] {
        assert!(drawn(&playing, bind), "{bind} not drawn in play: {playing}");
    }
    assert!(
        !drawn(&playing, "held.body")
            && !drawn(&playing, "throw.charge")
            && !drawn(&playing, "throw.arc"),
        "nothing held yet: {playing}"
    );
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 60}));
    // The ball straight ahead: the nearest one it reaches and faces.
    let at = s.ok("entity.get", json!({"id": "Ball 2"}))["position"].clone();
    s.ok(
        "sim.input",
        json!({"entity": "Thrower", "face": [at[0], at[2]]}),
    );
    s.ok("sim.step", json!({"ticks": 6}));
    s.ok("sim.input", json!({"entity": "Thrower", "interact": true}));
    s.ok("sim.step", json!({"ticks": 1}));
    s.ok("sim.input", json!({"entity": "Thrower", "interact": false}));
    s.ok("sim.step", json!({"ticks": 1}));
    let held = s.ok("hud.state", json!({"profile": "tumble"}));
    let (value, text) = widget(&held, "held.body");
    assert_eq!(value, "Ball 2", "{held}");
    assert_eq!(
        text, "Holding Ball 2: hold the left mouse button to charge",
        "{held}"
    );
    assert!(
        drawn(&held, "held.body") && drawn(&held, "throw.arc"),
        "{held}"
    );
    let arc = held["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == "throw.arc")
        .unwrap();
    let points = arc["points"].as_array().unwrap();
    assert!(points.len() >= 3, "{arc}");
    assert!(
        (points[0][1].as_f64().unwrap() - 1.25).abs() < 1e-9,
        "{points:?}"
    );
    assert_eq!(widget(&held, "throw.charge").0, 0.0, "{held}");
    // The charge climbs with the primary action held, and the arc reaches further.
    s.ok(
        "sim.input",
        json!({"entity": "Thrower", "face": [-0.6, 0.2], "pitch_deg": 10, "fire": true}),
    );
    s.ok("sim.step", json!({"ticks": 30}));
    let charged = s.ok("hud.state", json!({"profile": "tumble"}));
    assert!(
        (widget(&charged, "throw.charge").0.as_f64().unwrap() - 0.5).abs() < 1e-9,
        "{charged}"
    );
    let far = charged["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == "throw.arc")
        .unwrap()["points"]
        .as_array()
        .unwrap()
        .len();
    assert!(
        far > points.len(),
        "{far} points half charged against {points:?}"
    );
    // Let go: the ball is gone from the hands and the widgets with it.
    s.ok("sim.input", json!({"entity": "Thrower", "fire": false}));
    s.ok("sim.step", json!({"ticks": 2}));
    let thrown = s.ok("hud.state", json!({"profile": "tumble"}));
    assert!(!drawn(&thrown, "held.body"), "{thrown}");
    assert!(!drawn(&thrown, "throw.arc"), "{thrown}");
    assert!(s.finish());
}
