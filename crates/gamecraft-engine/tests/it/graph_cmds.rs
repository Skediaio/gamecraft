//! The state machines as data: `graph.list`, `graph.get` and `graph.check`, with the engine's
//! own locomotion and behaviour graphs and a pack's beside them
//! (`docs/design/state-machines.md`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_project::graphs::{GraphOf, builtin_locomotion, builtin_locomotion_text};
use gamecraft_sim::behaviour::{self, builtin_graph_text};
use gamecraft_world::{World, statemachine::Machine};
use serde_json::{Value, json};
use std::sync::Arc;

/// A pack's graph that adds a limp to the locomotion: a `wounded` parameter, a `limp` state
/// whose clip falls back to the walk, entered when wounded and moving and left when not.
const LIMP: &str = r#"{
    "gamecraft_graph": 1, "id": "limp", "name": "Limp",
    "summary": "A character's locomotion with a limp when wounded.",
    "start": "idle",
    "parameters": [
        {"name": "speed_mps", "kind": "number", "default": 0},
        {"name": "wounded", "kind": "bool", "default": false}
    ],
    "states": [
        {"id": "idle", "clip": "idle"},
        {"id": "walk", "clip": "walk", "fallback": ["idle"], "last_resort": "none",
         "rate": "speed_over_declared", "band": "stand"},
        {"id": "limp", "clip": "limp", "fallback": ["walk", "idle"], "last_resort": "none",
         "rate": "speed_over_declared", "band": "stand", "min_time_s": 1.5,
         "doc": "A wounded walk; held for a moment once entered."}
    ],
    "transitions": [
        {"from": "*", "to": "limp", "when": [
            {"param": "speed_mps", "op": ">=", "value": 0.05},
            {"param": "wounded", "op": "==", "value": true}], "priority": 5},
        {"from": "*", "to": "walk", "when": [{"param": "speed_mps", "op": ">=", "value": 0.05}]},
        {"from": "*", "to": "idle"}
    ]
}"#;

fn limp() -> GraphOf {
    GraphOf {
        id: "limp".to_string(),
        pack: Some("game".to_string()),
        machine: Arc::new(Machine::parse(LIMP, "graphs/limp.json").unwrap()),
    }
}

/// A bare session has the engine's own locomotion and behaviour graphs and no other; a
/// pack's graph handed over is listed before them with its pack, and the list counts what
/// the document holds and says whether a behaviour may name it.
#[test]
fn the_graphs_there_are_are_listed() {
    let mut s = Session::new(World::new("Empty", 1));
    let listed = s.run("graph.list", &json!({})).unwrap();
    let graphs = listed["graphs"].as_array().unwrap();
    assert_eq!(graphs.len(), 2, "{listed}");
    assert_eq!(graphs[0]["id"], "locomotion");
    assert_eq!(graphs[0]["pack"], Value::Null);
    assert_eq!(graphs[0]["states"], 11);
    assert_eq!(graphs[0]["transitions"], 13);
    assert_eq!(graphs[0]["parameters"], 6);
    assert_eq!(graphs[0]["behaviour"], false, "clips are not doings");
    assert!(graphs[0]["summary"].as_str().is_some_and(|t| !t.is_empty()));
    assert_eq!(graphs[1]["id"], "behaviour");
    assert_eq!(graphs[1]["pack"], Value::Null);
    assert_eq!(graphs[1]["states"], 7);
    assert_eq!(graphs[1]["transitions"], 14);
    assert_eq!(graphs[1]["parameters"], 16);
    assert_eq!(graphs[1]["behaviour"], true);

    s.set_graphs(vec![limp()]);
    let listed = s.run("graph.list", &json!({})).unwrap();
    let graphs = listed["graphs"].as_array().unwrap();
    assert_eq!(
        graphs
            .iter()
            .map(|g| (g["id"].as_str().unwrap(), g["pack"].as_str()))
            .collect::<Vec<_>>(),
        [
            ("limp", Some("game")),
            ("locomotion", None),
            ("behaviour", None)
        ]
    );
    assert_eq!(graphs[0]["states"], 3);
    assert_eq!(graphs[0]["name"], "Limp");
    assert_eq!(graphs[0]["behaviour"], false);

    // A pack's copy of the engine's own behaviour graph with a state naming no doing.
    let mut doc: Value = serde_json::from_str(builtin_graph_text()).unwrap();
    doc["states"][0]["clip"] = json!("stand");
    s.set_graphs(vec![GraphOf {
        id: "limping".to_string(),
        pack: Some("game".to_string()),
        machine: Arc::new(Machine::from_value(&doc, "graphs/limping.json").unwrap()),
    }]);
    let listed = s.run("graph.list", &json!({})).unwrap();
    assert_eq!(listed["graphs"][0]["id"], "limping");
    assert_eq!(listed["graphs"][0]["behaviour"], false);
}

