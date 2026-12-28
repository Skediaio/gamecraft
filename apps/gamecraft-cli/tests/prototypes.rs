//! The example games of `examples/`, through the built binary: each is rebuilt from its
//! `build.json` and must equal the committed world, its `playthrough.json` must win it with a
//! pinned state hash that a second run repeats, and a player who does nothing useful loses.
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

/// The directory of one example game.
fn game(name: &str) -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join(name)
}

fn text(path: &std::path::Path) -> String {
    path.display().to_string()
}

/// Runs the binary and parses its one JSON answer; it must exit with code 0.
fn json_of(args: &[&str]) -> Value {
    let ran = run(args);
    assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
    serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{args:?}: not JSON: {e}"))
}

/// Builds the game from its script with the parameters its README gives and checks that the
/// result describes the same world as the committed file.
fn assert_build_matches(name: &str, new: &str) {
    let dir = game(name);
    let temp = Temp::new(name);
    let built = temp.path("world.gamecraft");
    let ran = run(&[
        "run",
        "--new",
        new,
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
        "{name}: world.gamecraft is not what build.json builds; rebuild it with the command in the README"
    );
}

/// Plays the committed world with a script and no clock: a world that steps on its input gives
/// a tick for each `sim.step` of the script that follows a press.
fn play_turns(name: &str, script: Option<&str>) -> Value {
    let dir = game(name);
    let world = text(&dir.join("world.gamecraft"));
    match script {
        Some(script) => json_of(&["play", &world, "--script", script, "--ticks", "0"]),
        None => json_of(&["play", &world, "--ticks", "0"]),
    }
}

/// Plays the committed world with a script for `seconds`: the final state.
fn play(name: &str, script: Option<&str>, seconds: &str) -> Value {
    let dir = game(name);
    let world = text(&dir.join("world.gamecraft"));
    match script {
        Some(script) => json_of(&["play", &world, "--script", script, "--seconds", seconds]),
        None => json_of(&["play", &world, "--seconds", seconds]),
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

fn player_is_down(state: &Value) -> bool {
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Player")
        .unwrap()["health"]["down"]
        == json!(true)
}

#[test]
fn lantern_world_is_what_its_build_script_builds() {
    assert_build_matches("lantern", r#"{"name": "Lantern", "seed": 11}"#);
}

#[test]
fn skirmish_world_is_what_its_build_script_builds() {
    assert_build_matches("skirmish", r#"{"name": "Skirmish", "seed": 21}"#);
}

/// The state hash after the Lantern playthrough and 125 s in all (the mist has risen once, at
/// 120 s). A change means the simulation, the triggers or the world of the example changed.
///
/// Moved on 2026-11-19 from dbac71f254d2f7ab: `face` became a held facing (part of the state
/// hash), the playthrough lights each beacon in the tick it stops (one input instead of three),
/// and the world changed (trees kept clear of the start and the beacons with `exclude`,
/// messages with `{var:lit}`, the losing trigger conditioned on the objective).
///
/// Moved on 2026-11-19 from f2c1e0c554fd093b: the beacons became instances of a `beacon`
/// prefab, each with a child `Beacon ring` (a 3 m zone tagged `beacon-ring`). The world's text,
/// which the static part of the hash covers, now holds the prefab, the instances' references and
/// the five rings (which also shift the beacons' ids), and the player's passing through the rings
/// is zone membership in the hash. The beacons' own components, the player's path and the
/// objectives are unchanged.
///
/// Moved on 2026-11-23 from 143a88eedd10f8c6: the children of prefab instances became derived
/// data, so the world's text no longer holds the five rings (each is placed again from the
/// `beacon` prefab when the world is read) and says `"derived_children": true`. The entities,
/// their ids, the player's path and the objectives are unchanged.
const LANTERN_HASH: &str = "7a6d3895ca9f8949";

#[test]
fn lantern_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("lantern").join("playthrough.json"));
    let first = play("lantern", Some(&script), "125");
    for id in [
        "light-all",
        "beacon-meadow",
        "beacon-pines",
        "beacon-ford",
        "beacon-hill",
        "beacon-ridge",
    ] {
        assert_eq!(status(&first, id), "done", "{id}: {first}");
    }
    assert_eq!(first["trigger_errors"], json!([]));
    assert_eq!(first["hash"], LANTERN_HASH, "golden hash changed");
    let second = play("lantern", Some(&script), "125");
    assert_eq!(first["hash"], second["hash"]);
}

#[test]
fn lantern_is_lost_by_standing_still() {
    let state = play("lantern", None, "305");
    assert_eq!(status(&state, "light-all"), "failed", "{state}");
    for beacon in ["meadow", "pines", "ford", "hill", "ridge"] {
        assert_eq!(status(&state, &format!("beacon-{beacon}")), "open");
    }
}

/// The state hash after the Skirmish playthrough and 60 s in all (the last enemy falls at
/// about 53 s). A change means the simulation, the triggers or the example changed.
///
/// Moved on 2026-11-19 from cce705014879f043: three crates (`model` components of the crate
/// asset, solid) stand as cover west of House 1, added after the player in `build.json`, so the
/// world's text, which the static part of the hash covers, holds three more entities and the
/// four enemies' ids are three higher (the bodies are hashed by id). Played from this file the
/// crates have no asset bounds (a lone `.gamecraft` has no pack), so they do not collide; they
/// stand off the player's route. Everybody moves as before, but the enemies' aim errors are
/// drawn from random streams forked by their ids, so other shots hit: the player ends with 69
/// health instead of 43, and still wins.
///
/// Moved on 2026-11-19 from 66424923297bb357: `face` became a held facing (part of the state
/// hash), the playthrough aims with `face_entity` instead of computed yaws and pitches (the
/// shots leave a few ticks apart from before), and the world changed (trees kept clear of the
/// cover with `exclude`, one `enemy-down` message with `{target}` and `{var:enemies_left}`
/// instead of three count triggers, objective conditions on the end triggers).
///
/// Moved on 2026-11-19 from 18006793b8e61716: the four enemies became instances of an
/// `enemy-soldier` prefab (the patrols override its behaviour) and the two houses of a `house`
/// prefab (House 2 overrides its shape). The world's text, which the static part of the hash
/// covers, now holds the prefabs and the instances' references and overrides; every entity has
/// the same id and the same effective components as before, and the fight is the same.
///
/// Moved on 2026-11-19 from 0221de111eb7dd5d: the terrain is sculpted and painted (terrain
/// edits, M3): a small flattened village square at [4, -54] between the houses, a road ramped
/// along x = 4 from the north edge through the square to the wall line, smoothed where they
/// meet, and four painted layers with dirt and rock by slope. The world's text, which the
/// static part of the hash covers, now holds the layers, rules and edits, and the player's and
/// the enemies' feet follow the sculpted ground where they cross the road. Every entity stands
/// where it stood (the square stops short of the houses) and the playthrough wins as before.
///
/// Moved on 2026-12-04 from d6ea8fda4b83e06d: a weapon down by a run fires nothing until it
/// is up (0.25 s after the run stops; `design/held-weapon.md`, *The run pose*), and the
/// scripted player's fights fire for 30 ticks instead of 12, so its first shot at each enemy
/// goes 15 ticks after it arrives. The player still clears the village and stays alive.
///
/// Moved on 2026-12-06 from d5208cebf98281f4: the sight line of every character wanders in the
/// simulation since that day (`design/ballistics.md`, *The sway of the sight line*; 2 mrad
/// standing by default), so the rounds of the player and of its enemies leave along other
/// lines, and the player's run leaves a share of extra sway that is state. The player still
/// clears the village and stays alive.
///
/// Moved on 2026-12-28 from 874045419b2b22f1: the eye of a body that is down is where its
/// head lies (`decisions.md`, that day). The hashes part at tick 1162: Patrol Alpha goes down
/// at 1161 by the player's shot, and the player, whose input says `face_entity` Patrol Alpha,
/// turns to the head where it lies from the next tick (its heading 335.66 degrees instead of
/// 334.76), so the next rounds leave along other lines. The player still clears the village
/// and stays alive.
const SKIRMISH_HASH: &str = "3f2a0b92b7244177";

#[test]
fn skirmish_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("skirmish").join("playthrough.json"));
    let first = play("skirmish", Some(&script), "60");
    assert_eq!(status(&first, "clear"), "done", "{first}");
    assert_eq!(status(&first, "alive"), "done", "{first}");
    assert!(!player_is_down(&first));
    assert_eq!(first["trigger_errors"], json!([]));
    assert_eq!(first["hash"], SKIRMISH_HASH, "golden hash changed");
    let second = play("skirmish", Some(&script), "60");
    assert_eq!(first["hash"], second["hash"]);
}

#[test]
fn skirmish_is_lost_by_walking_into_the_open_without_firing() {
    let temp = Temp::new("skirmish-lose");
    // Round the wall, then up the open road to the village, never firing.
    let script = temp.write(
        "lose.json",
        &json!([
            ["sim.input", {"entity": "Player", "face": [20, 45], "forward": 1, "run": true}],
            ["sim.step", {"seconds": 14}],
            ["sim.input", {"entity": "Player", "face": [20, -10]}],
            ["sim.step", {"seconds": 11}],
            ["sim.input", {"entity": "Player", "forward": 0}]
        ])
        .to_string(),
    );
    let state = play("skirmish", Some(&text(&script)), "120");
    assert_eq!(status(&state, "clear"), "failed", "{state}");
    assert_eq!(status(&state, "alive"), "failed", "{state}");
    assert!(player_is_down(&state));
}

/// The state hash after the Hollow Bell playthrough and 50 s in all (its playthrough ends at
/// 48 s). A change means the simulation, the triggers or the example changed.
///
/// Moved on 2026-12-06 from 09710711580bd7d4: the player runs, and the share of a run's extra
/// sway of the sight line is state, hashed while it is not nothing and worn off over 10 s
/// (`design/ballistics.md`, *The sway of the sight line*). Nobody fires in the Hollow Bell, so
/// nothing else moved.
const HOLLOW_BELL_HASH: &str = "9925a528958cf706";

#[test]
fn hollow_bell_world_is_what_its_build_script_builds() {
    assert_build_matches("hollow-bell", r#"{"name": "Hollow Bell", "seed": 8}"#);
}

#[test]
fn hollow_bell_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("hollow-bell").join("playthrough.json"));
    let first = play("hollow-bell", Some(&script), "50");
    for id in [
        "escape",
        "chime-east",
        "chime-south-east",
        "chime-south",
        "chime-south-west",
        "chime-west",
        "open-way",
        "reach-exit",
    ] {
        assert_eq!(status(&first, id), "done", "{id}: {first}");
    }
    assert_eq!(first["trigger_errors"], json!([]));
    assert_eq!(first["hash"], HOLLOW_BELL_HASH, "golden hash changed");
    let second = play("hollow-bell", Some(&script), "50");
    assert_eq!(first["hash"], second["hash"]);
}

