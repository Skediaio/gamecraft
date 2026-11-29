//! Vaulting through the commands (`docs/design/vault.md`): `sim.input`'s `vault`, the `vault`
//! event, what `sim.state` shows of a move in progress, and a trigger waiting for it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

/// A flat yard with a 1 m wall (0.2 m thick, its near face 0.6 m ahead of the character) and
/// a character facing it.
fn yard() -> Session {
    let mut s = Session::new(World::new("Yard", 5));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    );
    run(
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -0.7], "components": [
            {"type": "shape", "kind": "box", "size": [4, 1, 0.2], "solid": true}]}),
    );
    run(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"}]}),
    );
    s
}

fn events(r: &Value, name: &str) -> Vec<Value> {
    r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == name)
        .cloned()
        .collect()
}

fn scout(state: &Value) -> &Value {
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Scout")
        .unwrap()
}

#[test]
fn the_press_is_stored_for_its_tick_cleared_by_it_and_listed() {
    let mut s = yard();
    let spec = s.spec("sim.input").unwrap();
    assert!(spec.param("vault").is_some(), "the engine lists the field");
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let r = s
        .run("sim.input", &json!({"entity": "Scout", "vault": true}))
        .unwrap();
    assert_eq!(r["vault"], json!(true), "{r}");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["inputs"][0]["vault"], json!(true));
    assert_eq!(scout(&state)["vault"], json!(null), "not vaulting yet");
    // The tick that tries it clears the field, vault or none.
    let r = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let vault = events(&r, "vault");
    assert_eq!(vault.len(), 1, "{r}");
    assert_eq!(vault[0]["tick"], json!(2));
    assert_eq!(
        (vault[0]["who"].clone(), vault[0]["target"].clone()),
        (json!(2), json!(1))
    );
    assert_eq!(
        (vault[0]["kind"].clone(), vault[0]["height_m"].clone()),
        (json!("over"), json!(1.0))
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["inputs"][0]["vault"], json!(false), "spent");
    let shown = &scout(&state)["vault"];
    assert_eq!(shown["kind"], json!("over"));
    assert_eq!(shown["ticks"], json!(61));
    assert_eq!(shown["done"], json!(1));
    assert_eq!(shown["height_m"], json!(1.0));
    assert_eq!(scout(&state)["grounded"], json!(false));
    // Midway, and landed: on the far side, on the ground, vault null again.
    let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert!(events(&r, "vault").is_empty(), "one event per vault");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(scout(&state)["vault"]["done"], json!(31));
    assert!(scout(&state)["position"][1].as_f64().unwrap() >= 1.0);
    let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(scout(&state)["vault"], json!(null));
    let p = &scout(&state)["position"];
    assert!(
        (p[0].as_f64().unwrap() - 0.0).abs() < 1e-9
            && (p[1].as_f64().unwrap() - 0.0).abs() < 1e-9
            && (p[2].as_f64().unwrap() + 1.4).abs() < 1e-9,
        "{p}"
    );
    assert_eq!(scout(&state)["grounded"], json!(true));
    let _ = r;
}

#[test]
fn a_high_wall_refuses_the_press_and_the_field_is_spent_all_the_same() {
    let mut s = yard();
    s.run(
        "entity.set_component",
        &json!({"id": "Wall", "component": {"type": "shape", "kind": "box", "size": [4, 2, 0.2],
            "solid": true}}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.input", &json!({"entity": "Scout", "vault": true}))
        .unwrap();
    let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert!(events(&r, "vault").is_empty(), "{r}");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["inputs"][0]["vault"], json!(false));
    assert_eq!(scout(&state)["vault"], json!(null));
    let p = &scout(&state)["position"];
    assert_eq!(
        (p[0].clone(), p[1].clone(), p[2].clone()),
        (json!(0.0), json!(0.0), json!(0.0))
    );
}

#[test]
fn a_trigger_waits_for_the_vault_and_names_who_and_what() {
    let mut s = yard();
    s.run(
        "trigger.add",
        &json!({"id": "marked", "when": {"event": "vault", "who": "Scout", "target": "Wall"},
                "do": [{"command": "entity.set_component", "params": {"id": "$target",
                    "component": {"type": "tags", "tags": ["vaulted"]}}}]}),
    )
    .unwrap();
    // A filter that does not match: nothing runs.
    s.run(
        "trigger.add",
        &json!({"id": "never", "when": {"event": "vault", "who": "Wall"},
                "do": [{"command": "var.set", "params": {"name": "nope", "value": 1}}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    // A new body settles on the ground in its first tick; a vault needs it on the ground.
    s.run("sim.step", &json!({"ticks": 1, "hash": false}))
        .unwrap();
    s.run("sim.input", &json!({"entity": "Scout", "vault": true}))
        .unwrap();
    let r = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let fired: Vec<&str> = r["fired"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["trigger"].as_str().unwrap())
        .collect();
    assert_eq!(fired, ["marked"], "{r}");
    let wall = s
        .current_world()
        .entity(gamecraft_world::EntityId(1))
        .unwrap();
    assert!(wall.has_tag("vaulted"));
    assert!(!s.current_world().vars.contains_key("nope"));
    // The event is among the recent ones of `gm.overview`.
    let overview = s.run("gm.overview", &json!({})).unwrap();
    let recent = overview["events"].to_string();
    assert!(
        recent.contains("\"event\":\"vault\"") && recent.contains("\"kind\":\"over\""),
        "{recent}"
    );
}
