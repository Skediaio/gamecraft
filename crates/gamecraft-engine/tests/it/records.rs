//! Records: what a player's runs leave beside a world (`record_cmds.rs`,
//! `docs/design/records.md`). A rule keeps the best or the last value; nothing of it is in the
//! document, the state hash or the journal, so a second run of a playthrough starts from the
//! same state and ends on the same hash; a host keeps them between sessions; expressions,
//! HUD widgets and menus read them.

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
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn var(s: &Session, name: &str) -> gamecraft_world::VarValue {
    s.current_world().vars[name].clone()
}

/// The example valley, playing, with a trigger that reads the records into variables when
/// `read` changes.
fn playing() -> Session {
    let mut s = common::example();
    run(
        &mut s,
        "trigger.add",
        json!({"id": "read", "when": {"event": "var", "name": "go"}, "once": false, "do": [
            {"command": "var.set", "params": {"name": "best",
             "value": {"expr": "record(\"best_s\")"}}},
            {"command": "var.set", "params": {"name": "there",
             "value": {"expr": "has_record(\"best_s\") + 10 * has_record(\"nope\")"}}},
            {"command": "var.set", "params": {"name": "beat",
             "value": {"expr": "variable(\"time\") < record(\"best_s\")"}}},
            {"command": "record.set",
             "params": {"name": "runs", "value": {"expr": "record(\"runs\") + 1"}}}
        ]}),
    );
    run(&mut s, "var.set", json!({"name": "go", "value": 0}));
    run(&mut s, "var.set", json!({"name": "time", "value": 90.0}));
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 100.0, "keep": "min"}),
    );
    run(&mut s, "record.set", json!({"name": "runs", "value": 0}));
    s
}

#[test]
fn a_record_keeps_the_best_the_highest_or_the_last_and_says_whether_it_changed() {
    let mut s = Session::new(gamecraft_world::World::new("Records", 5));
    assert_eq!(
        run(&mut s, "record.list", json!({})),
        json!({"records": {}})
    );
    assert_eq!(
        run(&mut s, "record.get", json!({"name": "best_s"})),
        json!({"name": "best_s", "value": null})
    );
    assert_eq!(s.records_revision(), 0);
    let first = run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 95.5, "keep": "min"}),
    );
    assert_eq!(
        first,
        json!({"name": "best_s", "value": 95.5, "keep": "min", "kept": true})
    );
    // A slower run changes nothing.
    let slower = run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 98.0, "keep": "min"}),
    );
    assert_eq!(slower["kept"], json!(false));
    assert_eq!(slower["value"], json!(95.5));
    let faster = run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 83.25, "keep": "min"}),
    );
    assert_eq!(faster["kept"], json!(true));
    assert_eq!(s.record_value("best_s"), Some(83.25));
    // The default rule is the last value.
    let last = run(
        &mut s,
        "record.set",
        json!({"name": "last_s", "value": 90.0}),
    );
    assert_eq!(last["keep"], json!("set"));
    assert_eq!(last["kept"], json!(true));
    let same = run(
        &mut s,
        "record.set",
        json!({"name": "last_s", "value": 90.0}),
    );
    assert_eq!(same["kept"], json!(false));
    run(
        &mut s,
        "record.set",
        json!({"name": "score", "value": 3, "keep": "max"}),
    );
    run(
        &mut s,
        "record.set",
        json!({"name": "score", "value": 7, "keep": "max"}),
    );
    let lower = run(
        &mut s,
        "record.set",
        json!({"name": "score", "value": 5, "keep": "max"}),
    );
    assert_eq!(lower["kept"], json!(false));
    assert_eq!(
        run(&mut s, "record.list", json!({})),
        json!({"records": {"best_s": 83.25, "last_s": 90.0, "score": 7.0}})
    );
    assert_eq!(s.records_revision(), 5);
    assert_eq!(
        run(&mut s, "record.remove", json!({"name": "last_s"})),
        json!({"name": "last_s", "removed": true})
    );
    assert_eq!(
        run(&mut s, "record.remove", json!({"name": "last_s"})),
        json!({"name": "last_s", "removed": false})
    );
    assert_eq!(s.record_value("last_s"), None);
    // Nothing of it is a document: no undo step.
    assert!(!s.can_undo());
    // A host hands over what it kept, in place of everything.
    let kept = std::collections::BTreeMap::from([
        ("best_s".to_owned(), 80.0),
        ("x".repeat(201), 1.0),
        ("nan".to_owned(), f64::NAN),
    ]);
    assert_eq!(s.set_records(kept), 1);
    assert_eq!(s.record_value("best_s"), Some(80.0));
    assert_eq!(s.record_value("score"), None);
    assert_eq!(s.records().len(), 1);
}

