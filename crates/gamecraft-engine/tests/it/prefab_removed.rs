//! An instance loses a component of its prefab while the world plays (`docs/design/journal.md`,
//! *Prefabs*): `entity.remove_component` on an instance works as on any entity, the change is
//! one undo step, kept it is written as `removed_components` and stays lost after save, load
//! and after the prefab changed, an instance inside an instance keeps its loss, `entity.get`
//! shows it, and a component another needs is refused as for an entity without a prefab.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

/// A creature: a box with a health and a tag.
fn creature() -> Value {
    json!({"id": "creature", "name": "Creature", "components": [
        {"type": "shape", "kind": "box", "size": [1.0, 1.0, 1.0]},
        {"type": "health", "max": 100, "current": 100},
        {"type": "tags", "tags": ["creature"]}
    ]})
}

/// A world with the creature prefab and two instances of it, before the simulation.
fn world() -> Session {
    let mut s = Session::new(World::new("removed", 11));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(&mut s, "prefab.add", creature());
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "creature", "name": "Rex", "at": [0, 0]}),
    );
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "creature", "name": "Boss", "at": [4, 0]}),
    );
    s
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The types of the components `entity.get` shows for `id`.
fn kinds(s: &mut Session, id: Value) -> Vec<String> {
    let shown = run(s, "entity.get", json!({"id": id}));
    shown["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["type"].as_str().unwrap().to_owned())
        .collect()
}

fn id_of(s: &mut Session, name: &str) -> Value {
    run(s, "entity.get", json!({"id": name}))["id"].clone()
}

#[test]
fn an_instance_loses_a_component_during_play_and_it_stays_lost() {
    let mut s = world();
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 10}));
    let rex = id_of(&mut s, "Rex");
    let boss = id_of(&mut s, "Boss");
    assert_eq!(
        kinds(&mut s, rex.clone()),
        ["shape", "health", "tags"],
        "whole before"
    );
    // As on any entity: the command answers, and the entity no longer has it.
    run(
        &mut s,
        "entity.remove_component",
        json!({"id": rex, "type": "health"}),
    );
    assert_eq!(kinds(&mut s, rex.clone()), ["shape", "tags"]);
    assert_eq!(kinds(&mut s, boss.clone()), ["shape", "health", "tags"]);
    // Nothing is hidden: entity.get says what it lacks.
    let shown = run(&mut s, "entity.get", json!({"id": rex}));
    assert_eq!(shown["removed_components"], json!(["health"]), "{shown}");
    let shown = run(&mut s, "entity.get", json!({"id": boss}));
    assert!(shown.get("removed_components").is_none(), "{shown}");
    // The whole script is not undone: the simulation goes on with the entity as it is.
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(kinds(&mut s, rex.clone()), ["shape", "tags"]);
    // Kept: the document says it, and the text round-trips.
    run(&mut s, "sim.stop", json!({"keep": true}));
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"removed_components\""), "{text}");
    assert!(text.contains("\"health\""), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, s.document());
    let mut back: Session = Session::new(back);
    assert_eq!(kinds(&mut back, rex), ["shape", "tags"]);
}

#[test]
fn an_instance_loses_a_component_on_the_document_and_undo_puts_it_back() {
    let mut s = world();
    let before = s.document().clone();
    let rex = id_of(&mut s, "Rex");
    run(
        &mut s,
        "entity.remove_component",
        json!({"id": rex, "type": "health"}),
    );
    assert_eq!(kinds(&mut s, rex.clone()), ["shape", "tags"]);
    // One undo step, the component back as the prefab gives it.
    s.undo().unwrap();
    assert_eq!(*s.document(), before);
    assert_eq!(kinds(&mut s, rex), ["shape", "health", "tags"]);
}

