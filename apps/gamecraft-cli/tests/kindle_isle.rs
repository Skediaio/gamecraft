//! Kindle Isle, the two-player game of `examples/kindle-isle`, through the built binary: the
//! world is what its `build.json` builds, its `playthrough.json` (two agents: Senne lights
//! his middle brazier, Liese her three) ends the round 3 to 1 on a pinned state hash that a
//! second run repeats, the project folder plays to the same hash, the HUD shows the clock,
//! the scores and the lantern in a character's hands, and the same inputs played by two
//! headless peers over a lossy relay end on that hash too (`docs/design/rollback.md`): the
//! peers' records are `plans/seat0.json` and `plans/seat1.json`.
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
const KINDLE_ISLE_HASH: &str = "89dc7a18364c3f6f";

#[test]
fn kindle_isle_world_is_what_its_build_script_builds() {
    let dir = game();
    let temp = Temp::new("kindle-isle-build");
    let built = temp.path("world.gamecraft");
    let ran = run(&[
        "run",
        "--new",
        r#"{"name": "Lanterns", "seed": 11}"#,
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

// ---------------------------------------------------------------------------- the peers over the relay

/// A relay that runs, and what it says.
struct Relay {
    child: Child,
    url: String,
    log: Log,
}

impl Relay {
    /// Starts `serve --relay` with `args` on any free port, and reads its address.
    fn start(args: &[&str]) -> Relay {
        let mut child = Command::new(BIN)
            .args(["serve", "--relay", "--net", "127.0.0.1:0"])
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

/// Starts a headless peer of the relay with the records of its seat.
fn peer(relay: &Relay, seat: &str) -> Child {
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

#[test]
fn two_agents_play_the_round_over_a_lossy_relay_to_the_hash_of_one_session() {
    // Every forwarded frame takes three to five ticks, a tenth is lost and a fiftieth comes
    // twice: the records of a peer come late, the others predict them and step again.
    let relay = Relay::start(&[
        "--delay", "3", "--jitter", "2", "--loss", "100", "--dup", "20",
    ]);
    let a = peer(&relay, "0");
    std::thread::sleep(Duration::from_millis(300));
    let b = peer(&relay, "1");
    let (a, a_said, a_ok) = report(a);
    let (b, b_said, b_ok) = report(b);
    println!("a: {a}\nb: {b}\nrelay: {}", relay.log.text());
    for (who, report, said, ok) in [("a", &a, &a_said, a_ok), ("b", &b, &b_said, b_ok)] {
        assert!(ok, "{who} did not end well: {said}");
        assert_eq!(report["ended"], Value::Null, "{who}: {report}");
        assert_eq!(report["ticks"], 1440, "{who}: {report}");
        assert_eq!(
            report["hash"], KINDLE_ISLE_HASH,
            "{who} ended on another hash than one session of the same records"
        );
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
    let log = relay.log.text();
    assert!(
        log.contains("is seated") && log.contains("The session starts with peers 0, 1"),
        "{log}"
    );
    assert!(!log.contains("refused"), "{log}");
}