#[test]
fn records_are_refused_by_name_and_never_touch_the_hash_or_the_journal() {
    let mut s = common::example();
    run(&mut s, "sim.start", json!({}));
    let before = s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    common::refuse(
        &mut s,
        "record.set",
        json!({"name": "best"}),
        &["missing `value` (number)"],
    );
    common::refuse(
        &mut s,
        "record.set",
        json!({"name": "best", "value": "fast"}),
        &["`value` must be number, got the string \"fast\""],
    );
    common::refuse(
        &mut s,
        "record.set",
        json!({"name": "best", "value": 1.0, "keep": "best"}),
        &["`keep` must be one of \"min\", \"max\", \"set\", got \"best\"; the nearest is \"set\""],
    );
    common::refuse(
        &mut s,
        "record.set",
        json!({"name": "  ", "value": 1.0}),
        &["`name` is \"  \"; it must name a record"],
    );
    common::refuse(
        &mut s,
        "record.get",
        json!({"name": ""}),
        &["`name` is \"\"; it must name a record"],
    );
    common::refuse(
        &mut s,
        "record.remove",
        json!({"name": &"x".repeat(201)}),
        &["it must name a record"],
    );
    assert_eq!(s.records_revision(), 0);
    // The same run without the record, beside it.
    let mut plain = s.clone();
    run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 88.0}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(&mut plain, "sim.step", json!({"ticks": 30}));
    let after = s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    let untouched = plain.run("sim.state", &json!({})).unwrap()["hash"].clone();
    assert_eq!(after, untouched);
    assert_ne!(after, before, "the run went on: thirty ticks");
    let journal = s.run("journal.get", &json!({})).unwrap();
    let entry_count = journal["entry_count"].as_u64().unwrap();
    let commands: Vec<&str> = journal["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["command"].as_str().unwrap())
        .collect();
    assert_eq!(commands, ["sim.step"]);
    assert_eq!(entry_count, 1);
    assert_eq!(s.record_value("best_s"), Some(88.0));
}