#[test]
fn a_removed_component_stays_lost_through_save_and_load_and_a_changed_prefab() {
    let mut s = world();
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 10}));
    let rex = id_of(&mut s, "Rex");
    run(
        &mut s,
        "entity.remove_component",
        json!({"id": rex, "type": "health"}),
    );
    // The prefab changes while the world plays: the instance takes what is new and keeps
    // what it lost.
    let mut changed = creature();
    changed["components"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "glow"}));
    run(&mut s, "prefab.set", changed);
    assert_eq!(kinds(&mut s, rex.clone()), ["shape", "tags", "glow"]);
    let shown = run(&mut s, "entity.get", json!({"id": rex}));
    assert_eq!(shown["removed_components"], json!(["health"]), "{shown}");
    // Saved and loaded into a fresh session: still lost, and it plays on the same.
    let save = run(&mut s, "sim.save", json!({}));
    let mut loaded = Session::new(World::new("fresh", 0));
    run(&mut loaded, "sim.load", json!({"save": save}));
    assert_eq!(kinds(&mut loaded, rex.clone()), ["shape", "tags", "glow"]);
    let shown = run(&mut loaded, "entity.get", json!({"id": rex}));
    assert_eq!(shown["removed_components"], json!(["health"]), "{shown}");
    let state = |s: &Session| s.live().map(|sim| (sim.tick(), sim.state_hash())).unwrap();
    for _ in 0..30 {
        run(&mut s, "sim.step", json!({"ticks": 1}));
        run(&mut loaded, "sim.step", json!({"ticks": 1}));
    }
    assert_eq!(state(&s), state(&loaded));
}

#[test]
fn an_instance_inside_an_instance_keeps_its_loss() {
    let mut s = Session::new(World::new("nested", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(&mut s, "prefab.add", creature());
    run(
        &mut s,
        "prefab.add",
        json!({"id": "store", "name": "Store", "components": [], "children": [
            {"name": "wall", "offset": [2.0, 0.0, 0.0], "components": [
                {"type": "shape", "kind": "box", "size": [0.2, 2.0, 4.0], "solid": true}]},
            {"name": "crate", "prefab": "creature", "offset": [0.0, 0.0, 1.0]}
        ]}),
    );
    let spawned = run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "store", "name": "Depot", "at": [0, 0]}),
    );
    let store = spawned["id"].clone();
    let children = run(&mut s, "entity.get", json!({"id": store}))["children"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(children.len(), 2, "{children:?}");
    let nested = children[1].clone();
    assert_eq!(kinds(&mut s, nested.clone()), ["shape", "health", "tags"]);
    run(
        &mut s,
        "entity.remove_component",
        json!({"id": nested, "type": "health"}),
    );
    assert_eq!(kinds(&mut s, nested.clone()), ["shape", "tags"]);
    // The store's text keeps it as the child's edit; it reads back.
    let text = s.document().to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, s.document());
    // The crate's prefab changes: the nested crate takes what is new and keeps its loss.
    let mut changed = creature();
    changed["components"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "glow"}));
    run(&mut s, "prefab.set", changed);
    assert_eq!(kinds(&mut s, nested.clone()), ["shape", "tags", "glow"]);
    // The store's text keeps the child's loss as its edit's `removed_components`, and the
    // world reads back the same.
    let text = s.document().to_json().unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    let store_entry = file["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == store)
        .unwrap();
    assert_eq!(
        store_entry["child_edits"][0]["removed_components"],
        json!(["health"]),
        "{store_entry}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, s.document());
}

#[test]
fn a_component_another_needs_is_refused_as_for_an_entity_without_a_prefab() {
    // A creature with a body needs its shape: the same refusal, by name, and nothing changed.
    let mut s = world();
    let rex = id_of(&mut s, "Rex");
    run(
        &mut s,
        "entity.set_component",
        json!({"id": rex, "component": {"type": "body"}}),
    );
    refuse(
        &mut s,
        "entity.remove_component",
        json!({"id": rex, "type": "shape"}),
        &["body"],
    );
    assert_eq!(kinds(&mut s, rex), ["shape", "health", "tags", "body"]);
    // An entity of its own, the same case: the same refusal.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Bare", "at": [8, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "body"}
        ]}),
    );
    let bare = id_of(&mut s, "Bare");
    refuse(
        &mut s,
        "entity.remove_component",
        json!({"id": bare, "type": "shape"}),
        &["body"],
    );
}
