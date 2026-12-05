//! A behaviour decides with a state machine that is data
//! (`docs/design/state-machines.md`, *A behaviour's graph*), on the engine's side: `sim.start`
//! hands the packs' graphs to the simulation and a behaviour plays the one it names; a
//! behaviour that names one it cannot run is said in the problems and plays the engine's own;
//! `ai.set` names a graph; `ai.inspect` shows the graph a behaviour runs and where it is in
//! it; graphs handed over while playing are taken at once.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_project::graphs::GraphOf;
use gamecraft_sim::BEHAVIOUR_GRAPH_ID;
use gamecraft_sim::behaviour::builtin_graph_text;
use gamecraft_world::World;
use gamecraft_world::statemachine::Machine;
use serde_json::{Value, json};
use std::sync::Arc;

/// A sentry that holds its post whatever it sees: one state, held while an enemy is noticed.
const SENTRY: &str = r#"{
    "gamecraft_graph": 1, "id": "sentry", "name": "Sentry",
    "summary": "A guard that never leaves its post.",
    "start": "guard",
    "parameters": [{"name": "enemy", "kind": "bool"}],
    "states": [{"id": "guard", "clip": "guard"}],
    "transitions": [
        {"from": "guard", "to": "guard", "when": [{"param": "enemy", "op": "==", "value": true}]}
    ]
}"#;

fn sentry() -> GraphOf {
    GraphOf {
        id: "sentry".to_string(),
        pack: Some("game".to_string()),
        machine: Arc::new(Machine::parse(SENTRY, "graphs/sentry.json").unwrap()),
    }
}

/// The engine's own graph under another name, changed as `change` says.
fn own_as(id: &str, change: impl FnOnce(&mut Value)) -> GraphOf {
    let mut doc: Value = serde_json::from_str(builtin_graph_text()).unwrap();
    change(&mut doc);
    doc["id"] = json!(id);
    GraphOf {
        id: id.to_string(),
        pack: Some("game".to_string()),
        machine: Arc::new(Machine::from_value(&doc, "test graph").unwrap()),
    }
}