#[test]
fn expressions_read_records_and_a_trigger_can_count_runs() {
    let mut s = playing();
    // The trigger reads what was recorded: the best, whether it is there, and counts a run.
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(var(&s, "best"), gamecraft_world::VarValue::Number(100.0));
    assert_eq!(var(&s, "there"), gamecraft_world::VarValue::Number(1.0));
    // 90 s is inside the best of 100 s.
    assert_eq!(var(&s, "beat"), gamecraft_world::VarValue::Bool(true));
    assert_eq!(s.record_value("runs"), Some(1.0));
    run(&mut s, "var.set", json!({"name": "go", "value": 2}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(s.record_value("runs"), Some(2.0));
    // A record that is not there is an error an expression check does not see (it reads no
    // world) and a trigger reports.
    run(&mut s, "var.set", json!({"name": "go", "value": 3}));
    run(&mut s, "record.remove", json!({"name": "best_s"}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let errors = s.run("sim.state", &json!({})).unwrap()["trigger_errors"].clone();
    let said = errors.to_string();
    assert!(said.contains("no record `best_s`"), "{said}");
    // expr.check knows the two functions.
    let listed = run(
        &mut s,
        "expr.check",
        json!({"source": "has_record(\"best_s\") * record(\"best_s\")"}),
    );
    let functions: Vec<&str> = listed["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    assert_eq!(functions, ["has_record", "record"]);
}

#[test]
fn a_hud_widget_and_a_menu_show_a_record() {
    use gamecraft_project::hud::{HudCatalog, HudEntry, Profile};
    use std::sync::Arc;

    let mut s = common::example();
    let profile = Profile::parse(
        &json!({"gamecraft_hud": 1, "id": "times", "widgets": [
            {"kind": "text", "bind": "record.best_s"},
            {"kind": "text", "bind": "record.nothere"},
            {"kind": "text", "bind": "record.best_s", "format": "BEST {1}"},
            {"kind": "text", "bind": "stance", "when": {"bind": "record.best_s", "op": "<", "value": 90}}]})
        .to_string(),
        "times.json",
    )
    .unwrap();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(profile),
            pack: None,
        }],
        default: Some("times".into()),
    });
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let widgets = |s: &mut Session| -> Vec<Value> {
        s.run("hud.state", &json!({"for": "Scout"})).unwrap()["widgets"]
            .as_array()
            .unwrap()
            .clone()
    };
    let of = |widgets: &[Value], bind: &str| -> Value {
        widgets
            .iter()
            .find(|w| w["bind"] == bind)
            .unwrap_or_else(|| panic!("no widget bound to {bind} in {widgets:?}"))
            .clone()
    };
    // The widget with a format shows its text.
    let formatted = |widgets: &[Value]| -> Value {
        widgets
            .iter()
            .find(|w| w["text"].as_str().is_some_and(|t| t.starts_with("BEST")))
            .unwrap_or_else(|| panic!("no formatted widget in {widgets:?}"))
            .clone()
    };
    // Not there yet: null, so the last one is not drawn.
    let shown = widgets(&mut s);
    assert_eq!(of(&shown, "record.best_s")["value"], Value::Null);
    assert_eq!(of(&shown, "record.nothere")["value"], Value::Null);
    let gated = of(&shown, "stance");
    assert_eq!(gated["drawn"], json!(false), "{gated}");
    run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 85.5, "keep": "min"}),
    );
    let shown = widgets(&mut s);
    assert_eq!(of(&shown, "record.best_s")["value"], json!(85.5));
    assert_eq!(of(&shown, "record.nothere")["value"], Value::Null);
    assert_eq!(formatted(&shown)["text"], json!("BEST 85.5"));
    assert_eq!(of(&shown, "stance")["drawn"], json!(true));
    // A menu's words take a record, and still no binding of a character's.
    let menu = |arg: &str| {
        json!({"gamecraft_menu": 1, "id": "won", "screens": [
        {"id": "won", "title": "Won", "columns": [{"items": [
            {"kind": "text", "id": "best", "text": {"key": "notice.message", "args": {"text": {"bind": arg}}}}
        ]}]}]})
    };
    let checked = s
        .run("menu.check", &json!({"menu": menu("record.best_s")}))
        .unwrap();
    assert_eq!(checked["ok"], json!(true), "{checked}");
    let checked = s
        .run("menu.check", &json!({"menu": menu("health.share")}))
        .unwrap();
    let said = checked.to_string();
    assert!(said.contains("a menu's text takes plain values"), "{said}");
}

// ---------------------------------------------------------------------------------------------
// What a run read of a record is part of the run: a save loads with it (2026-12-28)

use gamecraft_world::VarValue;

/// A game whose rules read the record `best_s` where they wait for the start and once more
/// in the middle (when `go` changes), the store saying 100. The run begins, the record
/// becomes 90 meanwhile (by the host here, by another session in the tests below), and the
/// middle read sees 90.
fn reading() -> Session {
    let mut s = common::example();
    run(
        &mut s,
        "trigger.add",
        json!({"id": "at_start", "when": {"event": "start"}, "do": [
            {"command": "var.set", "params": {"name": "best",
             "value": {"expr": "record(\"best_s\")"}}}
        ]}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "midway", "when": {"event": "var", "name": "go"}, "once": false, "do": [
            {"command": "var.set", "params": {"name": "mid",
             "value": {"expr": "record(\"best_s\")"}}}
        ]}),
    );
    s.set_records(std::collections::BTreeMap::from([(
        "best_s".to_owned(),
        100.0,
    )]));
    s
}

