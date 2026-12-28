//! Kindle Isle, the two-player game of `examples/kindle-isle`, through the built binary: the
//! world is what its `build.json` builds, its `playthrough.json` (two agents: Senne lights
//! his middle brazier, Liese her three) ends the round 3 to 1 on a pinned state hash that a
//! second run repeats, the project folder plays to the same hash, the HUD shows the clock,
//! the scores and the lantern in a character's hands, the HUD lights a brazier a point and the
//! result is a card that rematches, the players are the engine's mannequin in the colour of
//! their side, and the same inputs played by two
//! headless peers over a lossy relay end on that hash too (`docs/design/rollback.md`), or, when
//! the machine held one of them up, on the hash of the records they really gave
//! (`common/peers.rs`): the peers' records are `plans/seat0.json` and `plans/seat1.json`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// The example's directory, which is its project.
fn game() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join("kindle-isle")
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// Runs the binary and parses its one JSON answer; it must exit with code 0.
fn json_of(args: &[&str]) -> Value {
    let ran = run(args);
    assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
    serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{args:?}: not JSON: {e}"))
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

/// The round lasts 1440 ticks in the playthrough: the first lantern appears at 4 s, the
/// fourth brazier is lit at 23 s, and the result stands from then (ten seconds).
const END_TICKS: &str = "1440";

/// The state hash after the Kindle Isle round (Senne's middle brazier, Liese's three) and 1440
/// ticks in all. A change means the simulation, the judge's scripts or the world of the
/// example changed.
///
/// It moved on 2026-12-19, from `89dc7a18364c3f6f`, when the world changed for the polish of
/// the game: the players got their models, the lantern became a prefab with its frame and
/// handle and a smaller glow, every brazier a bowl and a flame that carries its embers, the
/// result's Rematch a declared action the judge's script reads, and the pack's keys their
/// `kindle_isle.` names. The round itself
/// plays as before: over the control channel, the old world and the new one stepped
/// tick by tick with the same records light the same brazier at the same tick (438, 738,
/// 1068, 1410), bring and take every lantern at the same tick, and end every thirtieth tick
/// on the same poses (`lanternspolish-report.md`).
///
/// It moved on 2026-12-20, from `b669103ba0c9cfae`, when the lantern prefab said it is carried
/// in one hand (`carry: "one_hand"` of its `body`): the hash is taken over the document's text,
/// and the word is in it. The round plays as before, stepped over the control channel: the same
/// four lit ticks, every lantern taken and put down at the same tick, the same poses on every
/// tick; what differs is `held.carry` of `sim.state` and `entity.get` (`one_hand`, it said
/// `two_hands`), which the window draws (`kindlename-report.md`).
const KINDLE_ISLE_HASH: &str = "ffc5f1ef97436f5b";

#[test]
fn kindle_isle_world_is_what_its_build_script_builds() {
    let dir = game();
    let temp = Temp::new("kindle-isle-build");
    let built = temp.path("world.gamecraft");
    let ran = run(&[
        "run",
        "--new",
        r#"{"name": "Kindle Isle", "seed": 11}"#,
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
        "kindle-isle: world.gamecraft is not what build.json builds; rebuild it with \
         tools/make_project.sh (the README says how)"
    );
}

#[test]
fn kindle_isle_is_won_3_to_1_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game().join("playthrough.json"));
    let first = json_of(&[
        "play",
        &text(&game().join("world.gamecraft")),
        "--script",
        &script,
        "--ticks",
        END_TICKS,
    ]);
    assert_eq!(first["tick"], 1440, "{first}");
    assert_eq!(status(&first, "match"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(first["problems"], json!([]), "{first}");
    assert_eq!(first["hash"], KINDLE_ISLE_HASH, "golden hash changed");
    let second = json_of(&[
        "play",
        &text(&game().join("world.gamecraft")),
        "--script",
        &script,
        "--ticks",
        END_TICKS,
    ]);
    assert_eq!(first["hash"], second["hash"]);
}

/// The project folder is the same world as the file: it plays to the same hash.
#[test]
fn kindle_isle_as_a_project_plays_to_the_same_hash() {
    let state = json_of(&[
        "play",
        &text(&game()),
        "--script",
        &text(&game().join("playthrough.json")),
        "--ticks",
        END_TICKS,
    ]);
    assert_eq!(status(&state, "match"), "done", "{state}");
    assert_eq!(state["hash"], KINDLE_ISLE_HASH, "{state}");
}

/// A variable of the world after the playthrough, over the control channel.
fn var_after_playthrough(name: &str) -> Value {
    let dir = Temp::new("kindle-isle-vars");
    let mut s = Server::start(
        "serve",
        &["--file", &text(&game().join("world.gamecraft"))],
        &dir.0,
    );
    s.ok("sim.start", json!({}));
    let steps: Vec<(String, Value)> =
        serde_json::from_str(&std::fs::read_to_string(game().join("playthrough.json")).unwrap())
            .unwrap();
    for (command, params) in &steps {
        s.ok(command, params.clone());
    }
    let world = s.ok("world.inspect", json!({"entities": false}));
    let state = s.ok("sim.state", json!({}));
    assert_eq!(state["hash"], KINDLE_ISLE_HASH, "{state}");
    assert!(s.finish(), "serve did not end well");
    world["vars"][name].clone()
}

#[test]
fn kindle_isle_round_ends_on_the_result_with_the_scores_and_the_winner() {
    assert_eq!(var_after_playthrough("phase"), json!(3.0));
    assert_eq!(var_after_playthrough("score_w"), json!(3.0));
    assert_eq!(var_after_playthrough("score_e"), json!(1.0));
    assert_eq!(var_after_playthrough("winner"), json!("Liese"));
}

/// Gives the records of a seat as a session takes them, in order: a peer sends a record two
/// ticks before the tick it is for, and a session takes it the tick before.
fn give_records(s: &mut Server, plan: &[Value]) {
    for record in plan {
        let (Some(tick), Some(input)) = (record["tick"].as_u64(), record["input"].as_object())
        else {
            panic!("a record of the seat is not `{{tick, input}}`: {record}")
        };
        let step = s.ok("sim.state", json!({}))["tick"].as_u64().unwrap();
        if tick + 1 > step {
            s.ok("sim.step", json!({"ticks": tick + 1 - step}));
        }
        s.ok("sim.input", json!(input));
    }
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

fn drawn(state: &Value, bind: &str) -> bool {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .map(|w| w["drawn"].as_bool().unwrap())
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))
}

#[test]
fn kindle_isle_hud_shows_the_clock_the_scores_and_the_lantern_in_hands() {
    let dir = Temp::new("kindle-isle-hud");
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
    copy_tree(&game(), &dir.path("kindle-isle"));
    s.ok("project.open", json!({"path": "kindle-isle"}));
    // The start menu is open (`phase` is 0): nothing of the game is drawn over it.
    let before = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    for bind in [
        "var.time_left",
        "var.time_text",
        "var.score_w",
        "var.score_e",
        "var.lit_w1",
        "var.lit_w2",
        "var.lit_w3",
        "var.lit_e1",
        "var.lit_e2",
        "var.lit_e3",
        "held.body",
        "throw.charge",
    ] {
        assert!(
            !drawn(&before, bind),
            "{bind} drawn over the start menu: {before}"
        );
    }
    // Liese runs to the stone with the records of her seat; the round runs by the world's
    // own clock: the clock counts down and both scores show.
    s.ok("sim.start", json!({}));
    let plan: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(game().join("plans/seat0.json")).unwrap())
            .unwrap();
    let press = plan
        .iter()
        .position(|r| r["input"]["interact"] == json!(true))
        .unwrap();
    assert_eq!(plan[press + 1]["input"]["interact"], json!(false));
    give_records(&mut s, &plan[..2]);
    s.ok("sim.step", json!({"ticks": 111}));
    let playing = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    for bind in [
        "var.time_left",
        "var.time_text",
        "var.score_w",
        "var.score_e",
    ] {
        assert!(drawn(&playing, bind), "{bind} not drawn in play: {playing}");
    }
    assert_eq!(
        widget(&playing, "var.time_text"),
        (json!("2:57"), "2:57".to_owned()),
        "{playing}"
    );
    assert_eq!(
        widget(&playing, "var.score_w"),
        (json!(0.0), "Liese: 0".to_owned()),
        "{playing}"
    );
    assert_eq!(
        widget(&playing, "var.score_e"),
        (json!(0.0), "Senne: 0".to_owned()),
        "{playing}"
    );
    assert!(
        !drawn(&playing, "held.body") && !drawn(&playing, "throw.arc"),
        "nothing held yet: {playing}"
    );
    // A metre and a fifth from the stone she takes the lantern that lies on it, with the
    // records of her seat up to the press and its release: what she holds shows, and the arc
    // and the charge with it.
    give_records(&mut s, &plan[2..=press + 1]);
    s.ok("sim.step", json!({"ticks": 2}));
    let held = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    let (value, _) = widget(&held, "held.body");
    assert_eq!(value, "Lantern 1", "{held}");
    assert!(
        drawn(&held, "held.body") && drawn(&held, "throw.arc"),
        "{held}"
    );
    assert_eq!(widget(&held, "throw.charge").0, 0.0, "{held}");
    let arc = held["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == "throw.arc")
        .unwrap();
    assert!(arc["points"].as_array().map_or(0, Vec::len) >= 3, "{arc}");
    s.kill();
}

// ------------------------------------------------------------------------- the polish (2026-12-19)

/// The image a profile's icon widget shows for a binding (a pack path, `icons/...`).
fn image(state: &Value, bind: &str) -> String {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .map(|w| w["image"].as_str().unwrap_or("").to_owned())
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))
}

