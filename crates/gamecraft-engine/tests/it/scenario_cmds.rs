//! The scenario commands: variables, objectives, triggers, messages, and their queries.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse};
use gamecraft_engine::{CommandError, Recipient, Session};
use gamecraft_world::{ObjectiveStatus, VarValue};
use serde_json::json;

#[test]
fn var_set_sets_adds_and_reports_the_previous_value() {
    let mut s = example();
    let r = s
        .run("var.set", &json!({"name": "gold", "value": 10}))
        .unwrap();
    assert_eq!(r, json!({"name": "gold", "value": 10.0, "previous": null}));
    let r = s
        .run("var.set", &json!({"name": "gold", "add": 2.5}))
        .unwrap();
    assert_eq!(r["value"], json!(12.5));
    assert_eq!(r["previous"], json!(10.0));
    // A missing variable counts from 0.
    s.run("var.set", &json!({"name": "fresh", "add": -1}))
        .unwrap();
    assert_eq!(s.document().vars["fresh"], VarValue::Number(-1.0));
    s.run("var.set", &json!({"name": "flag", "value": true}))
        .unwrap();
    s.run("var.set", &json!({"name": "who", "value": "red"}))
        .unwrap();
    assert_eq!(s.document().vars["who"], VarValue::Text("red".into()));
}

#[test]
fn var_set_refuses_what_it_cannot_do() {
    let mut s = example();
    refuse(
        &mut s,
        "var.set",
        json!({"name": "x"}),
        &["`value` or `add`"],
    );
    refuse(
        &mut s,
        "var.set",
        json!({"name": "x", "value": 1, "add": 1}),
        &["not both"],
    );
    refuse(
        &mut s,
        "var.set",
        json!({"name": "x", "value": [1]}),
        &["`value`", "number, a boolean or a string"],
    );
    refuse(
        &mut s,
        "var.set",
        json!({"name": "", "value": 1}),
        &["name"],
    );
    s.run("var.set", &json!({"name": "s", "value": "text"}))
        .unwrap();
    refuse(
        &mut s,
        "var.set",
        json!({"name": "s", "add": 1}),
        &["`add`", "\"s\"", "string"],
    );
    s.run("var.set", &json!({"name": "big", "value": 1e308}))
        .unwrap();
    refuse(
        &mut s,
        "var.set",
        json!({"name": "big", "add": 1e308}),
        &["finite"],
    );
}

#[test]
fn var_remove_names_the_variables_there_are() {
    let mut s = example();
    s.run("var.remove", &json!({"name": "score"})).unwrap();
    assert!(!s.document().vars.contains_key("score"));
    s.run("var.set", &json!({"name": "a", "value": 1})).unwrap();
    refuse(&mut s, "var.remove", json!({"name": "b"}), &["\"b\"", "a"]);
}

#[test]
fn objectives_are_added_changed_listed_and_removed() {
    let mut s = example();
    let r = s
        .run(
            "objective.add",
            &json!({"id": "reach-crate", "title": "Reach the crate", "hidden": true}),
        )
        .unwrap();
    assert_eq!(
        r,
        json!({"id": "reach-crate", "title": "Reach the crate", "status": "open", "hidden": true})
    );
    refuse(
        &mut s,
        "objective.add",
        json!({"id": "reach-crate", "title": "Again"}),
        &["reach-crate", "objective.set"],
    );
    refuse(
        &mut s,
        "objective.add",
        json!({"id": "x", "title": "X", "status": "won"}),
        &["`status`", "\"open\""],
    );
    s.run(
        "objective.set",
        &json!({"id": "reach-crate", "status": "done", "hidden": false}),
    )
    .unwrap();
    let o = s.document().objective("reach-crate").unwrap();
    assert_eq!((o.status, o.hidden), (ObjectiveStatus::Done, false));
    assert_eq!(o.title, "Reach the crate");
    refuse(
        &mut s,
        "objective.set",
        json!({"id": "nope", "status": "done"}),
        &["\"nope\"", "find-oak"],
    );
    let list = s.run("objective.list", &json!({})).unwrap();
    assert_eq!(list["objectives"].as_array().unwrap().len(), 2);
    assert_eq!(
        (
            list["open"].clone(),
            list["done"].clone(),
            list["failed"].clone()
        ),
        (json!(1), json!(1), json!(0))
    );
    s.run("objective.remove", &json!({"id": "reach-crate"}))
        .unwrap();
    refuse(
        &mut s,
        "objective.remove",
        json!({"id": "reach-crate"}),
        &["reach-crate"],
    );
}