#[test]
fn hollow_bell_is_lost_by_standing_still_until_the_tide_comes() {
    let state = play("hollow-bell", None, "601");
    assert_eq!(status(&state, "escape"), "failed", "{state}");
    for chamber in ["east", "south-east", "south", "south-west", "west"] {
        assert_eq!(status(&state, &format!("chime-{chamber}")), "open");
    }
}

/// The state hash after the Courier playthrough and 290 s in all (it ends at 277 s). A change
/// means the simulation, the triggers or the example changed. The project folder numbers its
/// entities by layer (a project's entities have string ids), so it has a hash of its own
/// (`tests/projects.rs`). Moved on 2026-12-06: the navigation marks only the tiles where a
/// removed entity stood (before, every tile went stale and every patrol planned its way again
/// from where it stood when a parcel left the world). Moved the same day: a patrol held
/// back by what the mesh does not know says so, and the hold is state
/// (`design/navigation.md`, *Held back by what the mesh does not know*).
const COURIER_HASH: &str = "74662e7c2dd26ec1";

#[test]
fn courier_world_is_what_its_build_script_builds() {
    assert_build_matches("courier", r#"{"name": "Courier", "seed": 5}"#);
}

#[test]
fn courier_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("courier").join("playthrough.json"));
    let first = play("courier", Some(&script), "290");
    for id in ["shift", "parcels"] {
        assert_eq!(status(&first, id), "done", "{id}: {first}");
    }
    assert_eq!(first["trigger_errors"], json!([]));
    assert!(
        !first["messages"].to_string().contains("caught"),
        "the watch never caught the courier: {}",
        first["messages"]
    );
    assert_eq!(first["hash"], COURIER_HASH, "golden hash changed");
    let second = play("courier", Some(&script), "290");
    assert_eq!(first["hash"], second["hash"]);
}

#[test]
fn courier_is_lost_by_standing_in_the_street_until_caught_three_times() {
    let script = text(&game("courier").join("lose.json"));
    let state = play("courier", Some(&script), "120");
    assert_eq!(status(&state, "shift"), "failed", "{state}");
    assert_eq!(status(&state, "parcels"), "failed", "{state}");
    assert_eq!(state["hash"], COURIER_LOST_HASH, "golden hash changed");
}

/// The state hash after Courier's losing script and 120 s in all (the watch has caught the
/// courier three times by 37 s). Moved with `COURIER_HASH`.
const COURIER_LOST_HASH: &str = "209e5ad364be398c";

/// The state hash after the Stackfall playthrough and 10 s in all (its playthrough wins at
/// 6 s). A change means the simulation, the scripts or the example changed. Re-pinned
/// 2026-12-05: the pack's actions `move_left` and `move_right` became `shift_left` and
/// `shift_right` (`move_right` is an engine action, so the pack's controls file was refused
/// and its keys did nothing in the window); the last input record names the actions, and
/// their names are hashed while the record is there.
const STACKFALL_HASH: &str = "4ca269daacebf04a";

