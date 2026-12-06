//! `journal.save`: the journal of a directed session is written inside the write root and
//! replays to the same hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::*;
use gamecraft_engine::journal::Journal;
use serde_json::json;

#[test]
fn a_saved_journal_replays_to_the_same_hash() {
    let dir = TempDir::new("journal");
    let mut h = host_in(&dir);
    assert!(err(&mut h, "journal.save", json!({"path": "early.json"})).contains("sim.start"));
    ok(&mut h, "sim.start", json!({}));
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Scout", "forward": 1, "face": [0, -40]}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 20}));
    ok(&mut h, "environment.set", json!({"mist": 0.5}));
    ok(&mut h, "sim.step", json!({"ticks": 20}));
    let state = ok(&mut h, "sim.state", json!({}));
    let saved = ok(&mut h, "journal.save", json!({"path": "run.journal.json"}));
    assert_eq!(saved["entries"], 4);
    assert_eq!(saved["final"]["tick"], 40);
    assert_eq!(saved["final"]["hash"], state["hash"]);
    let text = std::fs::read_to_string(dir.join("run.journal.json")).unwrap();
    assert_eq!(saved["bytes"], text.len());
    let journal = Journal::from_json(&text).unwrap();
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, state["hash"]);

    // After sim.stop the journal can still be saved; an existing file needs overwrite.
    ok(&mut h, "sim.stop", json!({}));
    let e = err(&mut h, "journal.save", json!({"path": "run.journal.json"}));
    assert!(e.starts_with("journal.save: "), "{e}");
    assert!(e.contains("overwrite"), "{e}");
    ok(
        &mut h,
        "journal.save",
        json!({"path": "run.journal.json", "overwrite": true}),
    );
    let e = err(&mut h, "journal.save", json!({"path": "run.txt"}));
    assert!(e.contains(".json"), "{e}");
    let e = err(&mut h, "journal.save", json!({"path": "../out.json"}));
    assert!(e.contains(".."), "{e}");
}

#[test]
fn a_running_save_can_be_kept_in_a_file_and_loaded_from_it() {
    let dir = TempDir::new("sim-save");
    let mut h = host_in(&dir);
    // No project, no world file: the save root is a folder of the user's data for the document
    // (its name and seed), named by the test so that nothing touches the account's own.
    let data = dir.join("data");
    h.set_data_dir(data.clone());
    let root = gamecraft_automation::saves::user_root(&data, &h.save_key());

    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 3}));
    let saved = ok(&mut h, "sim.save", json!({"path": "quick.json"}));
    assert_eq!(saved["tick"], 3);
    let bytes = std::fs::read(root.join("quick.json")).unwrap();
    assert_eq!(saved["bytes"], bytes.len());
    assert!(
        !dir.join("quick.json").exists(),
        "not the write root: the save root"
    );
    let file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(file["tick"], saved["tick"]);
    assert_eq!(file["hash"], saved["hash"]);

    let e = err(&mut h, "sim.save", json!({"path": "quick.json"}));
    assert!(e.contains("overwrite"), "{e}");
    let e = err(
        &mut h,
        "sim.load",
        json!({"path": "quick.json", "save": saved}),
    );
    assert!(e.contains("path") && e.contains("save"), "{e}");
    let e = err(&mut h, "sim.load", json!({"path": "../quick.json"}));
    assert!(e.contains("`path`") && e.contains(".."), "{e}");

    ok(&mut h, "sim.step", json!({"ticks": 5}));
    std::fs::write(root.join("cut.json"), &bytes[..bytes.len() / 2]).unwrap();
    let e = err(&mut h, "sim.load", json!({"path": "cut.json"}));
    assert!(e.starts_with("sim.load:") && e.contains("cut.json"), "{e}");
    assert_eq!(ok(&mut h, "sim.state", json!({}))["tick"], 8);

    ok(&mut h, "sim.load", json!({"path": "quick.json"}));
    let state = ok(&mut h, "sim.state", json!({}));
    assert_eq!(state["tick"], saved["tick"]);
    assert_eq!(state["hash"], saved["hash"]);
}