fn crate_trigger() -> serde_json::Value {
    json!({
        "id": "at-crate",
        "when": {"event": "enter", "zone": "Crate", "who": "tag:player"},
        "if": {"var": "score", "op": "<", "value": 10},
        "do": [
            {"command": "var.set", "params": {"name": "score", "add": 1}},
            {"command": "entity.set_component", "params": {"id": "$who", "component": {"type": "tags", "tags": ["visited"]}}},
            {"command": "message.show", "params": {"text": "Crate!", "to": "$who"}}
        ]
    })
}

#[test]
fn trigger_add_stores_the_trigger_with_its_defaults() {
    let mut s = example();
    let r = s.run("trigger.add", &crate_trigger()).unwrap();
    assert_eq!(r["id"], json!("at-crate"));
    assert_eq!(r["once"], json!(true));
    assert_eq!(r["enabled"], json!(true));
    let t = s.document().trigger("at-crate").unwrap();
    assert_eq!(t.actions.len(), 3);
    assert!(t.condition.is_some());
    refuse(
        &mut s,
        "trigger.add",
        crate_trigger(),
        &["at-crate", "trigger.set"],
    );
}

#[test]
fn trigger_add_checks_every_step_against_its_command() {
    let mut s = example();
    let with_do =
        |steps: serde_json::Value| json!({"id": "t", "when": {"event": "start"}, "do": steps});
    refuse(
        &mut s,
        "trigger.add",
        with_do(
            json!([{"command": "var.set", "params": {"name": "a", "value": 1}}, {"command": "enviroment.set", "params": {}}]),
        ),
        &[
            "trigger \"t\"",
            "step 2",
            "enviroment.set",
            "environment.set",
        ],
    );
    refuse(
        &mut s,
        "trigger.add",
        with_do(json!([{"command": "environment.set", "params": {"mists": 1}}])),
        &[
            "trigger \"t\"",
            "step 1",
            "environment.set",
            "mists",
            "mist",
        ],
    );
    refuse(
        &mut s,
        "trigger.add",
        with_do(json!([{"command": "sim.step", "params": {}}])),
        &["step 1", "sim.step", "world command"],
    );
    refuse(
        &mut s,
        "trigger.add",
        with_do(json!([{"command": "entity.set", "params": {"id": "$who", "name": "x"}}])),
        &["step 1", "$who", "start"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "enter", "zone": "Crate"},
               "do": [{"command": "var.set", "params": {"name": "$who", "value": 1}}]}),
        &["step 1", "$who", "`name`", "entity"],
    );
    refuse(
        &mut s,
        "trigger.add",
        with_do(json!([{"command": "var.set"}, 3])),
        &["`do[1]`"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "explode"}, "do": []}),
        &["`when`", "explode"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "time", "at_s": -5}, "do": []}),
        &["when.at_s", "-5"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"}, "if": {"var": "a", "op": "~", "value": 1}, "do": []}),
        &["`if`", "op"],
    );
    // A trigger may add triggers; their own steps are checked when they are added.
    s.run(
        "trigger.add",
        &with_do(json!([{"command": "trigger.add", "params": {"id": "later", "when": {"event": "start"}, "do": []}}])),
    )
    .unwrap();
}

#[test]
fn trigger_set_changes_only_what_is_given_and_checks_again() {
    let mut s = example();
    s.run("trigger.add", &crate_trigger()).unwrap();
    s.run(
        "trigger.set",
        &json!({"id": "at-crate", "enabled": false, "once": false}),
    )
    .unwrap();
    let t = s.document().trigger("at-crate").unwrap().clone();
    assert!(!t.enabled && !t.once);
    assert_eq!(t.actions.len(), 3);
    // Changing `when` to an event without an actor makes `$who` wrong.
    refuse(
        &mut s,
        "trigger.set",
        json!({"id": "at-crate", "when": {"event": "time", "at_s": 3}}),
        &["at-crate", "$who"],
    );
    refuse(
        &mut s,
        "trigger.set",
        json!({"id": "nope", "enabled": true}),
        &["\"nope\"", "at-crate"],
    );
    s.run("trigger.remove", &json!({"id": "at-crate"})).unwrap();
    assert!(s.document().trigger("at-crate").is_none());
}