#[test]
fn stackfall_world_is_what_its_build_script_builds() {
    assert_build_matches("stackfall", r#"{"name": "Stackfall", "seed": 8}"#);
}

#[test]
fn stackfall_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("stackfall").join("playthrough.json"));
    let first = play("stackfall", Some(&script), "10");
    assert_eq!(status(&first, "five"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(first["hash"], STACKFALL_HASH, "golden hash changed");
    let second = play("stackfall", Some(&script), "10");
    assert_eq!(first["hash"], second["hash"]);
}

/// Mirror Garden's golden hashes: the state after the playthrough of its first three levels
/// (24 presses, 24 turns) and after the playthrough of 24 levels (215 presses). A change means
/// the simulation, the scripts or the example changed. Pinned 2026-12-06, with the pack's
/// scripts growing every level as `tools/garden.py`'s Python twin grows it (four seeds, 24
/// levels each: `levels.json`). Moved on 2026-12-07 from 24297bbe6fc14752 and
/// 2ddb2bc276fc788b: two scripts of the world changed (`g3` asks for the turn that lights a
/// level, `fin` for the turn of a level that opens lit or is grown again), and the world's
/// text is part of the hash. The playthrough brings its own ticks, so its state is what it
/// was: at the end of each of the 24 levels the tick, the variables, the entities and
/// `sim.state` are those of the world of the day before.
const MIRROR_GARDEN_HASH: &str = "44e244fa8c26a72a";
const MIRROR_GARDEN_24_HASH: &str = "c6f1af019c6bff76";

#[test]
fn mirror_garden_world_is_what_its_build_script_builds() {
    assert_build_matches("mirror-garden", r#"{"name": "Mirror Garden", "seed": 11}"#);
}

#[test]
fn mirror_garden_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("mirror-garden").join("playthrough.json"));
    let first = play_turns("mirror-garden", Some(&script));
    assert_eq!(status(&first, "light"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(first["tick"], json!(24), "{first}");
    assert_eq!(first["turns"], json!(24), "{first}");
    assert_eq!(first["hash"], MIRROR_GARDEN_HASH, "golden hash changed");
    let second = play_turns("mirror-garden", Some(&script));
    assert_eq!(first["hash"], second["hash"]);
}

/// A variable of Mirror Garden's running world, by name.
fn mirror_garden_variable(server: &mut Server, name: &str) -> Value {
    for offset in [0, 1000] {
        let page = server.ok("world.inspect", json!({"limit": 1000, "offset": offset}));
        if let Some(value) = page["vars"].get(name) {
            return value.clone();
        }
    }
    panic!("no variable {name}")
}

#[test]
fn mirror_garden_is_won_level_by_level() {
    // The presses the twin computes win 24 levels of the shipped seed in a row: before the
    // next one starts, each stands on its won screen (`phase` 3, which `next` leaves). The
    // objective alone would not prove it: once done, it stays done.
    let dir = game("mirror-garden");
    let play: Vec<(String, Value)> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("playthrough-24.json")).unwrap())
            .unwrap();
    let mut server = Server::start(
        "serve",
        &["--file", &text(&dir.join("world.gamecraft"))],
        &std::env::temp_dir(),
    );
    server.ok("sim.start", json!({}));
    let mut levels = 0_i64;
    for (command, params) in &play {
        if command == "var.set" && params["name"] == "next" {
            assert_eq!(
                mirror_garden_variable(&mut server, "phase"),
                json!(3.0),
                "level {levels} was not left on its won screen"
            );
            levels += 1;
        }
        server.ok(command, params.clone());
    }
    assert_eq!(
        mirror_garden_variable(&mut server, "phase"),
        json!(3.0),
        "the last level was not won"
    );
    levels += 1;
    assert_eq!(levels, 24);
    let state = server.ok("sim.state", json!({"hash": true}));
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(
        state["hash"],
        json!(MIRROR_GARDEN_24_HASH),
        "golden hash changed"
    );
    assert!(server.finish());
}

/// The 61 cells of Mirror Garden's board, in the order its twin lists them: a hexagon of
/// radius 4 on axial coordinates (q, r), the cell (q, r) at index `(q + 5) * 11 + (r + 5)`.
fn mirror_garden_cells() -> Vec<usize> {
    (-4_i64..=4)
        .flat_map(|q| {
            (-4_i64..=4).filter_map(move |r| {
                ((q + r).abs() <= 4).then_some(((q + 5) * 11 + (r + 5)) as usize)
            })
        })
        .collect()
}

#[test]
fn mirror_garden_grows_its_levels_as_the_twin_grows_them() {
    // `levels.json` holds what `tools/garden.py`'s twin grows for four seeds and 24 levels
    // each: the codes of a board's 61 cells. The engine grows the same boards: a world of
    // every seed is built from `build.json` with that seed, and every level is grown from a
    // fresh simulation (its counter set to the one before, then `next`) and settled with the
    // steps a host sends until it is built: a level's pieces are turned and lit on the tick
    // its rules ask for, and one that opens lit is turned again or grown again.
    let dir = game("mirror-garden");
    let cells = mirror_garden_cells();
    assert_eq!(cells.len(), 61);
    let boards: std::collections::BTreeMap<String, Vec<Vec<i64>>> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("levels.json")).unwrap()).unwrap();
    assert_eq!(boards.len(), 4);
    let build: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("build.json")).unwrap()).unwrap();
    for (seed, levels) in &boards {
        assert_eq!(levels.len(), 24, "seed {seed}");
        let temp = Temp::new(&format!("mirror-garden-{seed}"));
        let with_seed: Vec<Value> = build
            .iter()
            .map(|step| {
                let mut step = step.clone();
                if step[0] == "var.set" && step[1]["name"] == "seed" {
                    step[1]["value"] = json!(seed.parse::<i64>().unwrap());
                }
                step
            })
            .collect();
        let script = temp.write("build.json", &serde_json::to_string(&with_seed).unwrap());
        let world = temp.path("world.gamecraft");
        let ran = run(&[
            "run",
            "--new",
            r#"{"name": "Mirror Garden", "seed": 11}"#,
            "--script",
            &text(&script),
            "--out",
            &text(&world),
        ]);
        assert_eq!(ran.code, 0, "seed {seed}: {}{}", ran.out, ran.err);
        let mut server = Server::start("serve", &["--file", &text(&world)], &std::env::temp_dir());
        for (n, board) in levels.iter().enumerate() {
            if n > 0 {
                server.ok("sim.stop", json!({}));
            }
            server.ok("sim.start", json!({}));
            if n > 0 {
                server.ok("var.set", json!({"name": "level", "value": n}));
                server.ok("var.set", json!({"name": "next", "value": 1}));
            }
            server.ok("sim.step", json!({"ticks": 1}));
            // The rules ask for the ticks a build still needs (`request_turn()` in the
            // scripts): steps alone settle it, with no key pressed. (Before 2026-12-07 the
            // first press placed and turned the pieces and lit them, and presses brought the
            // ticks a level that opens lit or is grown again waited for.)
            let mut settled = false;
            for _ in 0..12 {
                server.ok("sim.step", json!({"ticks": 1}));
                if mirror_garden_variable(&mut server, "building") == json!(0.0) {
                    settled = true;
                    break;
                }
            }
            assert!(settled, "seed {seed}, level {} was not built", n + 1);
            let state = server.ok("sim.state", json!({"hash": false}));
            assert_eq!(
                state["trigger_errors"],
                json!([]),
                "seed {seed}, level {}",
                n + 1
            );
            let mut vars = serde_json::Map::new();
            for offset in [0, 1000] {
                let page = server.ok("world.inspect", json!({"limit": 1000, "offset": offset}));
                vars.extend(page["vars"].as_object().cloned().unwrap_or_default());
            }
            let grown: Vec<i64> = cells
                .iter()
                .map(|i| vars[&format!("c{i}")].as_f64().unwrap() as i64)
                .collect();
            assert_eq!(grown, *board, "seed {seed}, level {}", n + 1);
        }
        assert!(server.finish());
    }
}