/// Gives the playthrough's steps from `step` on, whole ones, until the simulation's tick is
/// `tick` or past it; `step` is left where the next call goes on (a call that began again at
/// the first step would give the opening moves a second time).
fn play_to(s: &mut Server, step: &mut usize, tick: u64) {
    let steps: Vec<(String, Value)> =
        serde_json::from_str(&std::fs::read_to_string(game().join("playthrough.json")).unwrap())
            .unwrap();
    let mut at = s.ok("sim.state", json!({}))["tick"].as_u64().unwrap();
    while *step < steps.len() && at < tick {
        let (command, params) = &steps[*step];
        *step += 1;
        s.ok(command, params.clone());
        at = s.ok("sim.state", json!({}))["tick"].as_u64().unwrap();
    }
}

/// A project keeps a prefab as a file beside its worlds (`prefabs/<id>.json`), and the game's
/// folder is a project: without that file the lantern is never spawned in it, and nobody can
/// take one (it was missing on 2026-12-19: the world as a file played the round, the game as a
/// project stood still). The file is the prefab the world document holds.
#[test]
fn the_project_folder_keeps_the_lantern_prefab() {
    let world: Value =
        serde_json::from_str(&std::fs::read_to_string(game().join("world.gamecraft")).unwrap())
            .unwrap();
    let document = world["prefabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "lantern")
        .unwrap();
    let path = game().join("prefabs").join("lantern.json");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(file["gamecraft_prefab"], json!(1));
    for key in ["id", "name", "components", "children"] {
        assert_eq!(file[key], document[key], "{key}: {}", path.display());
    }
    let parts: Vec<&str> = file["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        parts,
        [
            "Frame",
            "Base",
            "Top",
            "Handle West",
            "Handle East",
            "Handle Top"
        ]
    );
    // Every part is for the eye alone: the glass box alone collides.
    for part in file["children"].as_array().unwrap() {
        assert_eq!(part["components"][0]["solid"], json!(false));
    }
    assert_eq!(file["components"][0]["solid"], json!(true));
}

/// The lantern is carried in **one hand**, by its handle, as a lantern is: the pack says so
/// (`carry: "one_hand"` on the prefab's `body`; 2026-12-20). The engine's default would give it
/// to both hands, however light it is: a box of 0.22 x 0.32 x 0.22 m reaches 0.223 m from its
/// centre, over `CARRY_ONE_HAND_MAX_M` (0.2 m). The style is a read of the simulation
/// (`Sim::carry`), in no state on its own; but the word is in the document and the state hash
/// is taken over the document's text, so the round's pinned hash moved with it (`KINDLE_ISLE_HASH`
/// says when and why: the round itself is the same tick for tick).
#[test]
fn the_lantern_is_carried_in_one_hand() {
    // The script that builds the world, the world it built and the project's file of the
    // prefab all say so, in the body the glass box is.
    let script: Value =
        serde_json::from_str(&std::fs::read_to_string(game().join("build.json")).unwrap()).unwrap();
    let step = script
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s[0] == "prefab.add" && s[1]["id"] == "lantern")
        .unwrap_or_else(|| panic!("no prefab.add of the lantern: build.json"));
    let world: Value =
        serde_json::from_str(&std::fs::read_to_string(game().join("world.gamecraft")).unwrap())
            .unwrap();
    let in_world = world["prefabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "lantern")
        .unwrap();
    let file: Value = serde_json::from_str(
        &std::fs::read_to_string(game().join("prefabs").join("lantern.json")).unwrap(),
    )
    .unwrap();
    for (path, prefab) in [
        ("build.json", &step[1]),
        ("world.gamecraft", in_world),
        ("prefabs/lantern.json", &file),
    ] {
        let body = prefab["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "body")
            .unwrap_or_else(|| panic!("the lantern has no body: {path}"));
        assert_eq!(body["carry"], json!("one_hand"), "{path}");
        assert_eq!(body["mass_kg"], 2.0, "{path}");
    }

    // And the simulation says so while a player holds one: Liese runs to the stone with the
    // records of her seat, takes the first lantern, and what she holds is carried in one
    // hand, in the world as a file and in the project's folder alike.
    let plan: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(game().join("plans/seat0.json")).unwrap())
            .unwrap();
    let press = plan
        .iter()
        .position(|r| r["input"]["interact"] == json!(true))
        .unwrap();
    assert_eq!(plan[press + 1]["input"]["interact"], json!(false));
    let file_dir = Temp::new("kindle-isle-carry");
    let mut as_file = Server::start(
        "serve",
        &["--file", &text(&game().join("world.gamecraft"))],
        &file_dir.0,
    );
    let project_dir = Temp::new("kindle-isle-carry-project");
    let root = project_dir.0.display().to_string();
    let mut as_project = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &project_dir.0,
    );
    copy_tree(&game(), &project_dir.path("kindle-isle"));
    as_project.ok("project.open", json!({"path": "kindle-isle"}));
    fn carried_in_one_hand(s: &mut Server, plan: &[Value], press: usize) {
        s.ok("sim.start", json!({}));
        give_records(s, &plan[..=press + 1]);
        s.ok("sim.step", json!({"ticks": 2}));
        let state = s.ok("sim.state", json!({}));
        let liese = state["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Liese")
            .unwrap_or_else(|| panic!("no Liese in sim.state: {state}"));
        let lantern = s.ok("entity.get", json!({"id": "Lantern 1"}))["id"].clone();
        assert_eq!(liese["held"]["body"], lantern, "{state}");
        assert_eq!(liese["held"]["carry"]["style"], "one_hand", "{state}");
        let liese = s.ok("entity.get", json!({"id": "Liese"}));
        assert_eq!(liese["held"]["carry"]["style"], "one_hand", "{liese}");
    }
    carried_in_one_hand(&mut as_file, &plan, press);
    assert!(as_file.finish(), "serve did not end well");
    carried_in_one_hand(&mut as_project, &plan, press);
    assert!(as_project.finish(), "serve did not end well");
}