#[test]
fn scenario_commands_change_the_running_world_and_not_the_document() {
    let mut s = playing();
    let doc = s.document().clone();
    s.run("var.set", &json!({"name": "score", "value": 5}))
        .unwrap();
    s.run(
        "objective.set",
        &json!({"id": "find-oak", "status": "failed"}),
    )
    .unwrap();
    s.run("trigger.add", &crate_trigger()).unwrap();
    assert_eq!(s.document(), &doc);
    let live = s.current_world();
    assert_eq!(live.vars["score"], VarValue::Number(5.0));
    assert_eq!(
        live.objective("find-oak").unwrap().status,
        ObjectiveStatus::Failed
    );
    assert!(live.trigger("at-crate").is_some());
}

#[test]
fn messages_show_while_playing_and_expire() {
    let mut s = example();
    refuse(
        &mut s,
        "message.show",
        json!({"text": "Hello"}),
        &["sim.start"],
    );
    s.run("sim.start", &json!({})).unwrap();
    refuse(&mut s, "message.show", json!({"text": ""}), &["`text`"]);
    refuse(
        &mut s,
        "message.show",
        json!({"text": "x", "seconds": 0}),
        &["`seconds`"],
    );
    refuse(
        &mut s,
        "message.show",
        json!({"text": "x", "to": "Nobody"}),
        &["Nobody"],
    );
    let r = s
        .run(
            "message.show",
            &json!({"text": "Find the oak", "to": "Scout", "seconds": 1}),
        )
        .unwrap();
    assert_eq!(r["to"], json!(3));
    assert_eq!(r["until_s"], json!(1.0));
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["messages"][0]["text"], json!("Find the oak"));
    s.run("sim.step", &json!({"seconds": 0.5})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["messages"].as_array().unwrap().len(), 1);
    s.run("sim.step", &json!({"seconds": 0.5})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["messages"], json!([]), "expired at 1 s");
}

/// What a host reads at every frame for its player ([`Session::messages_showing`]) is what
/// `sim.state` answers in `messages`, after every way the messages change: none playing, a
/// start, two shown in one tick, one for a character, one that expired, a stop and a new
/// start. And reading it runs no command.
#[test]
fn the_messages_showing_are_sim_state_s_after_every_change_and_cost_no_command() {
    fn level(s: &mut Session, what: &str) {
        let scout = s.current_world().find("Scout").unwrap();
        for only in [None, Some(scout)] {
            let ran = s.commands_run();
            let showing = s.messages_showing(only);
            assert_eq!(s.commands_run(), ran, "{what}: reading ran a command");
            let params = match only {
                Some(id) => json!({"hash": false, "for": id.0}),
                None => json!({"hash": false}),
            };
            let state = s.run("sim.state", &params).unwrap();
            let expected = state.get("messages").cloned().unwrap_or(json!([]));
            assert_eq!(showing, expected, "{what}, for {only:?}");
        }
    }
    let mut s = example();
    level(&mut s, "nothing plays");
    s.run("sim.start", &json!({})).unwrap();
    level(&mut s, "a start");
    s.run("message.show", &json!({"text": "One", "seconds": 1}))
        .unwrap();
    s.run(
        "message.show",
        &json!({"text": "Two", "to": "Scout", "seconds": 60, "role": "objective"}),
    )
    .unwrap();
    level(&mut s, "two in one tick, one for a character");
    assert_eq!(s.messages_showing(None).as_array().unwrap().len(), 2);
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run("message.show", &json!({"text": "Three", "seconds": 60}))
        .unwrap();
    level(&mut s, "a third the tick after");
    s.run("sim.step", &json!({"seconds": 1.0})).unwrap();
    level(&mut s, "the first expired");
    assert_eq!(s.messages_showing(None).as_array().unwrap().len(), 2);
    s.run("sim.stop", &json!({})).unwrap();
    level(&mut s, "a stop");
    assert_eq!(s.messages_showing(None), json!([]));
    s.run("sim.start", &json!({})).unwrap();
    level(&mut s, "a new start");
    s.run("message.show", &json!({"text": "Again", "seconds": 5}))
        .unwrap();
    level(&mut s, "a message after the new start");
}