#[test]
fn mirror_garden_waits_for_a_move_and_refuses_the_clock() {
    // Started and left alone it stays on tick 0 with its level open: a world that steps on its
    // input has no clock, and `play --seconds` says so instead of stepping.
    let state = play_turns("mirror-garden", None);
    assert_eq!(state["tick"], json!(0), "{state}");
    assert_eq!(state["turns"], json!(0), "{state}");
    assert_eq!(status(&state, "light"), "open", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    let world = text(&game("mirror-garden").join("world.gamecraft"));
    let ran = run(&["play", &world, "--seconds", "1"]);
    assert_ne!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(
        ran.out.contains("steps on its input") || ran.err.contains("steps on its input"),
        "{}{}",
        ran.out,
        ran.err
    );
}

#[test]
fn mirror_garden_takes_a_move_back_to_the_earlier_turn() {
    // One press is one turn. A second press and `sim.undo` give back the first turn's state
    // hash exactly, and one turn is still kept.
    let dir = game("mirror-garden");
    let first = play_turns("mirror-garden", Some(&text(&dir.join("first-move.json"))));
    let undone = play_turns("mirror-garden", Some(&text(&dir.join("undo.json"))));
    assert_eq!(first["turns"], json!(1), "{first}");
    assert_eq!(undone["turns"], json!(1), "{undone}");
    assert_eq!(undone["tick"], first["tick"], "{undone}");
    assert_eq!(undone["hash"], first["hash"], "{first}");
}

/// Every variable of the world, over the pages of `world.inspect`.
fn mirror_garden_vars_of(server: &mut Server) -> serde_json::Map<String, Value> {
    let mut vars = serde_json::Map::new();
    for offset in [0, 1000] {
        let page = server.ok("world.inspect", json!({"limit": 1000, "offset": offset}));
        vars.extend(page["vars"].as_object().cloned().unwrap_or_default());
    }
    vars
}

/// Steps (and only steps: no input is sent) until no build is under way, at most `limit`
/// times: the rules ask for the ticks they still need, and a step without a pending move
/// gives none. Whether it settled.
fn mirror_garden_settle_by_steps(server: &mut Server, limit: usize) -> bool {
    for _ in 0..limit {
        if mirror_garden_variable(server, "building") == json!(0.0) {
            return true;
        }
        server.ok("sim.step", json!({"ticks": 1}));
    }
    mirror_garden_variable(server, "building") == json!(0.0)
}

/// Lets the keys of the playthrough go, as the window does after a tap: a key still held
/// would be the move of the tick that lights the next level (`keys` runs on a level that is
/// ready within that tick).
fn mirror_garden_release(server: &mut Server) {
    server.ok(
        "sim.input",
        json!({"entity": "Player", "actions": {"turn_cw": 0, "turn_ccw": 0, "select_next": 0}}),
    );
}

/// The 61 cells of the board as the twin grew `level` of seed 11 (`levels.json`).
fn mirror_garden_board(level: usize) -> Vec<i64> {
    let boards: std::collections::BTreeMap<String, Vec<Vec<i64>>> = serde_json::from_str(
        &std::fs::read_to_string(game("mirror-garden").join("levels.json")).unwrap(),
    )
    .unwrap();
    boards["11"][level - 1].clone()
}

fn assert_mirror_garden_board_is(server: &mut Server, level: usize, what: &str) {
    let vars = mirror_garden_vars_of(server);
    let cells = mirror_garden_cells();
    let grown: Vec<i64> = cells
        .iter()
        .map(|i| vars[&format!("c{i}")].as_f64().unwrap() as i64)
        .collect();
    assert_eq!(grown, mirror_garden_board(level), "{what}");
    assert_mirror_garden_light_is_drawn(&vars);
    assert_eq!(
        vars.get("moves").and_then(Value::as_f64),
        Some(0.0),
        "{what}: no move was made"
    );
}

/// The won screen's *Next level* and the pause menu's *Play this level again* are a command
/// and a move (`move: true` in their buttons' `act`, `design/ui.md`): the host sends
/// `sim.step {move: true}` after the command, the won screen closes by its rule, and the
/// rules ask for the ticks the build still needs (`request_turn()`), so from the click on
/// steps alone grow, light and draw the board. No input is sent: the window would press no
/// key either (`docs/design/turns.md`).
#[test]
fn mirror_garden_s_buttons_grow_and_light_the_board_without_a_key() {
    let dir = game("mirror-garden");
    let project = std::fs::canonicalize(dir.join("project")).unwrap();
    let play: Vec<(String, Value)> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("playthrough.json")).unwrap())
            .unwrap();
    let level_end = play
        .iter()
        .position(|(command, params)| command == "var.set" && params["name"] == "next")
        .expect("the playthrough changes level");
    let mut server = Server::start(
        "serve",
        &["--file", project.to_str().unwrap()],
        &std::env::temp_dir(),
    );
    // The first level is lit by the first step: its rules asked for the tick (before, the
    // first press brought it).
    server.ok("sim.start", json!({}));
    server.ok("var.set", json!({"name": "phase", "value": 1}));
    assert_eq!(
        server.ok("sim.state", json!({"hash": false}))["move_pending"],
        json!(true),
        "the grown level asks for its turn"
    );
    assert!(mirror_garden_settle_by_steps(&mut server, 12));
    assert_mirror_garden_board_is(&mut server, 1, "level 1 after Play");
    for (command, params) in &play[1..level_end] {
        server.ok(command, params.clone());
    }
    mirror_garden_release(&mut server);
    assert_eq!(mirror_garden_variable(&mut server, "phase"), json!(3.0));
    let shown = server.ok("ui.state", json!({}));
    assert_eq!(shown["menu"], json!("won"), "{shown}");
    // What the window sends for the button: the row's `act` as `ui.state` gives it.
    let button = |shown: &Value, id: &str| {
        shown["foot"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap_or_else(|| panic!("no foot item {id}: {shown}"))["act"]
            .clone()
    };
    let next = button(&shown, "next");
    assert_eq!(
        next,
        json!({"op": "command", "command": "var.set", "params": {"name": "next", "value": 1},
               "move": true}),
        "{next}"
    );
    let before = server.ok("sim.state", json!({"hash": false}))["tick"]
        .as_u64()
        .unwrap();
    let answer = server.ok("ui.act", next);
    let sent = answer["sent"].as_array().unwrap();
    assert_eq!(sent.len(), 2, "{answer}");
    assert_eq!(sent[0]["command"], json!("var.set"), "{answer}");
    assert_eq!(sent[0]["ok"], json!(true), "{answer}");
    assert_eq!(sent[1]["command"], json!("sim.step"), "{answer}");
    assert_eq!(sent[1]["params"], json!({"ticks": 1, "move": true}));
    assert_eq!(sent[1]["ok"], json!(true), "{answer}");
    assert_eq!(sent[1]["result"]["tick"], json!(before + 1), "{answer}");
    assert_eq!(
        answer["open"],
        json!(false),
        "the won screen closed by its rule"
    );
    assert_eq!(mirror_garden_variable(&mut server, "level"), json!(2.0));
    assert!(mirror_garden_settle_by_steps(&mut server, 12));
    assert_mirror_garden_board_is(&mut server, 2, "level 2 after Next level");
    assert_eq!(server.ok("ui.state", json!({}))["open"], json!(false));
    // Play this level again, from the pause menu: the same board grown again; the menu stays
    // (it has no condition), as after taking a move back.
    server.ok("ui.open", json!({"menu": "pause"}));
    let shown = server.ok("ui.state", json!({}));
    assert_eq!(shown["menu"], json!("pause"), "{shown}");
    let again = button(&shown, "again");
    assert_eq!(again["move"], json!(true), "{again}");
    server.ok(
        "sim.input",
        json!({"entity": "Player", "actions": {"turn_cw": 1}}),
    );
    server.ok("sim.step", json!({"ticks": 1}));
    assert_eq!(mirror_garden_variable(&mut server, "moves"), json!(1.0));
    mirror_garden_release(&mut server);
    let answer = server.ok("ui.act", again);
    assert_eq!(answer["sent"].as_array().unwrap().len(), 2, "{answer}");
    assert_eq!(answer["menu"], json!("pause"), "the pause menu stays");
    assert!(mirror_garden_settle_by_steps(&mut server, 12));
    assert_mirror_garden_board_is(&mut server, 2, "level 2 grown again");
    let state = server.ok("sim.state", json!({"hash": false}));
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert!(server.finish());
}

