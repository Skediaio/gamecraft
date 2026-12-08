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
