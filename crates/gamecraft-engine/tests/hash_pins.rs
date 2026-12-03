//! A world without `item`, `magazine` or `container` components hashes as it did before
//! inventories existed (`docs/design/inventory.md`, *Hashes*): the state hashes of three
//! scenarios, pinned from the commit before the inventory was built, and the text of the
//! example document.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::{Session, example_world};
use serde_json::{Value, json};

fn hash_of(r: &Value) -> String {
    r["hash"].as_str().unwrap().to_owned()
}

/// The example world, Scout walking and shooting for a few seconds.
fn walking_and_shooting() -> String {
    let mut s = Session::new(example_world());
    s.run("sim.start", &Value::Null).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Scout", "forward": 1, "fire": true}),
    )
    .unwrap();
    hash_of(&s.run("sim.step", &json!({"ticks": 180})).unwrap())
}

/// A world built by commands: a wall, a second character, a prefab instance, steps in between.
fn built_by_commands() -> String {
    let mut s = Session::new(example_world());
    for (c, p) in [
        (
            "entity.add",
            json!({"name": "Wall", "at": [10, 10], "components": [
                {"type": "shape", "kind": "box", "size": [6, 3, 1]}]}),
        ),
        ("prefab.spawn", json!({"prefab": "marker", "at": [3, 3]})),
        (
            "entity.add",
            json!({"name": "Guard", "at": [12, 14], "components": [
                {"type": "character"}, {"type": "health", "max": 100, "current": 100},
                {"type": "launcher", "magazine": 5}]}),
        ),
    ] {
        s.run(c, &p).unwrap();
    }
    s.run("sim.start", &Value::Null).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Guard", "forward": 1, "yaw_deg": 90}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Late", "at": [1, 1], "components": [
        {"type": "shape", "kind": "box"}]}),
    )
    .unwrap();
    hash_of(&s.run("sim.step", &json!({"ticks": 60})).unwrap())
}

/// The example world started and not stepped.
fn at_rest() -> String {
    let mut s = Session::new(example_world());
    s.run("sim.start", &Value::Null).unwrap();
    hash_of(&s.run("sim.step", &json!({"ticks": 1})).unwrap())
}

#[test]
fn worlds_without_inventory_hash_as_before() {
    let got = [walking_and_shooting(), built_by_commands(), at_rest()];
    assert_eq!(
        got,
        [
            "360482d87fceb275".to_owned(),
            "8e7d99e3d864a921".to_owned(),
            "2b359972d71e274e".to_owned(),
        ]
    );
}
