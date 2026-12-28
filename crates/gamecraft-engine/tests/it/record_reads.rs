//! What a run's scripts read of the player's records is kept in its journal in a bounded way
//! (2026-12-28, review 1): a read is kept only when it says something new, a rule that reads
//! the same record every tick keeps one read, a change from outside in the middle of an entry
//! replays on the same hash, and past a cap the journal is cut short as past its entries.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_engine::Session;
use gamecraft_world::VarValue;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn var(s: &Session, name: &str) -> gamecraft_world::VarValue {
    s.current_world().vars[name].clone()
}

fn store(value: f64) -> BTreeMap<String, f64> {
    BTreeMap::from([("best_s".to_owned(), value)])
}

/// A session of the example world with a script due every tick that reads `best_s` into
/// `seen`, and a trigger that reads it into `mid` when `go` changes.
/// Steps `ticks` more, as a host does: `sim.step` takes at most 36,000 at a time.
fn step(s: &mut Session, ticks: u64) {
    let mut left = ticks;
    while left > 0 {
        let now = left.min(36_000);
        run(s, "sim.step", json!({"ticks": now}));
        left -= now;
    }
}

fn ticking(store_value: f64) -> Session {
    let mut s = common::example();
    run(
        &mut s,
        "script.add",
        json!({"id": "each_tick", "when": {"event": "tick", "period_ticks": 1},
            "source": "emit(\"var.set\", #{\"name\": \"seen\", \"value\": record(\"best_s\")})"}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "midway", "when": {"event": "var", "name": "go"}, "once": false, "do": [
            {"command": "var.set", "params": {"name": "mid",
             "value": {"expr": "record(\"best_s\")"}}}
        ]}),
    );
    s.set_records(store(store_value));
    s
}

/// The reads the journal keeps, those of its start and of its entries.
fn reads_of(save: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for read in save["journal"]["start_reads"]
        .as_array()
        .into_iter()
        .flatten()
    {
        out.push(read.clone());
    }
    for entry in save["journal"]["entries"].as_array().into_iter().flatten() {
        for read in entry["reads"].as_array().into_iter().flatten() {
            out.push(read.clone());
        }
    }
    out
}

/// `s`, stepped ten more ticks, and `again` the same: the hashes must be the same.
fn ten_more(s: &mut Session, again: &mut Session) {
    for tick in 0..10 {
        let expected = run(s, "sim.step", json!({"ticks": 1}))["hash"].clone();
        let actual = match again.run("sim.step", &json!({"ticks": 1})) {
            Ok(value) => value["hash"].clone(),
            Err(why) => panic!("the step of the loaded run: {why}"),
        };
        if expected != actual {
            println!(
                "tick {tick}: {expected} against {actual}; seen {:?} / {:?}; store {:?} / {:?}",
                var(s, "seen"),
                var(again, "seen"),
                s.record_value("best_s"),
                again.record_value("best_s")
            );
        }
        assert_eq!(expected, actual);
    }
}

#[test]
fn a_rule_that_reads_a_record_every_tick_keeps_one_read() {
    let mut s = ticking(100.0);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    step(&mut s, 100_000);
    assert_eq!(var(&s, "seen"), VarValue::Number(100.0));
    assert_eq!(var(&s, "mid"), VarValue::Number(100.0));
    let save = run(&mut s, "sim.save", json!({}));
    // One read kept in the whole run, with how many reads it answers for.
    let reads = reads_of(&save);
    println!("the reads of 100,000 ticks: {reads:?}");
    assert_eq!(reads.len(), 1, "{reads:?}");
    assert_eq!(reads[0]["name"], json!("best_s"));
    assert_eq!(reads[0]["value"], json!(100.0));
    // Nothing new came: one read, and no count, since it is the first of its entry.
    assert_eq!(reads[0], json!({"name": "best_s", "value": 100.0}));
    // The save holds it once, and a load of it ends on the saved hashes.
    let text = serde_json::to_string(&save).unwrap();
    println!("the save of 100,000 ticks is {} bytes", text.len());
    let mut again = common::example();
    again.set_records(store(100.0));
    run(
        &mut again,
        "sim.load",
        json!({"save": serde_json::from_str::<Value>(&text).unwrap()}),
    );
    assert_eq!(var(&again, "seen"), VarValue::Number(100.0));
    assert_eq!(var(&again, "mid"), VarValue::Number(100.0));
    ten_more(&mut s, &mut again);
}

