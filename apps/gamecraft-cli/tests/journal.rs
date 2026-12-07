//! `play --journal` and `replay`: both prototype playthroughs write journals that replay to
//! the same hash, a journal edited by hand diverges and `--check` names the tick, and
//! `--to-tick` stops early to bisect.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::Value;
use std::path::PathBuf;

fn game(name: &str) -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join(name)
}

fn text(path: &std::path::Path) -> String {
    path.display().to_string()
}

fn one_json(ran: &Ran) -> Value {
    serde_json::from_str(ran.out.trim())
        .unwrap_or_else(|e| panic!("not one line of JSON: {e}: {}{}", ran.out, ran.err))
}

/// Plays a prototype with its playthrough and writes the journal: (state, journal path).
fn play_with_journal(temp: &Temp, name: &str, seconds: &str) -> (Value, PathBuf) {
    let dir = game(name);
    let journal = temp.path(&format!("{name}.journal.json"));
    let ran = run(&[
        "play",
        &text(&dir.join("world.gamecraft")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        seconds,
        "--journal",
        &text(&journal),
    ]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    (one_json(&ran), journal)
}

#[test]
fn both_prototype_playthroughs_write_journals_that_replay() {
    let temp = Temp::new("journal-prototypes");
    for (name, seconds) in [("lantern", "125"), ("skirmish", "60")] {
        let (state, journal) = play_with_journal(&temp, name, seconds);
        let ran = run(&["replay", &text(&journal), "--check"]);
        assert_eq!(ran.code, 0, "{name}: {}{}", ran.out, ran.err);
        let replay = one_json(&ran);
        assert_eq!(replay["hash"], state["hash"], "{name}: {replay}");
        assert_eq!(replay["tick"], state["tick"], "{name}");
        assert_eq!(replay["matches"], true, "{name}");
        assert_eq!(replay["divergence"], Value::Null, "{name}");
        assert!(replay["hashes_checked"].as_u64().unwrap() > 10, "{name}");
    }
}

#[test]
fn a_journal_edited_by_hand_fails_the_check_at_the_edited_tick() {
    let temp = Temp::new("journal-edited");
    let (_, journal) = play_with_journal(&temp, "skirmish", "60");
    let original = std::fs::read_to_string(&journal).unwrap();
    // The third input of the playthrough, at tick 708 + 132 = 840.
    let edited = original.replacen(r#""face":[18,46]"#, r#""face":[18,47]"#, 1);
    assert_ne!(edited, original);
    let path = temp.write("edited.journal.json", &edited);
    let ran = run(&["replay", &text(&path), "--check"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("tick 840"), "{}", ran.err);
    assert!(ran.err.contains("sim.input"), "{}", ran.err);
    // Without --check the answer says so and the exit code is 0.
    let ran = run(&["replay", &text(&path)]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let replay = one_json(&ran);
    assert_eq!(replay["matches"], false);
    assert_eq!(replay["divergence"]["tick"], 840);
}

#[test]
fn to_tick_stops_early_and_prints_the_state() {
    let temp = Temp::new("journal-bisect");
    let (_, journal) = play_with_journal(&temp, "lantern", "30");
    let ran = run(&["replay", &text(&journal), "--to-tick", "500", "--check"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let state = one_json(&ran);
    assert_eq!(state["playing"], true);
    assert_eq!(state["tick"], 500);
    assert!(state["characters"].is_array());
    assert_eq!(state["replay"]["divergence"], Value::Null);
}

#[test]
fn replay_names_what_is_wrong() {
    let temp = Temp::new("journal-bad");
    let ran = run(&["replay"]);
    assert_eq!(ran.code, 2, "{}", ran.err);
    let ran = run(&["replay", "nothing-here.json"]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("nothing-here.json"), "{}", ran.err);
    let bad = temp.write("bad.json", "{\"gamecraft_journal\": 7, \"world\": {}}");
    let ran = run(&["replay", &text(&bad)]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("gamecraft_journal"), "{}", ran.err);
    let ran = run(&["replay", &text(&bad), "--to-tick", "soon"]);
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("--to-tick"), "{}", ran.err);
}

#[test]
fn a_journal_without_hashes_says_the_replay_checked_ticks_only() {
    let temp = Temp::new("journal-no-hashes");
    let (_, journal) = play_with_journal(&temp, "lantern", "10");
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&journal).unwrap()).unwrap();
    for entry in doc["entries"].as_array_mut().unwrap() {
        entry.as_object_mut().unwrap().remove("hash");
    }
    doc["final"] = Value::Null;
    let path = temp.write("bare.journal.json", &doc.to_string());
    let ran = run(&["replay", &text(&path), "--check"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let replay = one_json(&ran);
    assert_eq!(replay["hashes_checked"], 0);
    let caveat = replay["caveat"].as_str().unwrap();
    assert!(caveat.contains("ticks only"), "{caveat}");
    // A journal with hashes carries no caveat.
    let ran = run(&["replay", &text(&journal), "--check"]);
    assert_eq!(one_json(&ran)["caveat"], Value::Null);
}

#[test]
fn replay_from_a_save_checks_the_remaining_journal() {
    use serde_json::json;

    let temp = Temp::new("journal-resume");
    let mut session = gamecraft_engine::Session::new(gamecraft_engine::example_world());
    session.run("sim.start", &json!({})).unwrap();
    session.run("sim.step", &json!({"ticks": 4})).unwrap();
    let save = session.run("sim.save", &json!({})).unwrap();
    let save_path = temp.write("checkpoint.json", &save.to_string());

    session.run("sim.step", &json!({"ticks": 3})).unwrap();
    let expected = session.run("sim.state", &json!({})).unwrap();
    let journal = session.journal().unwrap().to_json().unwrap();
    let path = temp.write("full.journal.json", &journal);
    let args = [
        "replay",
        &text(&path),
        "--from",
        &text(&save_path),
        "--check",
    ];
    let ran = run(&args);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let replay = one_json(&ran);
    assert_eq!(replay["entries_run"], 1);
    assert_eq!(replay["hash"], expected["hash"]);

    let mut edited: Value = serde_json::from_str(&journal).unwrap();
    edited["entries"][1]["hash"] = json!("0000000000000000");
    std::fs::write(&path, edited.to_string()).unwrap();
    let ran = run(&args);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("tick 7"), "{}", ran.err);
}

#[test]
fn replay_from_a_save_can_open_the_worlds_heightmap() {
    use serde_json::json;

    let temp = Temp::new("journal-heightmap");
    // A flat heightmap with one tile. Its samples are kept in the project, outside the save.
    let mut pgm = b"P5\n129 129\n255\n".to_vec();
    pgm.extend(vec![10; 129 * 129]);
    std::fs::write(temp.path("ground.pgm"), pgm).unwrap();
    let mut server = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &text(&temp.0),
            "--automation-write-root",
            &text(&temp.0),
        ],
        &temp.0,
    );
    server.ok(
        "terrain.import",
        json!({"path": "ground.pgm", "size_m": 256}),
    );
    server.ok(
        "project.new",
        json!({"path": "map", "id": "map", "name": "Map", "world": "main"}),
    );
    server.ok("sim.start", json!({}));
    server.ok("sim.step", json!({"ticks": 2}));
    // A relative save path lies in the open project's `saves/<world>/`, not beside the journal
    // (which lies in the write root).
    server.ok("sim.save", json!({"path": "save.json"}));
    server.ok("sim.step", json!({"ticks": 3}));
    let expected = server.ok("sim.state", json!({}));
    server.ok("journal.save", json!({"path": "run.json"}));
    assert!(server.finish());
    let save = temp.path("map/saves/main/save.json");
    assert!(save.is_file(), "the save root of the project");
    assert!(!temp.path("save.json").exists());

    let ran = run(&[
        "replay",
        &text(&temp.path("run.json")),
        "--from",
        &text(&save),
        "--file",
        &text(&temp.path("map")),
        "--check",
    ]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let replay = one_json(&ran);
    assert_eq!(replay["entries_run"], 1);
    assert_eq!(replay["hash"], expected["hash"]);
}

/// A pack's `ammo.json` as a pack writes it by hand: cards with a `meta` object over several
/// lines, keys unsorted, and nothing in the world that names a round. The project opens and
/// plays; a save of that play is the beginning of its journal, so `replay JOURNAL --from SAVE`
/// checks the rest to the same hash, with and without `--file PROJECT`. Before 2026-12-07 the
/// journal of the save was compared with the run's by the text of each card's `meta`, which a
/// save (a JSON value) does not keep, so every save was refused.
#[test]
fn replay_from_a_save_of_a_project_whose_cards_carry_a_meta() {
    use serde_json::json;

    let temp = Temp::new("journal-noted-cards");
    let root = text(&temp.0);
    let mut server = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &temp.0,
    );
    server.ok("file.new", json!({"name": "Range", "seed": 7}));
    server.ok(
        "project.new",
        json!({"path": "range", "id": "range", "name": "Range", "world": "main"}),
    );
    std::fs::write(
        temp.path("range/ammo.json"),
        r#"{
  "ammo": [
    {"id": "note", "name": "a noted round", "calibre": "standard",
     "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0,
     "meta": {
       "z": [1, 2],
       "a": "notes"
     }},
    {"id": "noted", "name": "a second noted round", "calibre": "standard",
     "muzzle_velocity_mps": 790.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0,
     "meta": {
       "a": "more notes",
       "z": [3]
     }},
    {"id": "plain", "name": "a round without notes", "calibre": "standard",
     "muzzle_velocity_mps": 780.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0}
  ]
}"#,
    )
    .unwrap();
    let opened = server.ok("project.open", json!({"path": "range"}));
    assert_eq!(opened["packs"], json!(["range"]));
    server.ok("sim.start", json!({}));
    server.ok("sim.step", json!({"ticks": 12}));
    server.ok("sim.save", json!({"slot": "1"}));
    server.ok("sim.step", json!({"ticks": 3}));
    let expected = server.ok("sim.state", json!({}));
    server.ok("journal.save", json!({"path": "run.json"}));
    assert!(server.finish());
    let save = temp.path("range/saves/main/1.json");
    assert!(save.is_file(), "the save root of the project");
    let journal = temp.path("run.json");
    let journal = text(&journal);
    let save = text(&save);
    let project = text(&temp.path("range"));
    let with_file = vec!["--file", project.as_str()];
    for extra in [Vec::<&str>::new(), with_file] {
        let mut args = vec![
            "replay",
            journal.as_str(),
            "--from",
            save.as_str(),
            "--check",
        ];
        args.extend(extra);
        let ran = run(&args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
        let replay = one_json(&ran);
        assert_eq!(replay["entries_run"], json!(1), "{args:?}: {replay}");
        assert_eq!(replay["hash"], expected["hash"], "{args:?}: {replay}");
        assert_eq!(replay["matches"], true, "{args:?}: {replay}");
    }

    // A save of another run is no checkpoint of the journal. The sentence says so and names
    // both files; before, every problem of `--from` was "the journal cannot start".
    let mut server = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &temp.0,
    );
    server.ok("file.new", json!({"name": "Range", "seed": 8}));
    server.ok("sim.start", json!({}));
    server.ok("sim.step", json!({"ticks": 12}));
    server.ok("sim.save", json!({"path": text(&temp.path("other.json"))}));
    assert!(server.finish());
    let other = text(&temp.path("other.json"));
    let ran = run(&[
        "replay",
        journal.as_str(),
        "--from",
        other.as_str(),
        "--check",
    ]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(
        ran.err
            .contains(&format!("cannot replay `{journal}` from `{other}`"))
            && ran.err.contains("no checkpoint of this journal")
            && ran.err.contains("first 1 entries"),
        "{}",
        ran.err
    );
}
