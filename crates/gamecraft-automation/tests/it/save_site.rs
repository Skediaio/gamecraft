//! A worked site is saved by slot and by relative path and loaded into a host that never saw
//! the run (`docs/design/save.md`, *Slots* and *A site that is saved mid-job*; the site:
//! `common::save_site`): the run and its loaded copy play on to the same hash at every tick
//! under the same orders, and a save of the copy at once is the first checkpoint. A slot lies
//! in the host's store; a relative path in its save root, which a world that is no project
//! has in the data folder under its own key, so the host that loads by path is one that
//! opened the same world document again, as a player does after a restart.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::save_site::{self, OPEN_BUCKET_AFTER, PLAY_ON_TICKS, SAVE_TICK, Site};
use common::{TempDir, ok};
use gamecraft_automation::saves::FolderSlots;
use gamecraft_automation::{Access, Host};
use gamecraft_engine::Session;
use serde_json::{Value, json};

/// A host's access to a folder of its own.
fn access(dir: &TempDir) -> Access {
    Access {
        read_root: Some(dir.path().to_path_buf()),
        write_root: Some(dir.path().to_path_buf()),
        max_world_bytes: None,
        cache_beside_files: false,
    }
}

/// The site's document in a host that keeps its saves in `root`, played to its save tick.
fn host_playing_to_the_save(root: &std::path::Path, dir: &TempDir) -> (Host, Site) {
    let site = save_site::site().unwrap();
    let mut host = Host::new(site.session.document().clone(), access(dir));
    host.set_data_dir(dir.join("data"));
    host.set_saves(Box::new(FolderSlots::new(root.to_path_buf())));
    let session = host.session_mut();
    save_site::run(session, "sim.start", &json!({})).unwrap();
    save_site::start_orders(session, (site.slew, site.upper, site.heaped)).unwrap();
    save_site::play_to_the_save_tick(session, (site.slew, site.upper)).unwrap();
    (host, site)
}

/// A host that never saw the run: the site's document as it was before it played, as a
/// player opens it again after a restart (the same name and seed, so the same save root),
/// keeping its saves in the same folder. The document is taken from a site nobody played.
fn fresh_host(root: &std::path::Path, dir: &TempDir) -> Host {
    let site = save_site::site().unwrap();
    let mut host = Host::new(site.session.document().clone(), access(dir));
    host.set_data_dir(dir.join("data"));
    host.set_saves(Box::new(FolderSlots::new(root.to_path_buf())));
    host
}

/// The tick and state hash of a host's running simulation.
fn state(session: &Session) -> (u64, u64) {
    session
        .live()
        .map(|sim| (sim.tick(), sim.state_hash()))
        .expect("the simulation is not playing")
}

/// Plays a host's session on by `ticks`, one tick a command.
fn step(session: &mut Session, ticks: u64) {
    for _ in 0..ticks {
        save_site::run(session, "sim.step", &json!({"ticks": 1, "hash": false})).unwrap();
    }
}

/// A site saved by `save` and loaded by `load` (a slot, or a relative path): the copy is the
/// run at the save tick, plays on to its hash at every tick, and its own save at once, in
/// another slot, is the first checkpoint; `listed` are the slots the folder lists then, the
/// latest written first (a save by path is no slot).
fn saved_and_loaded(save: Value, load: Value, listed: &[&str], what: &str) {
    let dir = TempDir::new("save-site");
    let root = dir.join("saves");
    let (mut host, site) = host_playing_to_the_save(&root, &dir);
    // The run nobody interrupted: from the save tick on, the same orders as the copy.
    let mut uninterrupted = host.session().clone();
    let saved = ok(&mut host, "sim.save", save);
    assert_eq!(saved["tick"], json!(SAVE_TICK), "{what}: {saved}");
    assert_eq!(
        saved["hash"],
        json!(format!("{:016x}", state(&uninterrupted).1)),
        "{what}: {saved}"
    );
    let mut fresh = fresh_host(&root, &dir);
    let answer = ok(&mut fresh, "sim.load", load);
    assert_eq!(
        answer,
        json!({"tick": SAVE_TICK, "hash": saved["hash"]}),
        "{what}: {answer}"
    );
    assert_eq!(state(fresh.session()), state(&uninterrupted), "{what}");
    // The copy's own save, at once, in another slot, is the first checkpoint: the same tick,
    // hash and history.
    let again = ok(&mut fresh, "sim.save", json!({"slot": "2"}));
    let mut first = saved.clone();
    for field in ["slot", "path", "bytes"] {
        first.as_object_mut().unwrap().remove(field);
    }
    let mut second = again.clone();
    second.as_object_mut().unwrap().remove("slot");
    assert_eq!(
        second, first,
        "{what}: the copy's save is not the first one"
    );
    // The folder lists them, the latest written first.
    let saves = ok(&mut fresh, "sim.saves", json!({}));
    let slots: Vec<&str> = saves["saves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["slot"].as_str().unwrap())
        .collect();
    assert_eq!(slots, listed, "{what}: {saves}");
    // Both play on under the same orders.
    for k in 1..=PLAY_ON_TICKS {
        if k == OPEN_BUCKET_AFTER {
            for session in [&mut uninterrupted, fresh.session_mut()] {
                save_site::bucket_opening(session, &site).unwrap();
            }
        }
        step(&mut uninterrupted, 1);
        step(fresh.session_mut(), 1);
        assert_eq!(
            state(fresh.session()),
            state(&uninterrupted),
            "{what}: tick {k} of the play on"
        );
    }
}

#[test]
fn a_site_saved_by_slot_loads_into_a_fresh_host_and_plays_on_to_the_same_hash() {
    saved_and_loaded(
        json!({"slot": "1"}),
        json!({"slot": "1"}),
        &["2", "1"],
        "by slot",
    );
}

#[test]
fn a_site_saved_by_path_loads_by_its_path_and_plays_on_to_the_same_hash() {
    saved_and_loaded(
        json!({"path": "runs/site.json"}),
        json!({"path": "runs/site.json"}),
        &["2"],
        "by path",
    );
}
