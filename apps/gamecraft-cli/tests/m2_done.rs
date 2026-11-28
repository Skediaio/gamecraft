//! M2's done-when, as `docs/roadmap.md` states it: an agent runs a scenario for a walking
//! player. A scripted game master (`examples/gm-scenario/direct.json`, a JSON command script)
//! places twelve characters and moves them in two squads, one in a wedge and one in a column;
//! opens an objective and closes it when the player reaches its zone, which opens the next one
//! and starts a timer; changes the weather; speaks to the player; takes a character over and
//! releases it; and the saved journal replays to the same hash with `gamecraft-cli replay
//! --check`.
//!
//! The journal of the run is `examples/gm-scenario/directed.journal.json`. When the engine
//! changes the game on purpose, write it again with `GAMECRAFT_BLESS=1 cargo test -p
//! gamecraft-cli --test m2_done`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::PathBuf;

const GUIDE: &str = include_str!("../../../docs/guide/game-master.md");
/// The state hash at the end of the directed scenario (tick 3300, 55 s of game time).
const PINNED_HASH: &str = "dccf3d3e36dc3707";

fn example() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .join("examples")
        .join("gm-scenario")
}

fn text(path: &std::path::Path) -> String {
    path.display().to_string()
}

/// The command script `direct.json`: `{"command", "params"}` steps.
fn script() -> Vec<Value> {
    serde_json::from_str(&std::fs::read_to_string(example().join("direct.json")).unwrap()).unwrap()
}

fn act(server: &mut Server, step: &Value) {
    let line = json!({"id": 0, "method": "engine.execute", "params": step});
    let reply = server.raw(&line.to_string());
    assert_eq!(reply["ok"], true, "{step}\n-> {reply}");
}

fn character<'a>(overview: &'a Value, name: &str) -> &'a Value {
    overview["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no character {name} in {overview}"))
}

fn near(p: &Value, q: [f64; 2]) -> bool {
    let a = p["position"].as_array().unwrap();
    let dx = a[0].as_f64().unwrap() - q[0];
    let dz = a[2].as_f64().unwrap() - q[1];
    (dx * dx + dz * dz).sqrt() < 1.5
}