#[test]
fn the_run_s_own_write_keeps_no_read_and_a_change_from_outside_mid_entry_replays() {
    let mut s = ticking(100.0);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    // The read of the start and thirty of the ticks, each the same as the one before it: one
    // kept, in the start's reads, answering for the thirty after it.
    let save = run(&mut s, "sim.save", json!({}));
    let reads = reads_of(&save);
    println!("after 30 ticks: {reads:?}");
    assert_eq!(reads.len(), 1, "{reads:?}");
    assert_eq!(reads[0], json!({"name": "best_s", "value": 100.0}));

    // The run writes the record itself, from a rule (a trigger's `record.set`, which a
    // replay makes again): no read of the write's value is kept, and the reads after the
    // write say nothing new either.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "writes", "when": {"event": "var", "name": "go"}, "do": [
            {"command": "record.set", "params": {"name": "best_s", "value": 80.0}}
        ]}),
    );
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    // The `var` event runs at the next step, as every one does.
    run(&mut s, "sim.step", json!({"ticks": 10}));
    assert_eq!(s.record_value("best_s"), Some(80.0));
    assert_eq!(var(&s, "seen"), VarValue::Number(80.0));
    let save = run(&mut s, "sim.save", json!({}));
    let reads = reads_of(&save);
    println!("after a rule wrote 80: {reads:?}");
    assert_eq!(reads.len(), 1, "{reads:?}");
    assert_eq!(reads[0], json!({"name": "best_s", "value": 100.0}));
    let mut again = common::example();
    again.set_records(store(7.0));
    run(
        &mut again,
        "sim.load",
        json!({"save": serde_json::from_str::<Value>(&serde_json::to_string(&save).unwrap()).unwrap()}),
    );
    // The store is the player's: the load does not change it (the rule's write is the
    // replay's, in the bare session the load throws away). What the run read is the run's.
    assert_eq!(again.record_value("best_s"), Some(7.0));
    assert_eq!(var(&again, "seen"), VarValue::Number(80.0));
    // The ticks after the load read the store as it is then: with the run's store they go on
    // the run's hashes.
    again.set_records(store(80.0));
    ten_more(&mut s, &mut again);
    // The same from the host, outside any command (`record.set` is not journaled): the
    // replay does not make the write, so the first read after it is kept.
    let mut s = ticking(100.0);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 80.0}),
    );
    run(&mut s, "sim.step", json!({"ticks": 10}));
    let save = run(&mut s, "sim.save", json!({}));
    let reads = reads_of(&save);
    println!("after the host wrote 80: {reads:?}");
    assert_eq!(
        reads,
        vec![
            json!({"name": "best_s", "value": 100.0}),
            json!({"name": "best_s", "value": 80.0}),
        ]
    );
    let mut again = common::example();
    again.set_records(store(7.0));
    run(
        &mut again,
        "sim.load",
        json!({"save": serde_json::from_str::<Value>(&serde_json::to_string(&save).unwrap()).unwrap()}),
    );
    assert_eq!(var(&again, "seen"), VarValue::Number(80.0));
    // The store is still the host's (7): the ticks after the load read it as it is then.
    assert_eq!(again.record_value("best_s"), Some(7.0));
    run(&mut again, "sim.step", json!({"ticks": 1}));
    assert_eq!(var(&again, "seen"), VarValue::Number(7.0));

    // A change from outside between two entries: the host's `set_records` lands where a
    // window's frame loop is between two steps, as a menu's Load does. The new value is
    // kept with the first read of the entry it was read in, and applies at once (`after`
    // is not written); the run replays on the same hashes with a store that says 7.
    let mut s = ticking(100.0);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    s.set_records(store(55.0));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(var(&s, "seen"), VarValue::Number(55.0));
    let save = run(&mut s, "sim.save", json!({}));
    let reads = reads_of(&save);
    println!("the host changed it between two steps: {reads:?}");
    assert_eq!(
        reads,
        vec![
            json!({"name": "best_s", "value": 100.0}),
            json!({"name": "best_s", "value": 55.0}),
        ]
    );
    let mut again = common::example();
    again.set_records(store(7.0));
    run(
        &mut again,
        "sim.load",
        json!({"save": serde_json::from_str::<Value>(&serde_json::to_string(&save).unwrap()).unwrap()}),
    );
    assert_eq!(var(&again, "seen"), VarValue::Number(55.0));
    // The store is still the host's (7): the ticks after the load read it as it is then.
    run(&mut again, "sim.step", json!({"ticks": 1}));
    assert_eq!(var(&again, "seen"), VarValue::Number(7.0));
}

#[test]
fn past_the_cap_the_journal_is_cut_short() {
    // A record changed from outside the run again and again: the host's `set_records` between
    // the ticks, as a party of players would. (A run's own writes need none kept.)
    let mut s = ticking(0.0);
    s.set_record_reads_cap(3);
    run(&mut s, "sim.start", json!({}));
    // The per-tick script reads from tick 1, not at the start. Each change from outside
    // makes one kept read: three fill the cap.
    for value in [1.0, 2.0, 3.0] {
        s.set_records(store(value));
        run(&mut s, "sim.step", json!({"ticks": 1}));
    }
    let save = run(&mut s, "sim.save", json!({}));
    assert_eq!(reads_of(&save).len(), 3, "{:?}", reads_of(&save));
    assert!(!s.journal().unwrap().truncated);
    // The next change makes a read the cap has no room for: the journal is cut short, and
    // the sentence of a truncated journal says so, with why.
    s.set_records(store(4.0));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let journal = s.journal().unwrap();
    assert!(journal.truncated);
    assert_eq!(
        journal.cut_short,
        Some(gamecraft_engine::journal::CutShort::Reads)
    );
    let shown = run(&mut s, "journal.get", json!({}));
    assert_eq!(shown["truncated"], json!(true));
    assert_eq!(shown["cut_short"], json!("reads"));
    let err = s.run("sim.save", &json!({})).unwrap_err().to_string();
    println!("past the cap: {err}");
    assert!(
        err.contains("the journal was cut short past its reads of records"),
        "{err}"
    );
    // And the save is as it was: nothing was recorded past the cap.
    let _ = &save;
}