/// A flat field in daylight: a red guard at the origin facing north, with a behaviour naming
/// `graph` and no reaction time, and a blue player 40 m to the north, in plain view.
fn field(graph: &str) -> Session {
    let mut s = Session::new(World::new("Field", 5));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    run(
        "entity.add",
        json!({"name": "Player", "at": [0, -40], "components": [
            {"type": "character"}, {"type": "health", "max": 1000000, "current": 1000000},
            {"type": "tags", "tags": ["team:blue"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Guard", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "launcher", "rate_s": 1},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0, "graph": graph},
            {"type": "tags", "tags": ["team:red"]}]}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

#[test]
fn sim_start_hands_the_graphs_over_and_a_behaviour_plays_the_one_it_names() {
    let mut s = field("sentry");
    s.set_graphs(vec![sentry()]);
    let started = ok(&mut s, "sim.start", json!({}));
    assert_eq!(started["problems"], json!([]), "{started}");
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(
        v["state"]["state"], "guard",
        "it holds its post: {}",
        v["state"]
    );
    assert_eq!(v["graph"]["named"], "sentry");
    assert_eq!(v["graph"]["id"], "sentry");
    assert_eq!(v["graph"]["own"], false);
    assert_eq!(v["graph"]["state"]["id"], "guard");
    assert_eq!(v["graph"]["state"]["doing"], "guard");
    assert_eq!(v["graph"]["fed"]["enemy"], true, "fed what it sees");
    assert_eq!(v["graph"]["refused"], Value::Null);
    assert_eq!(v["graph"]["problems"], json!([]));
    assert!(v["graph"]["state"]["since_s"].as_f64().unwrap() > 0.0);

    // The engine's own graph under another name: the same decisions as the engine's own.
    let mut t = field("twin");
    t.set_graphs(vec![own_as("twin", |_| {})]);
    let mut own = field("");
    ok(&mut t, "sim.start", json!({}));
    ok(&mut own, "sim.start", json!({}));
    for _ in 0..40 {
        ok(&mut t, "sim.step", json!({"ticks": 1}));
        ok(&mut own, "sim.step", json!({"ticks": 1}));
    }
    let (t, own) = (
        ok(&mut t, "ai.inspect", json!({"entity": "Guard"})),
        ok(&mut own, "ai.inspect", json!({"entity": "Guard"})),
    );
    assert_eq!(t["state"], own["state"], "the same state, to the bit");
    assert_eq!(t["state"]["state"], "engage");
    assert_eq!(t["graph"]["id"], "twin");
    assert_eq!(t["graph"]["state"]["id"], "engage");
    assert_eq!(own["graph"]["id"], BEHAVIOUR_GRAPH_ID);
    assert_eq!(own["graph"]["named"], Value::Null);
    assert_eq!(own["graph"]["own"], true);
}

#[test]
fn a_behaviour_that_names_a_graph_it_cannot_run_is_said_and_plays_the_engines_own() {
    // Not there.
    let mut s = field("nobody");
    let started = ok(&mut s, "sim.start", json!({}));
    let said = "a behaviour names graph `nobody`, which cannot be run: no graph of that name; \
                the nearest is `behaviour`; the graphs are: behaviour; it runs the engine's \
                own";
    assert_eq!(started["problems"], json!([said]), "{started}");
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["state"]["state"], "engage", "the engine's own decides");
    assert_eq!(v["graph"]["id"], BEHAVIOUR_GRAPH_ID);
    assert_eq!(v["graph"]["own"], true);
    assert_eq!(v["graph"]["refused"], said);
    assert_eq!(
        ok(&mut s, "sim.state", json!({}))["problems"],
        json!([said]),
        "said once"
    );

    // There, but not one a behaviour can decide with: a state that names no doing.
    let mut s = field("limping");
    s.set_graphs(vec![own_as("limping", |doc| {
        doc["states"][0]["clip"] = json!("stand");
    })]);
    let listed = ok(&mut s, "graph.list", json!({}));
    let limping = listed["graphs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["id"] == "limping")
        .unwrap();
    assert_eq!(limping["behaviour"], false, "graph.list says so beforehand");
    let started = ok(&mut s, "sim.start", json!({}));
    let problems = started["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{started}");
    let said = problems[0].as_str().unwrap();
    assert!(
        said.starts_with(
            "a behaviour names graph `limping`, which cannot be run: graph `limping`: \
             states[0].clip `stand`: the engine has no doing of that name; the nearest is `"
        ),
        "{said}"
    );
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["state"]["state"], "engage");
    assert_eq!(v["graph"]["id"], BEHAVIOUR_GRAPH_ID);
    assert_eq!(v["graph"]["refused"], said);
}

#[test]
fn a_graph_handed_over_while_playing_is_taken_at_once() {
    let mut s = field("sentry");
    let started = ok(&mut s, "sim.start", json!({}));
    assert_eq!(
        started["problems"].as_array().unwrap().len(),
        1,
        "{started}"
    );
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["state"]["state"], "engage", "the engine's own until then");
    // The host hands the pack's graphs over: from the next tick on it is put on its graph, in
    // the state that does what it was doing.
    s.set_graphs(vec![sentry()]);
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["graph"]["id"], "sentry");
    assert_eq!(v["graph"]["refused"], Value::Null);
    assert_eq!(
        v["graph"]["state"],
        json!({"id": "guard", "doing": "guard", "time_s": 0.0, "since_s": 0.0}),
        "in its start state, not stepped yet"
    );
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(
        v["graph"]["state"]["id"], "guard",
        "the sentry has no engage: its start"
    );
    assert_eq!(v["state"]["state"], "guard");
}

#[test]
fn ai_set_names_the_graph_and_refuses_what_is_not_an_id() {
    let mut s = field("");
    let v = ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "graph": "sentry"}),
    );
    assert_eq!(v["set"][0]["behaviour"]["graph"], "sentry");
    // While editing: the graph it would run, and why not the one it names, said before
    // anything plays.
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["graph"]["named"], "sentry");
    assert_eq!(
        v["graph"]["id"], BEHAVIOUR_GRAPH_ID,
        "no graphs handed over yet"
    );
    assert_eq!(v["graph"]["own"], true);
    assert_eq!(
        v["graph"]["refused"],
        "a behaviour names graph `sentry`, which cannot be run: no graph of that name; the nearest is `behaviour`; the graphs are: behaviour; it runs the engine's own"
    );
    assert_eq!(v["graph"]["state"], Value::Null);
    s.set_graphs(vec![sentry()]);
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["graph"]["id"], "sentry");
    assert_eq!(v["graph"]["own"], false);
    assert_eq!(v["graph"]["refused"], Value::Null);
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "graph": "has spaces"}),
        &["behaviour.graph", "has spaces"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "graph": 5}),
        &["`graph`"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard"}),
        &["nothing to set"],
    );
    // On the running world: put on another graph at once.
    let v = ok(&mut s, "ai.set", json!({"entity": "Guard", "graph": ""}));
    assert_eq!(v["set"][0]["behaviour"]["graph"], "");
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["state"]["state"], "engage", "the engine's own");
    let v = ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "graph": "sentry"}),
    );
    assert_eq!(v["set"][0]["behaviour"]["graph"], "sentry");
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["graph"]["id"], "sentry");
    assert_eq!(v["graph"]["own"], false);
    assert_eq!(v["graph"]["refused"], Value::Null);
    assert_eq!(v["graph"]["state"]["id"], "guard", "in its start state");
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(
        v["state"]["state"], "guard",
        "it holds its post from now on"
    );
}