/// The engine's own behaviour graph is there to be copied into a pack: its document is the
/// file beside the simulation's module, to the text, and it is valid.
#[test]
fn the_engines_own_behaviour_graph_is_its_file() {
    let mut s = Session::new(World::new("Empty", 1));
    let got = s.run("graph.get", &json!({"id": "behaviour"})).unwrap();
    assert_eq!(got["id"], "behaviour");
    assert_eq!(got["pack"], Value::Null);
    let file = Machine::parse(builtin_graph_text(), "file").unwrap();
    assert_eq!(got["machine"], file.to_json());
    assert_eq!(*behaviour::builtin_graph(), file);
    assert_eq!(file.id, behaviour::GRAPH_ID);
    behaviour::check_graph(&file).unwrap();
    let out = s.run("graph.check", &json!({"id": "behaviour"})).unwrap();
    assert_eq!(out, json!({"valid": true, "errors": [], "warnings": []}));
}

/// A graph comes as its document, in a stable order: what a pack writes. The engine's own is
/// the one beside the module, to the text.
#[test]
fn a_graph_is_its_document() {
    let mut s = Session::new(World::new("Empty", 1));
    let got = s.run("graph.get", &json!({"id": "locomotion"})).unwrap();
    assert_eq!(got["id"], "locomotion");
    assert_eq!(got["pack"], Value::Null);
    let machine = &got["machine"];
    assert_eq!(machine["gamecraft_graph"], 1);
    assert_eq!(machine["start"], "idle");
    assert_eq!(machine["fade_s"], 0.2);
    assert_eq!(machine["states"].as_array().unwrap().len(), 11);
    assert_eq!(machine["transitions"].as_array().unwrap().len(), 13);
    let walk = machine["states"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "walk")
        .cloned()
        .unwrap();
    assert_eq!(walk["clip"], "walk");
    assert_eq!(walk["fallback"], json!(["idle"]));
    assert_eq!(walk["last_resort"], "none");
    assert_eq!(walk["rate"], "speed_over_declared");
    assert_eq!(walk["play"], "loop");
    assert_eq!(walk["band"], "stand");
    // Left out, the engine's own.
    let own = s.run("graph.get", &json!({})).unwrap();
    assert_eq!(own, got);
    // The document in the answer is the file's, field for field.
    let file = Machine::parse(builtin_locomotion_text(), "file").unwrap();
    assert_eq!(machine, &file.to_json());
    assert_eq!(builtin_locomotion().to_json(), file.to_json());

    s.set_graphs(vec![limp()]);
    let got = s.run("graph.get", &json!({"id": "limp"})).unwrap();
    assert_eq!(got["pack"], "game");
    assert_eq!(got["machine"]["states"].as_array().unwrap().len(), 3);
    assert_eq!(
        got["machine"]["states"][2],
        json!({
            "id": "limp", "clip": "limp", "fallback": ["walk", "idle"], "last_resort": "none",
            "rate": "speed_over_declared", "play": "loop", "band": "stand", "min_time_s": 1.5,
            "doc": "A wounded walk; held for a moment once entered."
        })
    );
}

