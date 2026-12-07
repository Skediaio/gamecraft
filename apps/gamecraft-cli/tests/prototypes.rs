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
const SKIRMISH_HASH: &str = "874045419b2b22f1";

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
/// from where it stood when a parcel left the world).
const COURIER_HASH: &str = "cf7c7380a0ada92e";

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
/// it. A change means the simulation, the scripts, the triggers or the example changed.
const BURROW_KEEPER_HASH: &str = "b5b98cfdeabbf066";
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