/// The ids of the elements of a list of a menu's view.
fn ids_of(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect()
}

/// The ids of the elements of the open menu's `list` (its foot).
fn ids<'a>(ui: &'a Value, list: &str) -> Vec<&'a str> {
    ids_of(&ui[list])
}

/// The actions on for the character of id `id` in `sim.state`: null when none is.
fn actions_of(s: &mut Server, id: &Value) -> Value {
    s.ok("sim.state", json!({}))["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| &c["id"] == id)
        .unwrap_or_else(|| panic!("no character {id}"))
        .get("actions")
        .cloned()
        .unwrap_or(Value::Null)
}

const ICONS: [&str; 6] = [
    "var.lit_w1",
    "var.lit_w2",
    "var.lit_w3",
    "var.lit_e1",
    "var.lit_e2",
    "var.lit_e3",
];

#[test]
fn the_hud_lights_a_brazier_a_point_and_the_result_is_a_card_that_rematches() {
    let dir = Temp::new("kindle-isle-result");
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
    copy_tree(&game(), &dir.path("kindle-isle"));
    s.ok("project.open", json!({"path": "kindle-isle"}));
    s.ok("sim.start", json!({}));
    // Over the start menu no brazier is drawn; in play all six are, dark until lit.
    let before = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    for bind in ICONS {
        assert!(
            !drawn(&before, bind),
            "{bind} drawn over the start menu: {before}"
        );
    }
    // Thirteen seconds in: Senne's middle brazier lit at tick 438 and Liese's second at 738,
    // by the playthrough; the other four are dark.
    let mut step = 0;
    play_to(&mut s, &mut step, 800);
    let playing = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    for bind in ICONS {
        assert!(drawn(&playing, bind), "{bind} not drawn in play: {playing}");
    }
    for bind in ["var.lit_e2", "var.lit_w2"] {
        assert_eq!(image(&playing, bind), "icons/brazier-lit.png", "{playing}");
    }
    for bind in ["var.lit_w1", "var.lit_w3", "var.lit_e1", "var.lit_e3"] {
        assert_eq!(image(&playing, bind), "icons/brazier-dark.png", "{playing}");
    }
    // The end: the result is a card in the winner's colour, the score as lit braziers (three
    // to one), the line of the win and not the one of a draw, and two buttons.
    play_to(&mut s, &mut step, 1440);
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["open"], json!(true), "{ui}");
    assert_eq!(ui["menu"], "result");
    assert_eq!(ui["screen"], "result");
    assert_eq!(ui["card"], json!(true), "{ui}");
    assert_eq!(ui["tint"], json!([0.45, 0.78, 1.0, 1.0]), "{ui}");
    assert_eq!(ui["title"], "The round is over");
    assert_eq!(ids_of(&ui["columns"][0]), ["score", "won"], "{ui}");
    assert_eq!(
        ids(&ui["columns"][0].as_array().unwrap()[0], "rows"),
        ["score_w", "score_e"]
    );
    let score = &ui["columns"][0].as_array().unwrap()[0];
    assert_eq!(score["kind"], "score", "{score}");
    assert_eq!(score["of"], 3);
    assert_eq!(
        score["images"],
        json!(["icons/brazier-lit.png", "icons/brazier-dark.png"])
    );
    assert_eq!(score["rows"][0]["lit"], 3, "{score}");
    assert_eq!(score["rows"][0]["points"], 3.0);
    assert_eq!(score["rows"][0]["color"], json!([0.45, 0.78, 1.0, 1.0]));
    assert_eq!(score["rows"][1]["lit"], 1, "{score}");
    assert_eq!(score["rows"][1]["text"], "Senne");
    let line = &ui["columns"][0].as_array().unwrap()[1];
    assert_eq!(line["text"], "Liese wins the round.", "{ui}");
    assert_eq!(ids(&ui, "foot"), ["again", "menu"], "{ui}");
    let foot = ui["foot"].as_array().unwrap();
    assert_eq!(foot[0]["text"], "Rematch");
    assert_eq!(foot[0]["act"], json!({"op": "press", "action": "rematch"}));
    assert_eq!(foot[1]["text"], "Menu");
    assert_eq!(foot[1]["act"], json!({"op": "restart"}));
    // Rematch, with the button's own act as the window sends it: the pack's `rematch` action
    // is on in the record of the player (the first character where no window names one), the
    // judge's script reads it within its six ticks, and the island is as it was and the next
    // round plays, with no menu over it and every brazier dark and out.
    let pressed = s.ok("ui.act", foot[0]["act"].clone());
    assert_eq!(
        pressed["sent"][0]["command"],
        json!("sim.input"),
        "{pressed}"
    );
    assert_eq!(pressed["refusal"], Value::Null, "{pressed}");
    s.ok("sim.step", json!({"ticks": 1}));
    let liese = s.ok("entity.get", json!({"id": "Liese"}))["id"].clone();
    assert_eq!(
        actions_of(&mut s, &liese),
        json!({"rematch": 1.0}),
        "the press is not in the record"
    );
    s.ok("sim.step", json!({"ticks": 6}));
    let world = s.ok("world.inspect", json!({"entities": false}));
    for (name, value) in [
        ("phase", json!(1.0)),
        ("score_w", json!(0.0)),
        ("score_e", json!(0.0)),
        ("lit_w1", json!(0.0)),
        ("lit_w2", json!(0.0)),
        ("lit_w3", json!(0.0)),
        ("lit_e1", json!(0.0)),
        ("lit_e2", json!(0.0)),
        ("lit_e3", json!(0.0)),
        ("time_left", json!(180.0)),
    ] {
        assert_eq!(world["vars"][name], value, "{name}: {world}");
    }
    assert_eq!(s.ok("ui.state", json!({}))["open"], json!(false));
    let playing = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    for bind in ICONS {
        assert!(drawn(&playing, bind), "{bind} not drawn in play: {playing}");
        assert_eq!(image(&playing, bind), "icons/brazier-dark.png", "{playing}");
    }
    // The window's next record turns the action off, as every record replaces the set.
    s.ok("sim.input", json!({"entity": "Liese", "actions": {}}));
    s.ok("sim.step", json!({"ticks": 1}));
    assert_eq!(actions_of(&mut s, &liese), Value::Null);
    let brazier = s.ok("entity.get", json!({"id": "West Brazier 2"}));
    let light = brazier["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "light")
        .unwrap_or_else(|| panic!("no light on the brazier: {brazier}"));
    assert_eq!(light["on"], json!(false), "{light}");
    // Nobody moves from here: the clock runs out at 0 to 0, a draw. The card says so, in the
    // colour of a draw, with no brazier lit; and Menu asks for the restart.
    let mut phase = 1.0;
    for _ in 0..40 {
        s.ok("sim.step", json!({"ticks": 600}));
        let world = s.ok("world.inspect", json!({"entities": false}));
        phase = world["vars"]["phase"].as_f64().unwrap();
        if phase == 3.0 {
            break;
        }
    }
    assert_eq!(phase, 3.0, "the round did not end at 0 to 0");
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ids_of(&ui["columns"][0]), ["score", "draw"], "{ui}");
    assert_eq!(
        ui["columns"][0].as_array().unwrap()[1]["text"],
        "A draw: neither lights a third brazier."
    );
    assert_eq!(ui["tint"], json!([0.3, 0.31, 0.36, 1.0]), "{ui}");
    let score = &ui["columns"][0].as_array().unwrap()[0];
    assert_eq!(
        (
            score["rows"][0]["lit"].clone(),
            score["rows"][1]["lit"].clone()
        ),
        (json!(0), json!(0))
    );
    // Menu plays again from the document: a host no window draws stops and starts the
    // simulation itself.
    let answer = s.ok("ui.act", ui["foot"].as_array().unwrap()[1]["act"].clone());
    let sent: Vec<&str> = answer["sent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["command"].as_str().unwrap())
        .collect();
    assert_eq!(sent, ["sim.stop", "sim.start"], "{answer}");
    let state = s.ok("sim.state", json!({}));
    assert_eq!(state["tick"], json!(0), "{state}");
    s.kill();
}

/// The element `id` of a menu's view (`ui.state`'s, or `ui.act`'s answer): in a column or in
/// the foot.
fn element<'a>(ui: &'a Value, id: &str) -> &'a Value {
    ui["columns"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c.as_array().unwrap().iter())
        .chain(ui["foot"].as_array().unwrap().iter())
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("no element {id} in the menu: {ui}"))
}