/// The messages are numbered from one, never again (also not over a `sim.start`), so a host
/// that shows elsewhere what the session shows its players is given only those shown since
/// it last looked: with the words, who they are for and whom they reach now.
#[test]
fn messages_are_numbered_so_a_host_is_given_only_those_shown_since_it_looked() {
    let mut s = example();
    assert!(s.messages_since(0).is_empty(), "nothing plays");
    s.run("sim.start", &json!({})).unwrap();
    let at_start: Vec<u64> = s.messages_since(0).iter().map(|m| m.seq).collect();
    let last = at_start.last().copied().unwrap_or(0);
    s.run("message.show", &json!({"text": "One", "seconds": 60}))
        .unwrap();
    let scout = s.document().find("Scout").unwrap();
    s.run(
        "message.show",
        &json!({"text": "Two", "to": "Scout", "seconds": 60, "role": "objective"}),
    )
    .unwrap();
    let shown = s.messages_since(last);
    assert_eq!(
        shown.iter().map(|m| m.seq).collect::<Vec<_>>(),
        [last + 1, last + 2]
    );
    let (one, two) = (&shown[0], &shown[1]);
    assert_eq!(one.text, "One");
    assert!(one.to.is_none() && one.recipients.is_none() && one.role.is_none());
    let tick = s.live().unwrap().tick();
    assert_eq!(
        (two.text.as_str(), two.until_tick, two.until_s),
        ("Two", tick + 3600, 60.0)
    );
    assert_eq!(two.to, Some(Recipient::Entity(scout)));
    assert_eq!(two.recipients, Some(vec![scout]));
    assert_eq!(two.role.as_ref().map(|role| role.name()), Some("objective"));
    assert!(two.by_key.is_none());
    assert!(s.messages_since(two.seq).is_empty(), "nothing newer");
    assert_eq!(s.messages_since(one.seq).len(), 1);
    // Expired ones are not given either.
    s.run("sim.step", &json!({"ticks": 3600})).unwrap();
    assert!(s.messages_since(0).is_empty(), "over");

    // A message a failed transaction took back is not shown, and its number is not given again.
    let taken: Result<(), CommandError> = s.transaction(|s| {
        s.run(
            "message.show",
            &json!({"text": "Taken back", "seconds": 60}),
        )?;
        Err(CommandError::Failed("no".into()))
    });
    assert!(taken.is_err());
    assert!(s.messages_since(0).iter().all(|m| m.text != "Taken back"));
    s.run("message.show", &json!({"text": "Three", "seconds": 60}))
        .unwrap();
    let three = s.messages_since(two.seq);
    assert_eq!(three.len(), 1);
    assert_eq!(
        (three[0].seq, three[0].text.as_str()),
        (two.seq + 2, "Three")
    );

    // Not over a restart either: a new run shows nothing, and its first message is the next.
    s.run("sim.stop", &json!({})).unwrap();
    assert!(s.messages_since(0).is_empty(), "nothing plays");
    s.run("sim.start", &json!({})).unwrap();
    let newest = s.messages_since(0).last().map_or(three[0].seq, |m| m.seq);
    s.run("message.show", &json!({"text": "Four"})).unwrap();
    let four = s.messages_since(newest);
    assert_eq!(four.len(), 1);
    assert_eq!(four[0].seq, newest + 1);
    assert!(
        four[0].seq > three[0].seq,
        "a restart gives no number again"
    );
}

#[test]
fn the_queries_describe_the_scenario() {
    let mut s = example();
    let r = s.run("scenario.inspect", &json!({})).unwrap();
    assert_eq!(r["playing"], json!(false));
    assert_eq!(r["vars"], json!({"score": 0.0}));
    assert_eq!(r["objectives"][0]["id"], json!("find-oak"));
    assert_eq!(r["triggers"][0]["id"], json!("oak-found"));
    assert_eq!(r["triggers"][0]["when"]["event"], json!("var"));
    assert_eq!(r["triggers"][0]["fired"], json!(0));
    assert_eq!(r["messages"], json!([]));
    let r = s.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(r["vars"], json!({"score": 0.0}));
    assert_eq!(r["objectives"][0]["title"], json!("Find the oak"));
    assert_eq!(r["trigger_count"], json!(1));
}

#[test]
fn entity_find_filters_by_tag() {
    let mut s = example();
    s.run(
        "entity.set_component",
        &json!({"id": "Crate", "component": {"type": "tags", "tags": ["loot", "wood"]}}),
    )
    .unwrap();
    let r = s.run("entity.find", &json!({"tag": "loot"})).unwrap();
    assert_eq!(r["total"], json!(1));
    assert_eq!(r["entities"][0]["name"], json!("Crate"));
    let r = s.run("entity.find", &json!({"tag": "Loot"})).unwrap();
    assert_eq!(r["total"], json!(0), "tags match exactly");
}

#[test]
fn component_list_has_the_scenario_components() {
    let mut s = example();
    let r = s.run("component.list", &json!({})).unwrap();
    let types: Vec<&str> = r["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["type"].as_str().unwrap())
        .collect();
    for t in ["zone", "interactable", "light", "tags"] {
        assert!(types.contains(&t), "{t}");
    }
}