fn store(value: f64) -> std::collections::BTreeMap<String, f64> {
    std::collections::BTreeMap::from([("best_s".to_owned(), value)])
}

/// The reads the journal of `save` kept: those of the start and those of each entry, in order.
fn reads_of(save: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(reads) = save["journal"].get("start_reads") {
        out.push(reads.clone());
    }
    for entry in save["journal"]["entries"].as_array().into_iter().flatten() {
        if let Some(reads) = entry.get("reads") {
            out.push(reads.clone());
        }
    }
    out
}

fn loaded(save: &Value, records: std::collections::BTreeMap<String, f64>) -> Session {
    let mut again = common::example();
    again.set_records(records);
    again
        .run("sim.load", &json!({"save": save}))
        .unwrap_or_else(|e| panic!("sim.load: {e}"));
    again
}

#[test]
fn a_run_that_read_a_record_loads_with_what_it_read_then() {
    let mut s = reading();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 90.0}),
    );
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 5}));
    // What the run read: 100 at the start, 90 in the middle.
    assert_eq!(var(&s, "best"), VarValue::Number(100.0));
    assert_eq!(var(&s, "mid"), VarValue::Number(90.0));
    let save = run(&mut s, "sim.save", json!({}));
    // The save holds what its scripts read, the name and the value and nothing else: a
    // record the run never read is not in it.
    assert_eq!(
        reads_of(&save),
        vec![
            json!([{"name": "best_s", "value": 100.0}]),
            json!([{"name": "best_s", "value": 90.0}]),
        ]
    );
    let text = serde_json::to_string(&save).unwrap();
    assert!(!text.contains("never_read"), "{text}");

    // The same store again: the load gives the scripts what they read then, and the run
    // goes on from there to the same hashes.
    let mut again = loaded(&save, store(90.0));
    assert_eq!(var(&again, "best"), VarValue::Number(100.0));
    assert_eq!(var(&again, "mid"), VarValue::Number(90.0));
    assert_eq!(
        serde_json::to_string(&run(&mut again, "sim.save", json!({}))).unwrap(),
        text,
        "a save of the loaded run is the save"
    );
    for _ in 0..10 {
        let expected = run(&mut s, "sim.step", json!({"ticks": 1}))["hash"].clone();
        let actual = run(&mut again, "sim.step", json!({"ticks": 1}))["hash"].clone();
        assert_eq!(expected, actual);
    }
    // The replay of the journal, through the same path.
    let replay = s.journal().unwrap().replay(None).unwrap();
    assert!(replay.divergence.is_none(), "{:?}", replay.divergence);

    // Another session changed the record between the save and the load: the load still
    // gives what the run read then, and the store stays what the player has now.
    let mut other = loaded(&save, store(50.0));
    assert_eq!(var(&other, "best"), VarValue::Number(100.0));
    assert_eq!(var(&other, "mid"), VarValue::Number(90.0));
    assert_eq!(other.record_value("best_s"), Some(50.0));
    // After the load the run reads the store as it is now, and writes to it as in any run.
    run(&mut other, "var.set", json!({"name": "go", "value": 2}));
    run(&mut other, "sim.step", json!({"ticks": 1}));
    assert_eq!(var(&other, "mid"), VarValue::Number(50.0));
    run(
        &mut other,
        "record.set",
        json!({"name": "runs", "value": 7.0}),
    );
    assert_eq!(other.record_value("runs"), Some(7.0));
}

#[test]
fn a_start_in_slices_keeps_what_its_scripts_read_too() {
    let mut s = reading();
    s.start_begin().unwrap();
    let mut slices = 0;
    let answer = loop {
        slices += 1;
        if let Some(answer) = s.start_some(&mut || slices % 2 == 0) {
            break answer.unwrap();
        }
    };
    assert_eq!(answer["tick"], json!(0));
    assert!(slices >= 2, "{slices} slices");
    assert_eq!(var(&s, "best"), VarValue::Number(100.0));
    run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 90.0}),
    );
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let save = run(&mut s, "sim.save", json!({}));
    let again = loaded(&save, std::collections::BTreeMap::new());
    assert_eq!(var(&again, "best"), VarValue::Number(100.0));
    assert_eq!(var(&again, "mid"), VarValue::Number(90.0));
}