/// The text a `field` element shows, and the field the keys go to.
fn typed(ui: &Value, field: &str) -> (Value, Value) {
    (
        element(ui, field)["rows"][0]["text"].clone(),
        ui["focus"].clone(),
    )
}

/// The players type their names and the relay's addresses (2026-12-20): *Host a game* and
/// *Join a game* on the start screen open the screens `host` and `join` of the same menu, each
/// with a text field for the name and one for the relay's address (the host's since the same
/// day, the follow-up of the names), and the button of each screen passes what the fields hold
/// to `net.open` and `net.join` (`{"bind": "field.<id>"}`). Over the control channel, as an
/// agent does it, with the buttons' own `act` as the file gives it and the window sends it: the
/// menus are read when the project opens; the typed name and address are in the command's
/// parameters; a blank name is refused by the command naming `name`, before anything opens; and
/// a refusal is the menu's, shown while the screen stays. (The window's own path, a click on
/// the field and the keys, is `apps/gamecraft/tests/kindle_isle_peers.rs`, where a relay gets
/// them.)
#[test]
fn the_host_and_join_screens_pass_the_typed_names_to_the_relay_commands() {
    let dir = Temp::new("kindle-isle-names");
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
    copy_tree(&game(), &dir.path("kindle-isle"));
    s.ok("project.open", json!({"path": "kindle-isle"}));
    // The start screen: its two buttons open the screens and send nothing; the rest is as it
    // was (Two seats on this machine, Settings, Quit).
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(
        (ui["menu"].as_str(), ui["screen"].as_str()),
        (Some("start"), Some("start"))
    );
    for (id, screen) in [("host", "host"), ("join", "join"), ("two", "two")] {
        assert_eq!(
            element(&ui, id)["act"],
            json!({"op": "open", "menu": "start", "screen": screen}),
            "{id}"
        );
    }
    assert_eq!(
        element(&ui, "settings")["act"],
        json!({"op": "open", "menu": "settings"})
    );
    assert_eq!(element(&ui, "play")["act"]["command"], "var.set");
    assert_eq!(ids(&ui, "foot"), ["quit"]);
    assert_eq!(element(&ui, "quit")["act"], json!({"op": "quit"}));

    // The host screen: a line, the name (Liese by default, 16 characters at most), the relay's
    // address (as shipped, 64 characters at most) and the button that hosts; Back and Quit
    // under it.
    let host = s.ok("ui.act", element(&ui, "host")["act"].clone());
    assert_eq!(host["sent"], json!([]), "{host}");
    assert_eq!(
        (host["menu"].as_str(), host["screen"].as_str()),
        (Some("start"), Some("host"))
    );
    assert_eq!(
        ids_of(&host["columns"][0]),
        ["host1", "name", "address", "host"]
    );
    assert_eq!(host["title"], "Host a game");
    assert_eq!(element(&host, "name")["kind"], "field");
    assert_eq!(element(&host, "name")["max_chars"], 16);
    assert_eq!(
        element(&host, "name")["rows"][0]["act"],
        json!({"op": "focus", "field": "name"})
    );
    assert_eq!(typed(&host, "name"), (json!("Liese"), Value::Null));
    assert_eq!(element(&host, "address")["kind"], "field");
    assert_eq!(element(&host, "address")["max_chars"], 64);
    assert_eq!(
        element(&host, "address")["rows"][0]["act"],
        json!({"op": "focus", "field": "address"})
    );
    assert_eq!(typed(&host, "address").0, "ws://127.0.0.1:7100/");
    assert_eq!(
        element(&host, "host")["act"],
        json!({"op": "command", "command": "net.open", "params": {
            "relay": {"bind": "field.address"}, "peers": 2, "name": {"bind": "field.name"},
            "entities": ["Liese"]}})
    );
    assert_eq!(ids(&host, "foot"), ["back", "quit"]);
    assert_eq!(element(&host, "back")["act"], json!({"op": "back"}));

    // A name left empty: the button's command is refused naming `name`, before anything is
    // opened, and the refusal is the menu's while the screen stays.
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "name", "value": ""}),
    );
    assert_eq!(typed(&s.ok("ui.state", json!({})), "name").0, "");
    let pressed = s.ok("ui.act", element(&host, "host")["act"].clone());
    assert_eq!(pressed["sent"][0]["command"], "net.open");
    assert_eq!(pressed["sent"][0]["params"]["name"], "");
    assert_eq!(pressed["sent"][0]["ok"], false, "{pressed}");
    let refusal = pressed["refusal"]
        .as_str()
        .unwrap_or_else(|| panic!("{pressed}"));
    assert!(
        refusal.contains("`name`") && refusal.contains("1 to 64"),
        "{refusal}"
    );
    assert_eq!(refusal, pressed["sent"][0]["error"].as_str().unwrap());
    assert_eq!(s.ok("ui.state", json!({}))["screen"], "host");

    // Typed, the whole value for each character as the window sends it: the command gets the
    // name. (Nothing plays on a host no window draws, so net.open refuses until sim.start;
    // the window starts the world at the button. The name is in what was sent.)
    let mut value = String::new();
    for c in "Raven".chars() {
        value.push(c);
        s.ok(
            "ui.act",
            json!({"op": "type", "field": "name", "value": value}),
        );
    }
    assert_eq!(typed(&s.ok("ui.state", json!({})), "name").0, "Raven");
    let pressed = s.ok("ui.act", element(&host, "host")["act"].clone());
    assert_eq!(
        pressed["sent"][0]["params"],
        json!({"relay": "ws://127.0.0.1:7100/", "peers": 2, "name": "Raven", "entities": ["Liese"]})
    );
    assert_eq!(pressed["sent"][0]["ok"], false, "{pressed}");
    assert!(
        pressed["refusal"].as_str().unwrap().contains("sim.start"),
        "{pressed}"
    );
    // The relay another machine runs, as the host types it over the default: the command's
    // `relay` is it, and the name is still the one typed.
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "address", "value": "ws://192.168.1.20:7100/"}),
    );
    assert_eq!(
        typed(&s.ok("ui.state", json!({})), "address").0,
        "ws://192.168.1.20:7100/"
    );
    let pressed = s.ok("ui.act", element(&host, "host")["act"].clone());
    assert_eq!(
        pressed["sent"][0]["params"],
        json!({"relay": "ws://192.168.1.20:7100/", "peers": 2, "name": "Raven",
               "entities": ["Liese"]})
    );
    assert_eq!(pressed["sent"][0]["ok"], false, "{pressed}");
    assert!(
        pressed["refusal"].as_str().unwrap().contains("sim.start"),
        "{pressed}"
    );
    // The address field's cap too (64): refused naming the parameter, and the value stays.
    let long = s.reply(
        "ui.act",
        json!({"op": "type", "field": "address", "value": "ws://0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef/"}),
    );
    assert_eq!(long["ok"], false, "{long}");
    assert!(
        long["error"].as_str().unwrap().contains("`value`")
            && long["error"].as_str().unwrap().contains("at most 64"),
        "{long}"
    );
    assert_eq!(
        typed(&s.ok("ui.state", json!({})), "address").0,
        "ws://192.168.1.20:7100/"
    );
    // Past the field's cap: refused naming the parameter, and the value stays.
    let long = s.reply(
        "ui.act",
        json!({"op": "type", "field": "name", "value": "0123456789abcdefg"}),
    );
    assert_eq!(long["ok"], false, "{long}");
    assert!(
        long["error"].as_str().unwrap().contains("`value`")
            && long["error"].as_str().unwrap().contains("at most 16"),
        "{long}"
    );
    assert_eq!(typed(&s.ok("ui.state", json!({})), "name").0, "Raven");

    // Back is the start screen again, and its fields are at rest: opened once more, the host
    // screen shows the defaults.
    s.ok("ui.act", element(&host, "back")["act"].clone());
    assert_eq!(s.ok("ui.state", json!({}))["screen"], "start");
    let again = s.ok("ui.act", element(&ui, "host")["act"].clone());
    assert_eq!(typed(&again, "name").0, "Liese");
    assert_eq!(typed(&again, "address").0, "ws://127.0.0.1:7100/");
    s.ok("ui.act", json!({"op": "back"}));
    assert_eq!(s.ok("ui.state", json!({}))["screen"], "start");

    // Two seats on this machine keeps its three lines and its two buttons, which open the same
    // two screens; Back from one returns to it, and from it to the start screen.
    let two = s.ok("ui.act", element(&ui, "two")["act"].clone());
    assert_eq!(
        ids_of(&two["columns"][0]),
        ["two1", "two2", "two3", "host", "join"]
    );
    assert_eq!(
        element(&two, "join")["act"],
        json!({"op": "open", "menu": "start", "screen": "join"})
    );
    assert_eq!(
        element(&two, "host")["act"],
        json!({"op": "open", "menu": "start", "screen": "host"})
    );
    let join = s.ok("ui.act", element(&two, "join")["act"].clone());
    assert_eq!(join["screen"], "join");
    assert_eq!(s.ok("ui.state", json!({}))["screen"], "join");
    s.ok("ui.act", json!({"op": "back"}));
    assert_eq!(s.ok("ui.state", json!({}))["screen"], "two");
    s.ok("ui.act", json!({"op": "back"}));
    assert_eq!(s.ok("ui.state", json!({}))["screen"], "start");

    // The join screen: the name (Senne by default) and the relay's address (as shipped, 64
    // characters at most), and the button that joins at seat 1 with both.
    let join = s.ok("ui.act", element(&ui, "join")["act"].clone());
    assert_eq!(join["screen"], "join");
    assert_eq!(join["title"], "Join a game");
    assert_eq!(
        ids_of(&join["columns"][0]),
        ["join1", "name", "address", "join", "join_again"]
    );
    assert_eq!(element(&join, "name")["max_chars"], 16);
    assert_eq!(element(&join, "address")["max_chars"], 64);
    assert_eq!(
        typed(&join, "name"),
        (json!("Senne"), Value::Null),
        "{join}"
    );
    assert_eq!(typed(&join, "address").0, "ws://127.0.0.1:7100/");
    assert_eq!(
        element(&join, "join")["act"],
        json!({"op": "command", "command": "net.join", "params": {
            "url": {"bind": "field.address"}, "seat": 1, "peers": 2,
            "name": {"bind": "field.name"}, "entities": ["Senne"]}})
    );
    // Join again names neither the address nor the seat: it comes back on the seat this window
    // last held, with the token of its welcome.
    assert_eq!(
        element(&join, "join_again")["act"],
        json!({"op": "command", "command": "net.join", "params": {
            "peers": 2, "name": {"bind": "field.name"}, "entities": ["Senne"]}})
    );
    assert_eq!(ids(&join, "foot"), ["back", "quit"]);
    // The other player's name and the relay another machine runs, as the joiner types them.
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "name", "value": "Senne"}),
    );
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "address", "value": "ws://192.168.1.20:7100/"}),
    );
    let pressed = s.ok("ui.act", element(&join, "join")["act"].clone());
    assert_eq!(pressed["sent"][0]["command"], "net.join", "{pressed}");
    assert_eq!(
        pressed["sent"][0]["params"],
        json!({"url": "ws://192.168.1.20:7100/", "seat": 1, "peers": 2, "name": "Senne",
               "entities": ["Senne"]})
    );
    assert_eq!(pressed["sent"][0]["ok"], false, "{pressed}");
    assert!(
        pressed["refusal"].as_str().unwrap().contains("sim.start"),
        "{pressed}"
    );
    assert_eq!(s.ok("ui.state", json!({}))["screen"], "join");
    assert!(s.finish(), "serve did not end well");
}