/// Mirror Garden's variables after `sim.start` and the first `steps` steps of its playthrough:
/// a `serve` session over the committed world.
fn mirror_garden_vars(steps: usize) -> serde_json::Map<String, Value> {
    let dir = game("mirror-garden");
    let world = text(&dir.join("world.gamecraft"));
    let play: Vec<(String, Value)> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("playthrough.json")).unwrap())
            .unwrap();
    let mut server = Server::start("serve", &["--file", &world], &std::env::temp_dir());
    server.ok("sim.start", json!({}));
    for (command, params) in &play[..steps] {
        server.ok(command, params.clone());
    }
    let mut vars = serde_json::Map::new();
    for offset in [0, 1000] {
        let page = server.ok("world.inspect", json!({"limit": 1000, "offset": offset}));
        if let Some(more) = page["vars"].as_object() {
            vars.extend(more.clone());
        }
    }
    assert!(server.finish());
    vars
}

/// The light the rules of Mirror Garden stamped is the light that is drawn. The board is a
/// hexagon of radius 4 on axial coordinates (q, r); cell (q, r) is index `(q + 5) * 11 + (r + 5)`
/// and side `s` of a cell looks at the cell `DQ[s]`, `DR[s]` further. A trace leaves, on every
/// cell it lights, a stamp `s{i}`: the trace counter and six sides of three bits each; an
/// edge between cells is drawn from the variables `y{3 i + s}` (`s` below 3), one bit each
/// for red, green and blue.
fn assert_mirror_garden_light_is_drawn(vars: &serde_json::Map<String, Value>) {
    const DQ: [i64; 6] = [1, 0, -1, -1, 0, 1];
    const DR: [i64; 6] = [0, 1, 1, 0, -1, -1];
    let number = |name: &str| vars.get(name).and_then(Value::as_f64).unwrap_or(0.0) as i64;
    let cell = |q: i64, r: i64| {
        let on_board =
            (-4..=4).contains(&q) && (-4..=4).contains(&r) && (-4..=4).contains(&(q + r));
        on_board.then_some(((q + 5) * 11 + (r + 5)) as usize)
    };
    let trace = number("tc");
    // The colours a ray of the current trace stamped on side `side` of cell `i`.
    let stamped = |i: usize, side: usize| {
        let stamp = number(&format!("s{i}"));
        if stamp / 262_144 == trace {
            (stamp % 262_144) / 8_i64.pow(side as u32) % 8
        } else {
            0
        }
    };
    let (mut edges, mut lit) = (0, 0);
    for q in -4..=4 {
        for r in -4..=4 {
            let Some(c) = cell(q, r) else { continue };
            for side in 0..3 {
                let Some(m) = cell(q + DQ[side], r + DR[side]) else {
                    continue;
                };
                let expected = stamped(c, side) | stamped(m, side + 3);
                let drawn = number(&format!("y{}", c * 3 + side));
                assert_eq!(drawn, expected, "the edge between cells {c} and {m}");
                lit += usize::from(expected != 0);
                edges += 1;
            }
        }
    }
    assert_eq!(edges, 156, "the board's edges");
    assert!(lit > 0, "no lit edge: the variables were not read");
}

#[test]
fn mirror_garden_draws_the_light_its_rules_stamped() {
    // What is on screen is what the rules say: after two presses of the first level (a cell
    // that stays lit while its edges change) and after the whole playthrough, every edge's
    // bars are the colours the stamps of its two cells give it.
    let play: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(game("mirror-garden").join("playthrough.json")).unwrap(),
    )
    .unwrap();
    // (Choosing a piece is not a move: the third level takes eight turns and four choices.)
    mirror_garden_light_steps(5, 2);
    mirror_garden_light_steps(play.len(), 8);
}

/// `assert_mirror_garden_light_is_drawn` over the world after `steps` steps of the playthrough;
/// `moves` is the number of moves the HUD shows there.
fn mirror_garden_light_steps(steps: usize, moves: i64) {
    let vars = mirror_garden_vars(steps);
    assert_eq!(
        vars.get("moves").and_then(Value::as_f64),
        Some(moves as f64),
        "the moves after {steps} steps"
    );
    assert_mirror_garden_light_is_drawn(&vars);
}

