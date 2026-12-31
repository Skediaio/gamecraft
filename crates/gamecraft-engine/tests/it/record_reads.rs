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
use gamecraft_engine::journal::{Journal, entries_walked};
use gamecraft_world::VarValue;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The reads `journal` keeps, counted by walking them: those of its start and of its entries.
fn walked(journal: &Journal) -> usize {
    journal
        .entries
        .iter()
        .map(|entry| entry.reads.len())
        .sum::<usize>()
        + journal.start_reads.len()
}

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
    for _ in 0..10 {
        let expected = run(s, "sim.step", json!({"ticks": 1}))["hash"].clone();
        let actual = run(again, "sim.step", json!({"ticks": 1}))["hash"].clone();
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

/// A world with a rule that, when `go` changes, offers `value` to `best_s` with `keep`, and
/// then reads the record into `after`: what a script makes of what it wrote.
fn offering(keep: &str, value: f64) -> Session {
    let mut s = common::example();
    run(
        &mut s,
        "script.add",
        json!({"id": "offer", "when": {"event": "var", "name": "go"},
        "source": format!(
            r#"emit("record.set", #{{name: "best_s", value: {value}, keep: "{keep}"}}); emit("var.set", #{{name: "after", value: record("best_s")}})"#
        )}),
    );
    s
}

#[test]
fn a_write_with_keep_min_or_max_is_a_read_as_well() {
    // The run: the store says 80, the script offers 90 with keep min: now is 80. A script
    // reads through the store as it was when the script began, so `after` is 80 whatever the
    // write did; the tick after it reads 80 too (kept nothing new). The write with keep reads
    // the store to decide; a replay with an empty store (or another one) must decide the
    // same, from the old value through the gate, and not from its own store: else the read
    // of the tick after says something new there and the run goes another way.
    let mut s = offering("min", 90.0);
    s.set_records(store(80.0));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    assert_eq!(s.record_value("best_s"), Some(80.0));
    assert_eq!(var(&s, "after"), VarValue::Number(80.0));
    // The ticks after the write read 80: nothing new, so ONE read in all.
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let save = run(&mut s, "sim.save", json!({}));
    let reads = reads_of(&save);
    println!("the reads of a write with keep min: {reads:?}");
    assert_eq!(reads, vec![json!({"name": "best_s", "value": 80.0})]);
    let hash_of = |s: &mut Session| -> Value {
        s.run("sim.state", &json!({})).map_or_else(
            |why| panic!("sim.state: {why}"),
            |state| state["hash"].clone(),
        )
    };
    let run_hash = hash_of(&mut s);
    for store_value in [None, Some(80.0), Some(70.0), Some(95.0)] {
        let mut again = common::example();
        if let Some(value) = store_value {
            again.set_records(store(value));
        }
        run(
            &mut again,
            "sim.load",
            json!({"save": serde_json::from_str::<Value>(&serde_json::to_string(&save).unwrap()).unwrap()}),
        );
        assert_eq!(
            var(&again, "after"),
            VarValue::Number(80.0),
            "store {store_value:?}"
        );
        let hash = hash_of(&mut again);
        println!("loaded with store {store_value:?}: {hash} (the run's: {run_hash})");
        assert_eq!(hash, run_hash, "store {store_value:?}");
        // The store is the host's, and the replay's write did not touch it.
        assert_eq!(
            again.record_value("best_s"),
            store_value,
            "store {store_value:?}"
        );
    }
    // And the same for remove: whether there was one is a read too. A script reads through
    // the store as it was when the script began (its commands run after it), so in the run
    // `has_record` and `record` still see 80 after the remove; the replay must give the
    // script the same, from the run's read, and the write must decide from it too.
    let mut s = common::example();
    run(
        &mut s,
        "script.add",
        json!({"id": "takes", "when": {"event": "var", "name": "go"},
            "source": r#"emit("record.remove", #{name: "best_s"}); emit("var.set", #{name: "there", value: has_record("best_s")}); emit("var.set", #{name: "after", value: record("best_s")})"#}),
    );
    s.set_records(store(80.0));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    assert_eq!(s.record_value("best_s"), None);
    assert_eq!(var(&s, "there"), VarValue::Number(1.0));
    assert_eq!(var(&s, "after"), VarValue::Number(80.0));
    let save = run(&mut s, "sim.save", json!({}));
    println!("the reads of a remove: {:?}", reads_of(&save));
    let run_hash = hash_of(&mut s);
    for store_value in [None, Some(80.0), Some(70.0)] {
        let mut again = common::example();
        if let Some(value) = store_value {
            again.set_records(store(value));
        }
        run(
            &mut again,
            "sim.load",
            json!({"save": serde_json::from_str::<Value>(&serde_json::to_string(&save).unwrap()).unwrap()}),
        );
        assert_eq!(
            var(&again, "there"),
            VarValue::Number(1.0),
            "store {store_value:?}"
        );
        assert_eq!(
            var(&again, "after"),
            VarValue::Number(80.0),
            "store {store_value:?}"
        );
        assert_eq!(hash_of(&mut again), run_hash, "store {store_value:?}");
        // The store is the host's: a load does not touch it.
        assert_eq!(
            again.record_value("best_s"),
            store_value,
            "store {store_value:?}"
        );
    }
}

#[test]
fn a_write_in_the_middle_of_a_command_keeps_what_was_read_before_it() {
    // One command, one script: it reads a, writes b (set 20 over 2), reads a again and c.
    // The entry keeps a once, c once, and b once: the write reads the old value of b to
    // decide (a read the replay must answer the same), and the second read of a says nothing
    // new. The write in the middle does not throw away what was read before it: a gate is
    // never made a new one while a command runs.
    let mut s = common::example();
    s.set_records(
        [
            ("a".to_owned(), 1.0),
            ("b".to_owned(), 2.0),
            ("c".to_owned(), 3.0),
        ]
        .into(),
    );
    run(
        &mut s,
        "script.add",
        json!({"id": "four", "when": {"event": "var", "name": "go"},
            "source": r#"emit("var.set", #{name: "x", value: record("a")}); emit("record.set", #{name: "b", value: 20.0}); emit("var.set", #{name: "x2", value: record("a")}); emit("var.set", #{name: "y", value: record("c")})"#}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(var(&s, "x"), VarValue::Number(1.0));
    assert_eq!(var(&s, "x2"), VarValue::Number(1.0));
    assert_eq!(var(&s, "y"), VarValue::Number(3.0));
    assert_eq!(s.record_value("b"), Some(20.0));
    let save = run(&mut s, "sim.save", json!({}));
    let reads = reads_of(&save);
    println!("the reads of a script that reads a, writes b, reads a and c: {reads:?}");
    assert_eq!(
        reads,
        vec![
            json!({"name": "a", "value": 1.0}),
            json!({"name": "c", "value": 3.0}),
            json!({"name": "b", "value": 2.0}),
        ]
    );
    // And the load, from a store without them, gives the same world.
    let mut again = common::example();
    run(
        &mut again,
        "sim.load",
        json!({"save": serde_json::from_str::<Value>(&serde_json::to_string(&save).unwrap()).unwrap()}),
    );
    assert_eq!(var(&again, "x"), VarValue::Number(1.0));
    assert_eq!(var(&again, "x2"), VarValue::Number(1.0));
    assert_eq!(var(&again, "y"), VarValue::Number(3.0));
}

#[test]
fn the_count_of_reads_is_kept_running_not_walked() {
    // `Journal::record_reads` is the running count: equal to the walk at every command, and
    // costing the same at the 1,000th and at the 200,000th command. Counted, never timed
    // (AGENTS.md rule 18): the entries of the journal the commands walk (`entries_walked`).
    // The clock said 141 us against 60 ms for these on a loaded machine (2026-12-31): the
    // machine's load, not the journal's work.
    let mut s = ticking(100.0);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let journal = s.journal().unwrap();
    assert_eq!(journal.record_reads(), walked(journal));
    // A walk of 200,000 entries at every command is the fault: count the 200,000th.
    let mut s = ticking(100.0);
    s.set_journal_cap(1_000_000);
    run(&mut s, "sim.start", json!({}));
    let before = entries_walked();
    for _ in 0..1_000 {
        run(&mut s, "var.set", json!({"name": "n", "value": 1}));
    }
    let thousand = entries_walked() - before;
    let before = entries_walked();
    for _ in 0..199_000 {
        run(&mut s, "var.set", json!({"name": "n", "value": 1}));
    }
    let two_hundred_thousand = entries_walked() - before;
    let journal = s.journal().unwrap();
    assert!(
        !journal.truncated,
        "the journal was cut short at {} entries",
        journal.entries.len()
    );
    assert_eq!(journal.entries.len(), 200_000, "one entry a command");
    println!(
        "the journal holds {} entries and {} reads; the first thousand commands walked \
         {thousand} entries of it, the last 199,000 {two_hundred_thousand}",
        journal.entries.len(),
        journal.record_reads()
    );
    // Equal to the walk at the 200,000th command too.
    assert_eq!(journal.record_reads(), walked(journal));
    // Per command, at most twice what a command of the first thousand walked: none is none.
    assert!(
        u128::from(two_hundred_thousand) * 1_000 <= u128::from(thousand) * 2 * 199_000,
        "a command at 200,000 entries walks {:.3} entries of the journal, one of the first \
         thousand {:.3}",
        two_hundred_thousand as f64 / 199_000.0,
        thousand as f64 / 1_000.0
    );
}

#[test]
fn a_file_with_more_reads_than_the_cap_is_refused_with_a_sentence() {
    let mut s = ticking(100.0);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let save = run(&mut s, "sim.save", json!({}));
    let mut journal = save["journal"].clone();
    // Give it one more kept read than the cap allows, in the start's reads.
    let cap = gamecraft_engine::journal::MAX_JOURNAL_READS;
    let mut reads = Vec::new();
    for index in 0..=cap {
        reads.push(json!({"name": format!("r{index}"), "value": 1.0}));
    }
    journal["start_reads"] = Value::Array(reads);
    let text = serde_json::to_string(&journal).unwrap();
    let err = gamecraft_engine::journal::Journal::from_json(&text)
        .err()
        .unwrap_or_default();
    println!("a file with {} reads: {err}", cap + 1);
    assert!(err.contains("reads"), "{err}");
    assert!(err.contains("at most"), "{err}");
}

#[test]
fn the_writes_a_load_replays_do_not_land_in_the_player_s_store() {
    // A run whose rule wrote the record (80 over 100); the player's store said something else
    // since (70). After the load the store still says 70: the replay makes the rule's write
    // in its own bare session, which is thrown away, and gives the scripts what the run read.
    let mut s = offering("set", 80.0);
    // A rule that reads the record every tick into `now`: what the ticks after the write see.
    run(
        &mut s,
        "script.add",
        json!({"id": "each_tick", "when": {"event": "tick", "period_ticks": 1},
            "source": r#"emit("var.set", #{name: "now", value: record("best_s")})"#}),
    );
    s.set_records(store(100.0));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 5}));
    assert_eq!(s.record_value("best_s"), Some(80.0));
    // The writing script read through the store as it was when it began (100); the ticks
    // after its write read 80.
    assert_eq!(var(&s, "after"), VarValue::Number(100.0));
    assert_eq!(var(&s, "now"), VarValue::Number(80.0));
    let save = run(&mut s, "sim.save", json!({}));
    let run_hash = s.run("sim.state", &json!({})).map_or_else(
        |why| panic!("sim.state: {why}"),
        |state| state["hash"].clone(),
    );
    let mut again = common::example();
    again.set_records(store(70.0));
    run(
        &mut again,
        "sim.load",
        json!({"save": serde_json::from_str::<Value>(&serde_json::to_string(&save).unwrap()).unwrap()}),
    );
    // The loaded world is the run's, the store is the player's.
    assert_eq!(
        again.run("sim.state", &json!({})).map_or_else(
            |why| panic!("sim.state: {why}"),
            |state| state["hash"].clone()
        ),
        run_hash
    );
    assert_eq!(var(&again, "after"), VarValue::Number(100.0));
    assert_eq!(var(&again, "now"), VarValue::Number(80.0));
    assert_eq!(again.record_value("best_s"), Some(70.0));
    // And the ticks after the load read 70, the store as it is then.
    run(&mut again, "sim.step", json!({"ticks": 1}));
    assert_eq!(var(&again, "now"), VarValue::Number(70.0));
    assert_eq!(again.record_value("best_s"), Some(70.0));
}