fn status(overview: &Value, id: &str) -> String {
    overview["objectives"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .map(|o| o["status"].as_str().unwrap().to_string())
        .unwrap_or_else(|| panic!("no objective {id} in {overview}"))
}

/// The lines of the guide's `jsonl gamecraft-direct` block, parsed.
fn guide_steps() -> Vec<Value> {
    let mut steps = Vec::new();
    let mut inside = false;
    for line in GUIDE.lines() {
        let trimmed = line.trim();
        if trimmed == "```jsonl gamecraft-direct" {
            inside = true;
        } else if inside && trimmed == "```" {
            inside = false;
            break;
        } else if inside && !trimmed.is_empty() {
            steps.push(
                serde_json::from_str(trimmed)
                    .unwrap_or_else(|e| panic!("not JSON in the guide: {e}: {trimmed}")),
            );
        }
    }
    assert!(!inside, "the guide's block is not closed");
    steps
}

fn fired(inspect: &Value, id: &str) -> u64 {
    inspect["triggers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .map(|t| t["fired"].as_u64().unwrap())
        .unwrap_or_else(|| panic!("no trigger {id} in {inspect}"))
}

#[test]
fn the_world_is_what_its_script_builds() {
    let dir = Temp::new("m2-build");
    let built = dir.path("world.gamecraft");
    let ran = run(&[
        "run",
        "--new",
        r#"{"name": "Field", "seed": 7}"#,
        "--script",
        &text(&example().join("build.json")),
        "--out",
        &text(&built),
    ]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let fresh = run(&["info", &text(&built)]);
    let committed = run(&["info", &text(&example().join("world.gamecraft"))]);
    assert_eq!(fresh.code, 0, "{}", fresh.err);
    assert_eq!(committed.code, 0, "{}", committed.err);
    assert!(
        fresh.out == committed.out,
        "gm-scenario: world.gamecraft is not what build.json builds; rebuild it with the \
         command in the README"
    );
}

/// Directs the scenario over `gamecraft-cli serve`: the final overview, the scenario, the
/// saved journal and the server.
fn direct(dir: &Temp) -> (Value, Value, PathBuf, Server) {
    let world = example().join("world.gamecraft");
    let root = dir.0.display().to_string();
    let mut server = Server::start(
        "serve",
        &[
            "--file",
            &world.display().to_string(),
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    );
    server.ok("sim.start", json!({}));
    for step in script() {
        act(&mut server, &step);
    }
    let overview = server.ok("gm.overview", json!({}));
    let inspect = server.ok("scenario.inspect", json!({}));
    let saved = server.ok("journal.save", json!({"path": "directed.journal.json"}));
    let path = PathBuf::from(saved["path"].as_str().unwrap());
    (overview, inspect, path, server)
}

fn check_the_scenario(overview: &Value, inspect: &Value) {
    let characters = overview["characters"].as_array().unwrap();
    assert_eq!(
        characters.len(),
        13,
        "twelve placed and the player: {overview}"
    );
    for i in 0..6 {
        assert!(character(overview, &format!("West {i}"))["id"].is_u64());
        assert!(character(overview, &format!("East {i}"))["id"].is_u64());
    }
    // The objectives opened and closed as the player reached the zones.
    assert_eq!(status(overview, "crossing"), "done", "{overview}");
    assert_eq!(status(overview, "square"), "done", "{overview}");
    assert_eq!(fired(inspect, "gate-passed"), 1, "{inspect}");
    assert_eq!(fired(inspect, "square-reached"), 1, "{inspect}");
    assert_eq!(
        fired(inspect, "bell-rung"),
        0,
        "the bell was stopped in time"
    );
    assert_eq!(inspect["trigger_errors"], json!([]), "{inspect}");
    // The timer was started by a trigger and stopped by one.
    assert_eq!(
        overview["timers"],
        json!([{"id": "bell", "duration_s": 40.0, "state": "idle", "remaining_s": null}]),
        "{}",
        overview["timers"]
    );
    // The weather changed.
    assert_eq!(overview["weather"]["mist"], 0.5);
    assert_eq!(overview["weather"]["rain"], 0.4);
    assert_eq!(overview["weather"]["time_of_day_h"], 17.5);
    assert!(
        overview["weather"]["visibility_m"].is_number(),
        "mist and rain shorten the sight: {}",
        overview["weather"]
    );
    // The player was spoken to, and the last word still shows.
    let texts: Vec<&str> = overview["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert!(
        texts.contains(&"HQ: well done, the square is yours."),
        "{texts:?}"
    );
    // The events: the player entered the gate and the square; no bell rang.
    let names = &overview["names"];
    let zones: Vec<&str> = overview["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "enter")
        .filter_map(|e| {
            e["zone"]
                .as_u64()
                .and_then(|z| names[z.to_string()].as_str())
        })
        .collect();
    assert!(
        zones.contains(&"Gate") && zones.contains(&"Square"),
        "{overview}"
    );
    assert!(
        !overview["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "timer"),
        "{overview}"
    );
    // The squads arrived in their formations and keep them: a wedge facing north with its
    // apex at [-10, 20], 3 m apart, its ranks opening to the south; and a column headed
    // north with its head at [15, -25], its members behind (south of) it.
    let wedge = [
        [-10.0, 20.0],
        [-7.0, 23.0],
        [-13.0, 23.0],
        [-4.0, 26.0],
        [-16.0, 26.0],
        [-1.0, 29.0],
    ];
    for (i, q) in wedge.iter().enumerate() {
        let c = character(overview, &format!("West {i}"));
        assert!(
            near(c, *q),
            "West {i} stands at {}, not at {q:?}",
            c["position"]
        );
        assert_eq!(c["taken_over"], false, "released: {c}");
    }
    for i in 0..6 {
        let q = [15.0, -25.0 + 3.0 * i as f64];
        let c = character(overview, &format!("East {i}"));
        assert!(
            near(c, q),
            "East {i} stands at {}, not at {q:?}",
            c["position"]
        );
    }
}

fn check_the_journal(path: &std::path::Path) -> Vec<Value> {
    let journal: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let entries: Vec<Value> = journal["entries"].as_array().unwrap().clone();
    let of = |command: &str| -> Vec<&Value> {
        entries.iter().filter(|e| e["command"] == command).collect()
    };
    assert_eq!(of("prefab.spawn").len(), 12, "a dozen characters placed");
    assert_eq!(of("prefab.add").len(), 1);
    let orders = of("gm.order");
    assert_eq!(orders.len(), 2, "two squads moved");
    let shapes: Vec<&str> = orders
        .iter()
        .map(|e| e["params"]["formation"].as_str().unwrap())
        .collect();
    assert_eq!(shapes, vec!["wedge", "column"]);
    assert_eq!(orders[0]["params"]["entity"], "tag:squad-a");
    assert_eq!(orders[1]["params"]["entity"], "tag:squad-b");
    let weather = of("environment.set");
    assert_eq!(weather.len(), 1);
    assert_eq!(weather[0]["params"]["mist"], 0.5);
    assert_eq!(weather[0]["params"]["rain"], 0.4);
    let spoken = of("message.show");
    assert!(
        spoken.len() >= 3,
        "the game master spoke to the player at least three times (the trigger's own          messages are not journaled): {spoken:?}"
    );
    assert!(
        spoken.iter().all(|e| e["params"]["to"] == "tag:player"),
        "the game master speaks to the player: {spoken:?}"
    );
    // The objectives and the timer were changed by the scenario's triggers, not by hand.
    for command in ["objective.set", "timer.start", "timer.stop"] {
        assert!(of(command).is_empty(), "{command} was sent from outside");
    }
    assert_eq!(of("timer.add").len(), 1);
    assert_eq!(of("trigger.add").len(), 3);
    assert_eq!(
        of("sim.input").len(),
        3,
        "the player twice, the take-over once"
    );
    assert_eq!(of("sim.release").len(), 1);
    assert_eq!(journal["final"]["tick"], 3300, "{}", journal["final"]);
    entries
}

#[test]
fn a_scripted_game_master_directs_a_walking_player() {
    let dir = Temp::new("m2-directed");
    let (overview, inspect, path, server) = direct(&dir);
    check_the_scenario(&overview, &inspect);
    assert_eq!(overview["tick"], 3300, "{}", overview["tick"]);
    assert_eq!(
        overview["hash"], PINNED_HASH,
        "the scenario is deterministic"
    );
    assert!(server.finish());

    // The journal replays to the same hash.
    let entries = check_the_journal(&path);
    let replayed = run(&["replay", &text(&path), "--check"]);
    assert_eq!(replayed.code, 0, "{}{}", replayed.out, replayed.err);
    let replay: Value = serde_json::from_str(replayed.out.trim()).unwrap();
    assert_eq!(replay["matches"], true, "{replay}");
    assert_eq!(replay["hash"], overview["hash"], "{replay}");
    assert_eq!(replay["hashes_checked"], entries.len() + 1, "{replay}");

    // The same script from the command line, without a server, gives the same game.
    let played_journal = dir.path("played.journal.json");
    let ran = run(&[
        "play",
        &text(&example().join("world.gamecraft")),
        "--script",
        &text(&example().join("direct.json")),
        "--seconds",
        "0",
        "--journal",
        &text(&played_journal),
    ]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let state: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert_eq!(state["hash"], overview["hash"], "{state}");
    assert_eq!(
        std::fs::read_to_string(&played_journal).unwrap(),
        std::fs::read_to_string(&path).unwrap(),
        "the same commands give the same journal"
    );

    // The committed journal is this one.
    let text = std::fs::read_to_string(&path).unwrap();
    let committed = example().join("directed.journal.json");
    if std::env::var_os("GAMECRAFT_BLESS").is_some() {
        std::fs::write(&committed, &text).unwrap();
    }
    let old = std::fs::read_to_string(&committed).unwrap_or_default();
    assert!(
        old == text,
        "examples/gm-scenario/directed.journal.json is not the journal of this run; write it \
         again with GAMECRAFT_BLESS=1 if the change is intended"
    );
}

#[test]
fn the_committed_journal_replays() {
    let committed = example().join("directed.journal.json");
    let ran = run(&["replay", &text(&committed), "--check"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let replay: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert_eq!(replay["matches"], true, "{replay}");
    assert_eq!(replay["hash"], PINNED_HASH, "{replay}");
}

#[test]
fn the_guide_shows_the_script() {
    let shown = guide_steps();
    assert!(shown.len() >= 12, "{} steps shown", shown.len());
    let script = script();
    for step in &shown {
        assert!(
            script.contains(step),
            "a step of the guide is not in examples/gm-scenario/direct.json: {step}"
        );
    }
    let commands: Vec<&str> = shown
        .iter()
        .map(|s| s["command"].as_str().unwrap())
        .collect();
    for wanted in [
        "timer.add",
        "objective.add",
        "trigger.add",
        "prefab.spawn",
        "gm.order",
        "environment.set",
        "message.show",
        "sim.release",
    ] {
        assert!(commands.contains(&wanted), "the guide lacks {wanted}");
    }
}