/// A GLB as its JSON document and its binary chunk.
fn glb(path: &Path) -> (Value, Vec<u8>) {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(&bytes[0..4], b"glTF", "not a GLB: {}", path.display());
    let length = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    assert_eq!(length, bytes.len(), "{}", path.display());
    let (mut at, mut doc, mut bin) = (12usize, None, Vec::new());
    while at < length {
        let size = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let kind = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap());
        let chunk = &bytes[at + 8..at + 8 + size];
        match kind {
            0x4E4F534A => doc = Some(serde_json::from_slice(chunk).unwrap()),
            0x004E4942 => bin = chunk.to_vec(),
            other => panic!("{}: a chunk of kind {other:#x}", path.display()),
        }
        at += 8 + size;
    }
    (doc.unwrap(), bin)
}

fn examples() -> PathBuf {
    game().parent().unwrap().to_path_buf()
}

/// The players are the engine's mannequin (`examples/characters/mannequin.glb`, CC0) with its
/// one material split in four, so that each wears the colour of their side: the mesh, the
/// skin and the clips are the mannequin's byte for byte, every region wears what
/// `tools/make_players.py` says, and the world draws each player with their file.
#[test]
fn the_players_are_the_engine_s_mannequin_in_the_colour_of_their_side() {
    let (mannequin, body) = glb(&examples().join("characters").join("mannequin.glb"));
    let mut shirts = Vec::new();
    for (file, shirt, trousers) in [
        ("liese", [0.03, 0.333, 0.672], [0.012, 0.078, 0.19]),
        ("senne", [0.745, 0.089, 0.03], [0.157, 0.024, 0.013]),
    ] {
        let path = game()
            .join("assets")
            .join("characters")
            .join(format!("{file}.glb"));
        let (doc, own_body) = glb(&path);
        assert_eq!(
            own_body,
            body,
            "{}: not the mannequin's body",
            path.display()
        );
        // Everything but the materials, the meshes' choice of them and the copyright is the
        // mannequin's: the nodes, the skin, the accessors, the eleven clips.
        for (key, value) in doc.as_object().unwrap() {
            if !matches!(key.as_str(), "materials" | "meshes" | "asset") {
                assert_eq!(value, &mannequin[key], "{key}");
            }
        }
        assert_eq!(doc["animations"].as_array().unwrap().len(), 11);
        let materials = doc["materials"].as_array().unwrap();
        let names: Vec<&str> = materials
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            ["skin", "boots", "trousers", "shirt"],
            "{}",
            path.display()
        );
        let color = |i: usize| -> Vec<f64> {
            materials[i]["pbrMetallicRoughness"]["baseColorFactor"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect()
        };
        assert_eq!(color(0), vec![0.768, 0.439, 0.258, 1.0]);
        assert_eq!(color(2)[..3], trousers, "{}", path.display());
        assert_eq!(color(3)[..3], shirt, "{}", path.display());
        // The shirt glows with a 150th of its own colour, so a player reads their own at dusk
        // (a twelfth read as white: a glTF emissive of 1 is 1000 cd/m2).
        let glow = materials[3]["emissiveFactor"].as_array().unwrap();
        for (glow, channel) in glow.iter().zip(shirt) {
            assert!(
                (glow.as_f64().unwrap() - channel / 150.0).abs() < 1e-9,
                "{glow}"
            );
        }
        shirts.push(color(3));
        // Every region wears its part: the head, the neck and the hands skin, the feet boots,
        // the pelvis and the legs trousers, the torso and the arms the shirt.
        let wears = |region: &str| match region {
            "body_head" | "body_neck" | "body_hand_l" | "body_hand_r" => "skin",
            "body_foot_l" | "body_foot_r" => "boots",
            "body_pelvis" | "body_thigh_l" | "body_thigh_r" | "body_shin_l" | "body_shin_r" => {
                "trousers"
            }
            "body_torso" | "body_upperarm_l" | "body_upperarm_r" | "body_forearm_l"
            | "body_forearm_r" => "shirt",
            other => panic!("{other} is no region of the mannequin"),
        };
        let mut regions = 0;
        for node in doc["nodes"].as_array().unwrap() {
            let Some(region) = node["name"].as_str().filter(|n| n.starts_with("body_")) else {
                continue;
            };
            let Some(mesh) = node["mesh"].as_u64() else {
                continue;
            };
            for primitive in doc["meshes"][mesh as usize]["primitives"]
                .as_array()
                .unwrap()
            {
                let material = primitive["material"].as_u64().unwrap() as usize;
                assert_eq!(
                    names[material],
                    wears(region),
                    "{region} in {}",
                    path.display()
                );
            }
            regions += 1;
        }
        assert_eq!(regions, 16, "{}", path.display());
        // The record of the licence, as every asset has one.
        let record: Value = serde_json::from_str(
            &std::fs::read_to_string(path.with_extension("glb.license.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(record["license"], "CC0-1.0");
        assert!(
            record["changes"]
                .as_str()
                .unwrap()
                .contains("mannequin.glb")
        );
    }
    assert_ne!(shirts[0], shirts[1], "the two sides wear one colour");
    // The world draws each player with their file, and nothing of it collides (the
    // character's capsule does).
    let world: Value =
        serde_json::from_str(&std::fs::read_to_string(game().join("world.gamecraft")).unwrap())
            .unwrap();
    for (name, file) in [("Liese", "liese"), ("Senne", "senne")] {
        let player = world["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .unwrap_or_else(|| panic!("no {name}: {world}"));
        let model = player["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "model")
            .unwrap_or_else(|| panic!("{name} has no model: {player}"));
        assert_eq!(model["asset"], format!("characters/{file}.glb"));
        assert_eq!(model["collider"], "none");
    }
}

/// The brazier icons of the HUD and the result card: two PNGs of 64 by 64 with a CC0 record,
/// made by the pack's own tool from nothing.
#[test]
fn the_brazier_icons_are_the_pack_s_own_pictures() {
    for name in ["brazier-dark", "brazier-lit"] {
        let path = game()
            .join("assets")
            .join("icons")
            .join(format!("{name}.png"));
        let png = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n", "{}", path.display());
        assert_eq!(&png[12..16], b"IHDR");
        let (width, height) = (
            u32::from_be_bytes(png[16..20].try_into().unwrap()),
            u32::from_be_bytes(png[20..24].try_into().unwrap()),
        );
        assert_eq!((width, height), (64, 64), "{}", path.display());
        assert_eq!(png[24], 8, "eight bits a channel");
        assert_eq!(png[25], 6, "RGBA");
        let record: Value = serde_json::from_str(
            &std::fs::read_to_string(path.with_extension("png.license.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(record["license"], "CC0-1.0");
        assert!(
            record["source_url"]
                .as_str()
                .unwrap()
                .ends_with("examples/kindle-isle/tools/make_icons.py")
        );
    }
    // The HUD and the result name them, as paths inside the pack's assets/.
    for file in ["hud/kindle-isle.json", "menus/result.json"] {
        let text = std::fs::read_to_string(game().join(file)).unwrap();
        assert!(text.contains("icons/brazier-lit.png"), "{file}");
        assert!(text.contains("icons/brazier-dark.png"), "{file}");
    }
}

// ---------------------------------------------------------------------------- the peers over the relay

/// A relay that runs, and what it says.
struct Relay {
    child: Child,
    url: String,
    log: Log,
}

impl Relay {
    /// Starts `serve --relay --world WORLD` for the game's world with `args` on any free port,
    /// and reads its address. The relay is told the world both peers open with `--file`: it
    /// refuses a peer of another world before seating it (main, 2026-12-19).
    fn start(args: &[&str]) -> Relay {
        let mut child = Command::new(BIN)
            .args([
                "serve",
                "--relay",
                "--world",
                &text(&game().join("world.gamecraft")),
                "--net",
                "127.0.0.1:0",
            ])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut errors = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        errors.read_line(&mut line).unwrap();
        let url = line
            .split_whitespace()
            .find(|word| word.starts_with("ws://"))
            .unwrap_or_else(|| panic!("no address in `{line}`"))
            .to_string();
        let log = Log::drain(errors);
        Relay { child, url, log }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts a headless peer of the relay with the records of its seat; it writes the session's
/// log to `log`.
fn peer(relay: &Relay, seat: &str, log: &Path) -> Child {
    Command::new(BIN)
        .args([
            "join",
            &relay.url,
            "--file",
            &text(&game().join("world.gamecraft")),
            "--peers",
            "2",
            "--seat",
            seat,
            "--name",
            if seat == "0" { "Liese" } else { "Senne" },
            "--ticks",
            END_TICKS,
            "--settle",
            "60",
            "--script",
            &text(&game().join("plans").join(format!("seat{seat}.json"))),
            "--log",
            &text(log),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// What a peer printed and said, and how it ended.
fn report(child: Child) -> (Value, String, bool) {
    let out = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let report = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "a peer printed `{}`: {e}\n{said}",
            String::from_utf8_lossy(&out.stdout)
        )
    });
    (report, said, out.status.success())
}

/// How often the round is played before a machine that lets it end early every time is a
/// failure.
const ROUNDS: usize = 3;

#[test]
fn two_agents_play_the_round_over_a_lossy_relay_to_the_hash_of_one_session() {
    let temp = Temp::new("kindle-isle-relay");
    let log = temp.path("log.json");
    let mut played = 0;
    let (relay, (a, a_said, a_ok), (b, b_said, b_ok)) = loop {
        played += 1;
        // Every forwarded frame takes three to five ticks, a tenth is lost and a fiftieth comes
        // twice: the records of a peer come late, the others predict them and step again.
        let relay = Relay::start(&[
            "--delay", "3", "--jitter", "2", "--loss", "100", "--dup", "20",
        ]);
        let a = peer(&relay, "0", &log);
        std::thread::sleep(Duration::from_millis(300));
        let b = peer(&relay, "1", &temp.path("other.json"));
        let (a, b) = (report(a), report(b));
        println!("a: {}\nb: {}\nrelay: {}", a.0, b.0, relay.log.text());
        // A machine that held a peer up long enough to lose the record that starts a run has
        // the character stand elsewhere than its script expects, and a later record of the
        // script may be refused there: the peer leaves, saying so, and the round is played again.
        if !peers::refused_after_a_miss([&a.0, &b.0]) {
            break (relay, a, b);
        }
        assert!(
            played < ROUNDS,
            "{ROUNDS} rounds ended early after missed ticks: {}{}",
            a.1,
            b.1
        );
        println!(
            "round {played} ended early after missed ticks: {}{}",
            a.1, b.1
        );
    };
    for (who, report, said, ok) in [("a", &a, &a_said, a_ok), ("b", &b, &b_said, b_ok)] {
        assert!(ok, "{who} did not end well: {said}");
        assert_eq!(report["ended"], Value::Null, "{who}: {report}");
        assert_eq!(report["ticks"], 1440, "{who}: {report}");
        let net = &report["net"];
        assert_eq!(net["role"], "peer", "{who}: {net}");
        assert_eq!(net["mode"], "relay", "{who}: {net}");
        assert_eq!(net["phase"], "running", "{who}: {net}");
        assert_eq!(net["peers"], 2, "{who}: {net}");
        assert_eq!(net["tick"], 1440, "{who}: {net}");
        assert_eq!(net["confirmed_tick"], 1440, "{who}: {net}");
        assert_eq!(net["desync"], Value::Null, "{who}: {net}");
        assert!(
            net["rollbacks"].as_u64().unwrap_or(0) >= 1,
            "{who} stepped nothing again over a link of three to five ticks: {net}"
        );
        assert!(
            net["hash_matched"].as_u64().unwrap_or(0) > 1000,
            "{who} confirmed too few hashes: {net}"
        );
    }
    peers::assert_end_as_one(
        &game().join("world.gamecraft"),
        &peers::log_of(&log),
        1440,
        KINDLE_ISLE_HASH,
        [&a, &b],
    );
    let log = relay.log.text();
    assert!(
        log.contains("is seated") && log.contains("The session starts with peers 0, 1"),
        "{log}"
    );
    assert!(!log.contains("refused"), "{log}");
}

/// A round is played again only when a refused record ended it after a missed tick; what the
/// session itself may never do, two hashes of one tick, stands whatever the machine did.
#[test]
fn only_a_record_refused_after_a_missed_tick_has_the_round_played_again() {
    let report = |ended: Value, missed: u64, desync: Value, beyond: Value| {
        json!({"ended": ended, "net": {
            "ungiven_ticks": missed, "desync": desync, "beyond_window": beyond,
        }})
    };
    let refused = json!(
        "the record for tick 828: sim.input: bad parameters: `face` [0, 0] is where the \
         character stands; give a point away from it"
    );
    let well = |missed| report(Value::Null, missed, Value::Null, Value::Null);
    let left = |missed| report(refused.clone(), missed, Value::Null, Value::Null);
    let again = |a: &Value, b: &Value| peers::refused_after_a_miss([a, b]);
    assert!(again(&left(7), &well(8)) && again(&well(1), &left(0)));
    assert!(!again(&left(0), &well(0)), "no tick was missed");
    assert!(!again(&well(3), &well(4)), "the round went to its end");
    let parted = json!({"tick": 5, "peer": 0, "mine": "1", "theirs": "2"});
    for other in [
        report(Value::Null, 4, parted, Value::Null),
        report(Value::Null, 4, Value::Null, json!({"tick": 5})),
        report(json!("the connection ended"), 4, Value::Null, Value::Null),
    ] {
        assert!(
            !again(&left(4), &other) && !again(&other, &left(4)),
            "{other}"
        );
    }
}

/// The log of a round in which Liese ran onto the point she faces plays in a session alone: her
/// records name the point still, which `sim.input` takes from nobody who stands on it. There she
/// steps over the point and back, a twelfth of a metre a tick, and stands on it every other
/// tick: of two records on ticks in a row one is for a tick she stands on it.
#[test]
fn a_log_of_a_character_on_the_point_it_faces_plays_in_a_session_alone() {
    let file = game().join("world.gamecraft");
    let mut host = peers::started(&file);
    let liese = host
        .session()
        .live()
        .unwrap()
        .world()
        .entities()
        .find(|e| e.name == "Liese")
        .unwrap()
        .id;
    // She starts seven metres off, 84 ticks of running.
    host.execute(
        "sim.input",
        &json!({"entity": "Liese", "forward": 1.0, "run": true, "face": [0.0, 0.0]}),
    )
    .unwrap();
    host.execute("sim.step", &json!({"ticks": 148})).unwrap();
    let refused = [149, 150].map(|_| {
        host.execute("sim.step", &json!({"ticks": 1})).unwrap();
        host.execute("sim.input", &json!({"entity": "Liese", "face": [0.0, 0.0]}))
            .is_err_and(|why| why.to_string().contains("is where the character stands"))
    });
    assert!(refused.contains(&true), "she never stood on the point");

    let record = |tick: u64, interact: bool| gamecraft_engine::rollback::TickInputs {
        tick,
        records: vec![gamecraft_engine::rollback::EntityInput {
            entity: liese,
            input: gamecraft_sim::Input {
                forward: 1.0,
                run: true,
                interact,
                face: Some(gamecraft_sim::Face::Point([0.0, 0.0])),
                ..Default::default()
            },
            look_follows: false,
        }],
    };
    let log = [record(1, false), record(150, true), record(151, false)];
    peers::alone(&file, &log, 160);
}