#[test]
fn a_reads_of_the_host_is_not_kept_and_a_save_without_its_reads_says_what_is_missing() {
    let mut s = reading();
    run(
        &mut s,
        "record.set",
        json!({"name": "never_read", "value": 1.0}),
    );
    run(&mut s, "sim.start", json!({}));
    // The host's own reads: by command and by a menu's condition. None is the run's.
    run(&mut s, "record.get", json!({"name": "best_s"}));
    run(&mut s, "record.list", json!({}));
    let holds = s
        .condition_holds(
            "a menu's `opens`",
            &gamecraft_world::Condition::Expr("record(\"best_s\") > 50".to_owned()),
        )
        .unwrap();
    assert!(holds);
    run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 90.0}),
    );
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let save = run(&mut s, "sim.save", json!({}));
    assert_eq!(
        reads_of(&save),
        vec![
            json!([{"name": "best_s", "value": 100.0}]),
            json!([{"name": "best_s", "value": 90.0}]),
        ]
    );

    // A save written before reads were kept holds none. A run whose scripts read a record
    // that was there cannot be given what they read then: refused, naming the record.
    let mut old = save.clone();
    if let Some(map) = old["journal"].as_object_mut() {
        map.remove("start_reads");
    }
    for entry in old["journal"]["entries"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        if let Some(map) = entry.as_object_mut() {
            map.remove("reads");
        }
    }
    assert!(reads_of(&old).is_empty());
    let mut again = common::example();
    again.set_records(store(90.0));
    let err = again
        .run("sim.load", &json!({"save": old}))
        .unwrap_err()
        .to_string();
    println!("an older save: {err}");
    assert!(err.contains("sim.load"), "{err}");
    assert!(err.contains("`best_s`"), "{err}");
    assert!(err.contains("no read"), "{err}");
    assert!(
        !again.is_playing(),
        "a refused load leaves the session as it was"
    );

    // A window's journal, without a hash after every entry, keeps the reads the same, and
    // loads; one written before reads were kept is refused with the divergence found at the
    // end, and the same words about the record.
    let mut s = reading();
    s.set_journal_hashes(false);
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "record.set",
        json!({"name": "best_s", "value": 90.0}),
    );
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let save = run(&mut s, "sim.save", json!({}));
    let again = loaded(&save, store(90.0));
    assert_eq!(var(&again, "best"), VarValue::Number(100.0));
    assert_eq!(var(&again, "mid"), VarValue::Number(90.0));
    let mut older = save;
    if let Some(map) = older["journal"].as_object_mut() {
        map.remove("start_reads");
    }
    for entry in older["journal"]["entries"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        if let Some(map) = entry.as_object_mut() {
            map.remove("reads");
        }
    }
    let mut again = common::example();
    again.set_records(store(90.0));
    let err = again
        .run("sim.load", &json!({"save": older}))
        .unwrap_err()
        .to_string();
    println!("an older save without entry hashes: {err}");
    assert!(err.contains("the replay ends at tick 3"), "{err}");
    assert!(
        err.contains("reads record `best_s`") && err.contains("no read of it"),
        "{err}"
    );

    // A run whose scripts read a record that was not there loads as it did: the replay
    // reads none, as the run did.
    let mut s = common::example();
    run(
        &mut s,
        "trigger.add",
        json!({"id": "dash", "when": {"event": "start"}, "do": [
            {"command": "var.set", "params": {"name": "there",
             "value": {"expr": "has_record(\"nope\")"}}}
        ]}),
    );
    run(&mut s, "sim.start", json!({}));
    assert_eq!(var(&s, "there"), VarValue::Number(0.0));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let save = run(&mut s, "sim.save", json!({}));
    let mut older = save.clone();
    if let Some(map) = older["journal"].as_object_mut() {
        map.remove("start_reads");
    }
    let mut again = common::example();
    again
        .run("sim.load", &json!({"save": older}))
        .unwrap_or_else(|e| panic!("an older save of a run that read no record: {e}"));
    assert_eq!(var(&again, "there"), VarValue::Number(0.0));
}