/// An unknown graph, and an id of another kind, are errors that name the parameter and say
/// what there is.
#[test]
fn an_unknown_graph_is_refused() {
    let mut s = Session::new(World::new("Empty", 1));
    refuse(
        &mut s,
        "graph.get",
        json!({"id": "limp"}),
        &["`limp`", "the graphs are locomotion, behaviour"],
    );
    refuse(&mut s, "graph.get", json!({"id": 5}), &["`id`"]);
    refuse(
        &mut s,
        "graph.get",
        json!({"id": "limp", "pack": "game"}),
        &["`pack`"],
    );
    refuse(&mut s, "graph.list", json!({"id": "x"}), &["`id`"]);
    refuse(
        &mut s,
        "graph.check",
        json!({"id": "limp"}),
        &["`limp`", "the graphs are locomotion, behaviour"],
    );
}

/// The check of a valid graph says so and what is odd about it; one that is not valid has its
/// problems as sentences that name the machine, the state and the field. A document of one's
/// own is checked as it is, before it is written.
#[test]
fn a_graph_is_checked() {
    let mut s = Session::new(World::new("Empty", 1));
    let own = s.run("graph.check", &json!({})).unwrap();
    assert_eq!(own, json!({"valid": true, "errors": [], "warnings": []}));

    // What `graph.get` gives is valid as it is.
    let doc = s.run("graph.get", &json!({"id": "locomotion"})).unwrap()["machine"].clone();
    let again = s.run("graph.check", &json!({"machine": doc})).unwrap();
    assert_eq!(again["valid"], true);

    // Broken: a transition to a state that does not exist, a fade out of range, a condition
    // on a parameter the machine does not have, a number compared with a flag.
    let broken = json!({
        "gamecraft_graph": 1, "id": "broken", "name": "Broken", "start": "a", "fade_s": 0.2,
        "parameters": [{"name": "run", "kind": "bool", "default": false}],
        "states": [{"id": "a", "clip": "ca"}, {"id": "b", "clip": "cb", "last_resort": "none"}],
        "transitions": [
            {"from": "a", "to": "nowhere", "fade_s": 30},
            {"from": "*", "to": "b", "when": [
                {"param": "speed", "op": ">", "value": 1},
                {"param": "run", "op": ">=", "value": 1}]}
        ]
    });
    let out = s.run("graph.check", &json!({"machine": broken})).unwrap();
    assert_eq!(out["valid"], false, "{out}");
    assert_eq!(out["warnings"], json!([]));
    let errors: Vec<String> = out["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap().to_string())
        .collect();
    let has = |needle: &str| {
        assert!(
            errors.iter().any(|e| e.contains(needle)),
            "no error contains {needle:?}: {errors:?}"
        )
    };
    has("transitions[0].to");
    has("nowhere");
    has("transitions[0].fade_s");
    has("transitions[1].when[0].param");
    has("`speed`");
    has("transitions[1].when[1].value");
    has("transitions[1].when[1].op");
    assert_eq!(errors.len(), 5, "{errors:?}");

    // Not a document at all.
    let out = s
        .run("graph.check", &json!({"machine": {"id": "x"}}))
        .unwrap();
    assert_eq!(out["valid"], false);
    assert!(
        out["errors"][0]
            .as_str()
            .unwrap()
            .contains("not a valid state machine"),
        "{out}"
    );

    // Valid, with a warning: a state nothing reaches.
    let odd = json!({
        "gamecraft_graph": 1, "id": "odd", "name": "Odd", "start": "a",
        "states": [{"id": "a", "clip": "ca"}, {"id": "lost", "clip": "c", "last_resort": "none"}],
        "transitions": []
    });
    let out = s.run("graph.check", &json!({"machine": odd})).unwrap();
    assert_eq!(out["valid"], true);
    assert_eq!(
        out["warnings"],
        json!(["states[1]: no transition reaches state `lost`"])
    );

    // A pack's graph by id, and the engine's own.
    s.set_graphs(vec![limp()]);
    let out = s.run("graph.check", &json!({"id": "limp"})).unwrap();
    assert_eq!(out["valid"], true, "{out}");

    // Refused: a document of another kind, or both a document and an id.
    refuse(
        &mut s,
        "graph.check",
        json!({"machine": "limp"}),
        &["`machine`"],
    );
    refuse(
        &mut s,
        "graph.check",
        json!({"machine": {"id": "x"}, "id": "locomotion"}),
        &["not both"],
    );
    refuse(&mut s, "graph.check", json!({"id": 7}), &["`id`"]);
}
