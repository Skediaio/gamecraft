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
use gamecraft_automation::Host;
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

/// The messages a host reads at every frame are `sim.state`'s after a save is loaded too
/// ([`gamecraft_engine::Session::messages_showing`]).
#[test]
fn the_messages_showing_are_sim_state_s_after_a_load() {
    let dir = TempDir::new("sim-save-messages");
    let mut h = host_in(&dir);
    h.set_data_dir(dir.join("data"));
    ok(&mut h, "sim.start", json!({}));
    ok(
        &mut h,
        "message.show",
        json!({"text": "Before", "seconds": 60}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 3}));
    ok(&mut h, "sim.save", json!({"path": "quick.json"}));
    ok(
        &mut h,
        "message.show",
        json!({"text": "After", "seconds": 60}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 3}));
    let level = |h: &mut Host, what: &str| {
        let showing = h.session().messages_showing(None);
        let state = ok(h, "sim.state", json!({"hash": false}));
        assert_eq!(showing, state["messages"], "{what}");
        showing.as_array().unwrap().len()
    };
    let before = level(&mut h, "before the load");
    ok(&mut h, "sim.load", json!({"path": "quick.json"}));
    let after = level(&mut h, "after the load");
    println!("messages showing: {before} before the load, {after} after it");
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

/// A server's network session, as far as `net.save` asks it.
struct Serving;

impl gamecraft_automation::NetBackend for Serving {
    fn state(&mut self) -> Result<serde_json::Value, String> {
        Ok(json!({"role": "server", "seats": []}))
    }
}

/// The commands of one run: an input and a step at a time, so that every two make two
/// entries of the journal.
fn play(h: &mut gamecraft_automation::Host, from: u32, to: u32) {
    for i in from..to {
        ok(
            h,
            "sim.input",
            json!({"entity": "Scout", "forward": 1, "yaw_deg": f64::from(i) * 7.0}),
        );
        ok(h, "sim.step", json!({"ticks": 3}));
    }
}

#[test]
fn a_run_past_the_journals_cap_is_cut_into_epochs_that_replay_to_its_hash() {
    // Without epochs, a journal with a cap of 8 entries is cut short and the run cannot be
    // saved: what a server of many players reached in minutes with the old cap.
    let dir = TempDir::new("epochs");
    let mut h = host_in(&dir);
    assert!(err(&mut h, "journal.epoch", json!({"path": "e.json"})).contains("sim.start"));
    ok(&mut h, "sim.start", json!({}));
    h.session_mut().set_journal_cap(8);
    play(&mut h, 0, 10);
    assert!(h.session().journal().unwrap().truncated);
    assert!(err(&mut h, "sim.save", json!({})).contains("truncated"));

    // With an epoch every six entries the same run never reaches the cap.
    let mut h = host_in(&dir);
    ok(&mut h, "sim.start", json!({}));
    h.session_mut().set_journal_cap(8);
    let mut files = Vec::new();
    for epoch in 0..4u32 {
        play(&mut h, epoch * 3, epoch * 3 + 3);
        let path = format!("epoch-{epoch}.json");
        let ended = ok(&mut h, "journal.epoch", json!({"path": path}));
        assert_eq!(ended["epoch"], epoch);
        assert_eq!(ended["entries"], 6);
        assert_eq!(ended["next_epoch"], epoch + 1);
        files.push(path);
    }
    // The last stretch is saved by the server's own command, into a folder of its saves.
    play(&mut h, 12, 15);
    assert!(err(&mut h, "net.save", json!({})).contains("no network session"));
    h.set_net(Some(Box::new(Serving)));
    let saved = ok(&mut h, "net.save", json!({"dir": "saves"}));
    assert_eq!(saved["epoch"], 4);
    assert!(saved["path"].as_str().unwrap().ends_with("epoch-0004.json"));
    files.push("saves/epoch-0004.json".to_string());
    let journal = h.session().journal().unwrap();
    assert!(!journal.truncated);
    assert_eq!(journal.total_entries(), 30);
    let state = ok(&mut h, "sim.state", json!({}));
    assert_eq!(saved["final"]["hash"], state["hash"]);
    // A save holds the history from tick 0, which the epochs wrote away: refused, saying
    // what to do instead.
    let e = err(&mut h, "sim.save", json!({}));
    assert!(e.contains("epoch 5") && e.contains("replay"), "{e}");

    let epochs: Vec<Journal> = files
        .iter()
        .map(|f| Journal::from_json(&std::fs::read_to_string(dir.join(f)).unwrap()).unwrap())
        .collect();
    let replay = Journal::replay_epochs(&epochs).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, state["hash"]);
    assert_eq!(replay.entries_run, 30);
    // Out of order, or with one left out, the epochs do not follow: said, not replayed.
    let skipped = [epochs[0].clone(), epochs[2].clone()];
    let Err(e) = Journal::replay_epochs(&skipped) else {
        panic!("epochs that do not follow were replayed");
    };
    let e = e.to_string();
    assert!(e.contains("epoch 2") && e.contains("epoch 1"), "{e}");
    // An epoch whose start was tampered with is a divergence that names it.
    let mut tampered = epochs.clone();
    tampered[3].epoch.as_mut().unwrap().start.hash = "0000000000000000".into();
    let replay = Journal::replay_epochs(&tampered).unwrap();
    assert!(
        replay
            .divergence
            .unwrap()
            .message
            .contains("epoch 3 starts"),
        "a wrong start is found"
    );
}