#[test]
fn stackfall_is_lost_by_starting_and_doing_nothing() {
    // The game is started (`phase` 1, what its start screen's Play does) and no key is
    // touched: the pieces stack up in the spawn's columns until one cannot enter.
    let script = text(&game("stackfall").join("lose.json"));
    let state = play("stackfall", Some(&script), "120");
    assert_eq!(status(&state, "five"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
}

/// The state hash after the Skyllop playthrough and 35 s in all (its playthrough wins at
/// 34.4 s with every token and three lives). A change means the simulation, the scripts, the
/// triggers or the example changed.
const SKYLLOP_HASH: &str = "01c5e01a243f0687";
/// After the script that runs east and never jumps: three falls, three lives lost, the game
/// over at 5.8 s, and the hopper back on the pad; the script steps 7.5 s in all.
const SKYLLOP_LOST_HASH: &str = "2e906f1aadf95301";
/// After the script that stands still until the clock runs out (150 s) and 152 s in all.
const SKYLLOP_TIMED_OUT_HASH: &str = "d729bd89e8c69674";

#[test]
fn skyllop_world_is_what_its_build_script_builds() {
    assert_build_matches("skyllop", r#"{"name": "Skyllop", "seed": 11}"#);
}

#[test]
fn skyllop_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("skyllop").join("playthrough.json"));
    let first = play("skyllop", Some(&script), "35");
    assert_eq!(status(&first, "run"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(first["problems"], json!([]), "{first}");
    assert_eq!(first["hash"], SKYLLOP_HASH, "golden hash changed");
    // The hopper stands on the beacon's slab, on the ground, and the clock is stopped.
    let x = first["characters"][0]["position"][0].as_f64().unwrap();
    assert!(x > 144.0 && x < 148.0, "not at the beacon: {x}");
    assert_eq!(first["characters"][0]["grounded"], json!(true), "{first}");
    assert_eq!(first["timers"][0]["state"], json!("idle"), "{first}");
    let second = play("skyllop", Some(&script), "35");
    assert_eq!(first["hash"], second["hash"]);
}

#[test]
fn skyllop_is_lost_by_three_falls() {
    let script = text(&game("skyllop").join("lose.json"));
    let state = play("skyllop", Some(&script), "7");
    assert_eq!(status(&state, "run"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(state["hash"], SKYLLOP_LOST_HASH, "golden hash changed");
    // The last fall brings the hopper back to the pad, where the game-over screen leaves it.
    let x = state["characters"][0]["position"][0].as_f64().unwrap();
    assert!(x > 2.0 && x < 6.0, "not on the start pad: {x}");
}

#[test]
fn skyllop_is_lost_when_the_clock_runs_out() {
    let script = text(&game("skyllop").join("lose-time.json"));
    let state = play("skyllop", Some(&script), "152");
    assert_eq!(status(&state, "run"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(state["hash"], SKYLLOP_TIMED_OUT_HASH, "golden hash changed");
}

/// The state hash after the Burrow Keeper playthrough and 160 s in all (the year ends at
/// 152 s: six workers, the ring round the chamber dug and tilled, 14 roots left).
/// The playthrough uses only the keeper's keys, the pack's own actions, as a person plays
/// it. A change means the simulation, the scripts, the triggers or the example changed
/// (2026-12-06: a worker held by one that stands at a task says so and is got round it,
/// `design/navigation.md`, *Held back by what the mesh does not know*).
const BURROW_KEEPER_HASH: &str = "a1436b7b88982d48";
/// The state hash after the script that leaves the colony alone and 165 s in all: the
/// chamber alone grows too little, the store comes up short day after day (a worker on the
/// second day, the fourth and the fifth), and below four workers, at five days, it is lost.
const BURROW_KEEPER_LOST_HASH: &str = "30b32beefffbc56d";

#[test]
fn burrow_keeper_world_is_what_its_build_script_builds() {
    assert_build_matches("burrow-keeper", r#"{"name": "Burrow Keeper", "seed": 10}"#);
}

#[test]
fn burrow_keeper_is_won_by_the_keys_and_replays_to_the_same_hash() {
    let script = text(&game("burrow-keeper").join("playthrough.json"));
    let first = play("burrow-keeper", Some(&script), "160");
    assert_eq!(status(&first, "year"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(first["problems"], json!([]), "{first}");
    assert_eq!(first["hash"], BURROW_KEEPER_HASH, "golden hash changed");
    // The keeper and the six workers are all that is left standing.
    assert_eq!(first["characters"].as_array().unwrap().len(), 7, "{first}");
    let second = play("burrow-keeper", Some(&script), "160");
    assert_eq!(first["hash"], second["hash"]);
}

/// The state hash after the Lamplighter Drift playthrough and 40 s in all (the game is won
/// at 25.7 s: eighteen lamps, no crash, the night's clock stopped). A change means the
/// simulation, the scripts or the town of the example changed.
const LAMPLIGHTER_WON_HASH: &str = "63e5856c6a225f37";
/// After the script that dives into the roofs until the oil is gone (three crashes, the last
/// at 8.4 s) and 40 s in all.
const LAMPLIGHTER_CRASHED_HASH: &str = "c3dfbce453dab9cc";
/// After the script that holds level until the night falls (150 s; no lamp is lit that high)
/// and 155 s in all.
const LAMPLIGHTER_NIGHT_HASH: &str = "807edc9628b5e801";

#[test]
fn lamplighter_drift_world_is_what_its_build_script_builds() {
    assert_build_matches(
        "lamplighter-drift",
        r#"{"name": "Lamplighter Drift", "seed": 6}"#,
    );
}

#[test]
fn lamplighter_drift_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("lamplighter-drift").join("playthrough.json"));
    let first = play("lamplighter-drift", Some(&script), "40");
    assert_eq!(status(&first, "light"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(first["problems"], json!([]), "{first}");
    assert_eq!(first["hash"], LAMPLIGHTER_WON_HASH, "golden hash changed");
    assert_eq!(first["timers"][0]["state"], json!("idle"), "{first}");
    let second = play("lamplighter-drift", Some(&script), "40");
    assert_eq!(first["hash"], second["hash"]);
}

#[test]
fn burrow_keeper_is_lost_by_leaving_the_colony_alone() {
    let script = text(&game("burrow-keeper").join("lose.json"));
    let state = play("burrow-keeper", Some(&script), "165");
    assert_eq!(status(&state, "year"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(
        state["hash"], BURROW_KEEPER_LOST_HASH,
        "golden hash changed"
    );
    // The keeper and three workers: three starved.
    assert_eq!(state["characters"].as_array().unwrap().len(), 4, "{state}");
}

#[test]
fn lamplighter_drift_is_lost_by_three_crashes() {
    let script = text(&game("lamplighter-drift").join("lose-crash.json"));
    let state = play("lamplighter-drift", Some(&script), "40");
    assert_eq!(status(&state, "light"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(
        state["hash"], LAMPLIGHTER_CRASHED_HASH,
        "golden hash changed"
    );
    assert_eq!(state["timers"][0]["state"], json!("idle"), "{state}");
}

#[test]
fn lamplighter_drift_is_lost_when_the_night_falls() {
    let script = text(&game("lamplighter-drift").join("lose-night.json"));
    let state = play("lamplighter-drift", Some(&script), "155");
    assert_eq!(status(&state, "light"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(state["hash"], LAMPLIGHTER_NIGHT_HASH, "golden hash changed");
}

/// The state hash after the Ridgeback Run playthrough (the course driven dry: eight gates, the
/// jump, no penalty, the race won) and 97 s in all. A change means the simulation, the vehicle
/// model, the rules or the course of the example changed.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
/// Re-pinned 2026-12-25: its trees are of sixteen seeds a species (`entity.scatter`'s
/// `variants`), and a plant's seed is hashed; the run is the same to the bit but for the seeds.
const RIDGEBACK_WON_HASH: &str = "020705993ae48b08";
/// After the playthrough in the rain (`wet` set, the rain at its fullest: 0.7 of the grip),
/// driven again on 2026-12-21: in the morning with the driver slowing for the hollow's mud and
/// for the jump since run-water softened soaked soft ground, and in the afternoon with it
/// slowing for the jump only (the lap is won without slowing for the hollow: 122.7 s against
/// 125.8 s), and 125 s in all.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
/// Re-pinned 2026-12-25: its trees are of sixteen seeds a species (`entity.scatter`'s
/// `variants`), and a plant's seed is hashed; the run is the same to the bit but for the seeds.
const RIDGEBACK_WET_HASH: &str = "b9131187d81fc50f";
/// After the script that starts the race and drives nothing, and 242 s in all: the clock
/// ran out.
/// Re-pinned 2026-12-25: its trees are of sixteen seeds a species (`entity.scatter`'s
/// `variants`), and a plant's seed is hashed; the run is the same to the bit but for the seeds.
const RIDGEBACK_SLOW_HASH: &str = "b6710bcf04f0de00";
/// After the script that puts the car on its roof and leaves it there, and 13 s in all.
/// Re-pinned 2026-12-25: its trees are of sixteen seeds a species (`entity.scatter`'s
/// `variants`), and a plant's seed is hashed; the run is the same to the bit but for the seeds.
const RIDGEBACK_ROOFED_HASH: &str = "c593c760918cfbdc";

#[test]
fn ridgeback_run_world_is_what_its_build_script_builds() {
    assert_build_matches("ridgeback-run", r#"{"name": "Ridgeback Run", "seed": 12}"#);
}

/// A server on the example's committed world, its folder as the read root.
fn ridgeback_server(tag: &str) -> Server {
    let dir = game("ridgeback-run");
    let temp = Temp::new(tag);
    let mut server = Server::start(
        "serve",
        &[
            "--file",
            &text(&dir.join("world.gamecraft")),
            "--automation-read-root",
            &text(&dir),
        ],
        &temp.0,
    );
    server.ok("sim.start", json!({}));
    server
}

/// Sends a script of the example, line by line.
fn ridgeback_script(server: &mut Server, file: &str) {
    let script: Value =
        serde_json::from_str(&std::fs::read_to_string(game("ridgeback-run").join(file)).unwrap())
            .unwrap();
    for step in script.as_array().unwrap() {
        server.ok(step[0].as_str().unwrap(), step[1].clone());
    }
}

/// The car's rigid body, as `sim.state` lists it.
fn ridgeback_car(server: &mut Server) -> Value {
    server.ok("sim.state", json!({"for": "Driver", "hash": false}))["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Car")
        .unwrap()
        .clone()
}

#[test]
fn ridgeback_run_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let script = text(&game("ridgeback-run").join("playthrough.json"));
    let first = play("ridgeback-run", Some(&script), "97");
    assert_eq!(status(&first, "course"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(first["problems"], json!([]), "{first}");
    assert_eq!(first["hash"], RIDGEBACK_WON_HASH, "golden hash changed");
    assert_eq!(first["timers"][0]["state"], json!("idle"), "{first}");
    let second = play("ridgeback-run", Some(&script), "97");
    assert_eq!(first["hash"], second["hash"]);
}

#[test]
fn ridgeback_run_is_won_in_the_rain_by_its_own_playthrough() {
    let script = text(&game("ridgeback-run").join("playthrough-wet.json"));
    let first = play("ridgeback-run", Some(&script), "125");
    assert_eq!(status(&first, "course"), "done", "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(first["problems"], json!([]), "{first}");
    assert_eq!(first["hash"], RIDGEBACK_WET_HASH, "golden hash changed");
    assert_ne!(
        first["hash"], RIDGEBACK_WON_HASH,
        "the rain changes the race"
    );
    let second = play("ridgeback-run", Some(&script), "125");
    assert_eq!(first["hash"], second["hash"]);
}

#[test]
fn ridgeback_run_is_lost_by_a_driver_who_does_nothing() {
    let script = text(&game("ridgeback-run").join("lose-clock.json"));
    let state = play("ridgeback-run", Some(&script), "242");
    assert_eq!(status(&state, "course"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(state["hash"], RIDGEBACK_SLOW_HASH, "golden hash changed");
    assert_eq!(state["timers"][0]["state"], json!("idle"), "{state}");
}

#[test]
fn ridgeback_run_is_lost_when_the_car_stays_on_its_roof() {
    let script = text(&game("ridgeback-run").join("lose-rolled.json"));
    let state = play("ridgeback-run", Some(&script), "13");
    assert_eq!(status(&state, "course"), "failed", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(state["hash"], RIDGEBACK_ROOFED_HASH, "golden hash changed");
}

/// The rules of the race over the control protocol: a gate missed costs ten seconds, the
/// reset key puts the car back on the road before the last gate it took, at rest and facing
/// the course, for ten seconds more; a race in the rain takes longer than the same driving
/// on a dry day, and each keeps a record of its own.
#[test]
fn ridgeback_run_s_rules_are_a_penalty_a_reset_and_a_time_per_weather() {
    // The car is put on the second gate without having passed the first.
    let mut s = ridgeback_server("ridgeback-missed-gate");
    ridgeback_script(&mut s, "miss-gate.json");
    // A world variable of the running world.
    let vars = |s: &mut Server, name: &str| {
        s.ok("world.inspect", json!({}))["vars"][name]
            .as_f64()
            .unwrap()
    };
    assert_eq!(
        s.ok("sim.state", json!({"hash": false}))["trigger_errors"],
        json!([])
    );
    assert_eq!(vars(&mut s, "penalty_s"), 10.0);
    assert_eq!(vars(&mut s, "next"), 3.0, "the second gate counts as taken");
    assert_eq!(vars(&mut s, "phase"), 1.0, "the race goes on");
    assert!(s.finish());

    // R: back on the road before that gate. The reset rule stands the car on `Reset 1` (14 m
    // down the road of that gate) with a hand's width of air under its wheels, facing the way
    // the course runs and level with the road as the world measured it (`yaw1`, `pitch1`,
    // `roll1`), at rest; it must settle onto the road, not be thrown up by it. Put on its
    // side, it comes back on its wheels the same way.
    let mut s = ridgeback_server("ridgeback-reset");
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(game("ridgeback-run").join("reset.json")).unwrap(),
    )
    .unwrap();
    let lines = script.as_array().unwrap();
    for step in lines.iter().take(6) {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    assert_eq!(
        s.ok("sim.state", json!({"hash": false}))["trigger_errors"],
        json!([])
    );
    assert_eq!(vars(&mut s, "penalty_s"), 20.0, "the miss and the reset");
    let spot = |s: &mut Server| {
        s.ok("world.inspect", json!({"limit": 1000}))["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "Reset 1")
            .unwrap_or_else(|| panic!("no entity named Reset 1"))["position"]
            .clone()
    };
    let spot = spot(&mut s);
    let road = |s: &mut Server, angle: &str| vars(s, &format!("{angle}1"));
    let car_y = |car: &Value| car["position"][1].as_f64().unwrap();
    // How far the car is from the spot on the ground plane.
    let away = |car: &Value| {
        let (dx, dz) = (
            car["position"][0].as_f64().unwrap() - spot[0].as_f64().unwrap(),
            car["position"][2].as_f64().unwrap() - spot[2].as_f64().unwrap(),
        );
        (dx * dx + dz * dz).sqrt()
    };
    let speed = |v: &Value| {
        let (x, y, z) = (
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
        );
        (x * x + y * y + z * z).sqrt()
    };
    let car = ridgeback_car(&mut s);
    assert!(away(&car) < 0.05, "not at the spot: {car}");
    let over = car_y(&car) - spot[1].as_f64().unwrap();
    assert!(
        (0.3..0.5).contains(&over),
        "not just above the road: {over} m: {car}"
    );
    assert!(
        (car["rotation_y_deg"].as_f64().unwrap() - road(&mut s, "yaw")).abs() < 0.05,
        "not facing the course: {car}"
    );
    for angle in ["pitch", "roll"] {
        let measured = road(&mut s, angle);
        assert!(
            (car[format!("{angle}_deg")].as_f64().unwrap() - measured).abs() < 0.05,
            "not level with the road ({angle}): {car}"
        );
    }
    assert!(
        speed(&car["velocity_mps"]) < 0.5,
        "not at rest: {}",
        car["velocity_mps"]
    );
    // The rest of the script, with the half second after each reset tick by tick.
    let mut resets = 0;
    let mut upright = Value::Null;
    for step in lines.iter().skip(6) {
        let command = step[0].as_str().unwrap();
        if command == "sim.step" && step[1]["ticks"].as_u64() == Some(30) {
            let mut highest = car_y(&ridgeback_car(&mut s));
            for _ in 0..30 {
                s.ok("sim.step", json!({"ticks": 1}));
                highest = highest.max(car_y(&ridgeback_car(&mut s)));
            }
            resets += 1;
            let rise = highest - spot[1].as_f64().unwrap();
            assert!(
                rise < 0.5,
                "reset {resets}: thrown off the road: {rise} m over the spot"
            );
            assert!(
                rise > 0.1,
                "reset {resets}: into the road: {rise} m over the spot"
            );
            continue;
        }
        s.ok(command, step[1].clone());
        if command == "sim.step" && step[1]["ticks"].as_u64() == Some(5) {
            // Lying on its side, the race still on.
            let side = ridgeback_car(&mut s);
            let tilt = side["pitch_deg"]
                .as_f64()
                .unwrap()
                .abs()
                .max(side["roll_deg"].as_f64().unwrap().abs());
            assert!(tilt > 60.0, "not on its side: {side}");
        }
        if command == "sim.step" && step[1]["ticks"].as_u64() == Some(1) {
            upright = ridgeback_car(&mut s);
        }
    }
    assert_eq!(resets, 2, "the script presses R twice");
    // On its wheels: an angle as the road's, within `within` degrees.
    let up = |s: &mut Server, car: &Value, angle: &str, within: f64| {
        let measured = road(s, angle);
        assert!(
            (car[format!("{angle}_deg")].as_f64().unwrap() - measured).abs() < within,
            "not on its wheels ({angle}): {car}"
        );
    };
    assert!(away(&upright) < 0.05, "not back at the spot: {upright}");
    up(&mut s, &upright, "pitch", 0.05);
    up(&mut s, &upright, "roll", 0.05);
    assert_eq!(vars(&mut s, "penalty_s"), 30.0, "two resets and a miss");
    assert_eq!(vars(&mut s, "phase"), 1.0, "the race goes on");
    assert_eq!(
        vars(&mut s, "rolled_since"),
        0.0,
        "lying on its side is forgotten"
    );
    // Two more seconds: it has settled onto its wheels. The road there is a track with
    // ruts, not the plane the heights under four wheels describe, so the car stands a few
    // degrees off that plane's roll: on its wheels, nearly level. It does not stand still:
    // the reset leaves it in first gear at the idle, where the engine's drivetrain gives
    // neither creep nor drag (the clutch passes nothing until the engine is asked or the
    // wheels turn as fast as the idle in the gear), so on this slope it rolls forward down
    // the road, slowly: 2.8 m in two seconds, 1.8 m/s. The driver's first input catches it
    // (`tools/trace.py reset.json` shows it tick by tick).
    s.ok("sim.step", json!({"ticks": 120}));
    let car = ridgeback_car(&mut s);
    assert!(
        away(&car) < 4.0,
        "it rolled further than the slope explains: {car}"
    );
    up(&mut s, &car, "pitch", 3.0);
    up(&mut s, &car, "roll", 6.0);
    let over = car_y(&car) - spot[1].as_f64().unwrap();
    assert!(
        (0.1..0.6).contains(&over),
        "not standing on the road: {over} m over the spot"
    );
    assert!(
        speed(&car["velocity_mps"]) < 2.5,
        "rolling away faster than the slope explains: {}",
        car["velocity_mps"]
    );
    assert!(s.finish());

    // Dry, then in the rain, by the same driver: two records, the wet one the slower.
    let mut s = ridgeback_server("ridgeback-records");
    let world_text = |s: &mut Server, name: &str| {
        s.ok("world.inspect", json!({}))["vars"][name]
            .as_str()
            .unwrap()
            .to_string()
    };
    let race_time = |s: &mut Server| world_text(s, "time_text");
    let record = |s: &mut Server, name: &str| {
        s.ok("record.get", json!({"name": name}))["value"]
            .as_f64()
            .unwrap()
    };
    ridgeback_script(&mut s, "playthrough.json");
    // The clock script writes the best time on its next round.
    s.ok("sim.step", json!({"ticks": 6}));
    let dry = race_time(&mut s);
    assert_eq!(vars(&mut s, "phase"), 3.0, "won");
    assert_eq!(
        s.ok("sim.state", json!({"hash": false}))["trigger_errors"],
        json!([])
    );
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    ridgeback_script(&mut s, "playthrough-wet.json");
    s.ok("sim.step", json!({"ticks": 6}));
    assert_eq!(vars(&mut s, "phase"), 3.0, "won in the rain");
    assert_eq!(
        s.ok("sim.state", json!({"hash": false}))["trigger_errors"],
        json!([])
    );
    let wet = race_time(&mut s);
    let (dry_s, wet_s) = (record(&mut s, "best_dry_s"), record(&mut s, "best_wet_s"));
    assert!((dry_s - 94.0).abs() < 0.2, "{dry_s} ({dry})");
    assert!(
        wet_s > dry_s + 5.0,
        "{wet_s} ({wet}) is not slower than {dry_s} ({dry})"
    );
    let best = |s: &mut Server| world_text(s, "best_text");
    assert_eq!(best(&mut s), wet, "the HUD shows the best in this weather");
    assert!(s.finish());
}
