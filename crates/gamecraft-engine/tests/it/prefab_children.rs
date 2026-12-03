//! One child of one prefab instance, changed or removed by command: the entity commands on
//! the child (`entity.set_component`, `entity.set`, `entity.remove`), what the file keeps
//! (only the difference from the prefab, written on the instance), and what a change of the
//! prefab keeps. The rules: `docs/design/journal.md`, *Children are derived data*.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::example;
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A house with three children: a door on its south side, a yard behind it and a step in
/// front of the door.
fn house() -> Value {
    json!({
        "id": "house",
        "name": "House",
        "components": [{"type": "shape", "kind": "box", "size": [6, 4, 8]}],
        "children": [
            {"name": "Door", "offset": [0, 0, 4.5],
             "components": [{"type": "interactable", "prompt": "Open"}]},
            {"name": "Yard", "offset": [0, 0, 8], "rotation_y_deg": 90,
             "components": [{"type": "zone", "shape": "box", "size": [6, 4]}]},
            {"name": "Step", "offset": [1, 0, 4.75],
             "components": [{"type": "shape", "kind": "box", "size": [2, 0.2, 1],
                             "color": [0.5, 0.5, 0.5]}]}
        ]
    })
}

/// A fresh session of the example world with the house prefab and two instances: `a` at
/// (10, 0, 10), facing north, and `b` at (-6, 0, 9), turned 33 degrees.
fn street() -> (Session, Value, Value) {
    let mut s = example();
    run(&mut s, "prefab.add", house());
    let a = run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "house", "position": [10, 0, 10]}),
    );
    let b = run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "house", "position": [-6, 0, 9], "rotation_y_deg": 33}),
    );
    (s, a, b)
}

/// The ids of an instance's children.
fn children(instance: &Value) -> [u64; 3] {
    let ids: Vec<u64> = instance["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_u64().unwrap())
        .collect();
    [ids[0], ids[1], ids[2]]
}

fn close(at: &Value, want: [f64; 3]) {
    let got = at.as_array().unwrap();
    for (axis, w) in want.iter().enumerate() {
        let g = got[axis].as_f64().unwrap();
        assert!((g - w).abs() < 1e-9, "{at} is not {want:?}");
    }
}

/// The entity `id` in a world file, or `None` when the file does not write it.
fn entry(file: &Value, id: u64) -> Option<&Value> {
    file["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"].as_u64() == Some(id))
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

fn key_set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// What `entity.get` says of `id`: where it stands, how it is turned and its components.
/// No entity has `id` any more: `entity.get` refuses it and names it.
fn gone(s: &mut Session, id: u64) {
    let e = s
        .run("entity.get", &json!({"id": id}))
        .expect_err(&format!("entity {id} still exists"));
    assert!(e.to_string().contains(&id.to_string()), "{e}");
}

fn look(s: &mut Session, id: u64) -> Value {
    let got = run(s, "entity.get", json!({"id": id}));
    json!({
        "position": got["position"],
        "rotation_y_deg": got["rotation_y_deg"],
        "components": got["components"],
    })
}

/// The state hash of `world` after a second of play.
fn hash_after_play(world: &World) -> Value {
    let mut s = Session::new(world.clone());
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 60}));
    run(&mut s, "sim.state", json!({}))["hash"].clone()
}

/// Saves `s`, reads it back and checks the world, its text and its state hash survive.
fn survives_save_and_load(s: &Session) -> Value {
    let world = s.document().clone();
    let text = world.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, &world, "the world reads back the same");
    assert_eq!(back.to_json().unwrap(), text, "the text is stable");
    assert_eq!(hash_after_play(&back), hash_after_play(&world));
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_child_of_one_instance_changes_by_command_and_the_file_keeps_only_the_difference() {
    let (mut s, a, b) = street();
    let (id_a, id_b) = (a["id"].as_u64().unwrap(), b["id"].as_u64().unwrap());
    let [door_a, yard_a, step_a] = children(&a);
    let [door_b, yard_b, step_b] = children(&b);
    let b_before = [look(&mut s, door_b), look(&mut s, step_b)];
    let spawned = s.document().to_json().unwrap();

    // A component of one child: the door of `a` says something else.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": door_a, "component": {"type": "interactable", "prompt": "Kick"}}),
    );
    // The place of one child: the step of `a` stands one metre further to the right.
    run(
        &mut s,
        "entity.set",
        json!({"id": step_a, "position": [12, 0, 14.75]}),
    );
    // A removed child: the yard of `b`.
    run(&mut s, "entity.remove", json!({"id": yard_b}));

    // In `a` the door and the step changed; the yard did not.
    let got = run(&mut s, "entity.get", json!({"id": door_a}));
    assert_eq!(got["prefab_child"], 0);
    assert_eq!(got["parent"], id_a);
    close(&got["position"], [10.0, 0.0, 14.5]);
    assert_eq!(got["components"][0]["prompt"], "Kick");
    let got = run(&mut s, "entity.get", json!({"id": step_a}));
    assert_eq!(got["prefab_child"], 2);
    close(&got["position"], [12.0, 0.0, 14.75]);
    assert_eq!(got["components"][0]["color"], json!([0.5, 0.5, 0.5]));
    close(
        &run(&mut s, "entity.get", json!({"id": yard_a}))["position"],
        [10.0, 0.0, 18.0],
    );

    // `b` lost its yard and kept its other children as the prefab places them.
    gone(&mut s, yard_b);
    assert_eq!([look(&mut s, door_b), look(&mut s, step_b)], b_before);

    // The prefab is as it was.
    let list = run(&mut s, "prefab.list", json!({}));
    let house = list["prefabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "house")
        .unwrap();
    assert_eq!(house["children"][0]["components"][0]["prompt"], "Open");
    assert_eq!(house["children"][0]["offset"], json!([0.0, 0.0, 4.5]));

    // The file keeps the two differences on `a` and the one `b` lacks; no child is an
    // entity of its own in it.
    let file = survives_save_and_load(&s);
    for id in [door_a, yard_a, step_a, door_b, step_b] {
        assert!(entry(&file, id).is_none(), "child {id} is written in full");
    }
    let fa = entry(&file, id_a).unwrap();
    assert!(fa.get("children").is_none(), "{fa}");
    let edits = fa["child_edits"].as_array().unwrap();
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert_eq!(keys(&edits[0]), key_set(&["index", "overrides"]));
    assert_eq!(edits[0]["index"], 0);
    assert_eq!(edits[0]["overrides"][0]["type"], "interactable");
    assert_eq!(edits[0]["overrides"][0]["prompt"], "Kick");
    assert_eq!(keys(&edits[1]), key_set(&["index", "position"]));
    assert_eq!(edits[1]["index"], 2);
    close(&edits[1]["position"], [12.0, 0.0, 14.75]);
    let fb = entry(&file, id_b).unwrap();
    assert_eq!(fb["children"], json!([door_b, null, step_b]));
    assert!(fb.get("child_edits").is_none(), "{fb}");

    // Each command is one undo step.
    let mut c = s.clone();
    c.undo().unwrap();
    c.undo().unwrap();
    c.undo().unwrap();
    assert_eq!(c.document().to_json().unwrap(), spawned);

    // A turn of the house carries the step's own place along as an offset: it stands one
    // metre further to the right of where the prefab puts it, turned with the house. The
    // door goes where the prefab puts it: it was not moved.
    run(
        &mut s,
        "entity.set",
        json!({"id": id_a, "rotation_y_deg": 90}),
    );
    let got = run(&mut s, "entity.get", json!({"id": step_a}));
    close(&got["position"], [14.75, 0.0, 8.0]);
    assert!((got["rotation_y_deg"].as_f64().unwrap() - 90.0).abs() < 1e-9);
    let got = run(&mut s, "entity.get", json!({"id": door_a}));
    close(&got["position"], [14.5, 0.0, 10.0]);
    assert_eq!(got["components"][0]["prompt"], "Kick");
    let file = survives_save_and_load(&s);
    let edits = entry(&file, id_a).unwrap()["child_edits"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert_eq!(keys(&edits[0]), key_set(&["index", "overrides"]));
    assert_eq!(keys(&edits[1]), key_set(&["index", "position"]));
    close(&edits[1]["position"], [14.75, 0.0, 8.0]);
    assert!(entry(&file, id_b).unwrap().get("child_edits").is_none());
}

#[test]
fn a_change_of_the_prefab_keeps_each_instances_child_edits_and_its_removed_children() {
    let (mut s, a, b) = street();
    let [door_a, _yard_a, step_a] = children(&a);
    let [door_b, yard_b, step_b] = children(&b);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": door_a, "component": {"type": "interactable", "prompt": "Kick"}}),
    );
    run(
        &mut s,
        "entity.set",
        json!({"id": step_a, "position": [12, 0, 14.75]}),
    );
    run(&mut s, "entity.remove", json!({"id": yard_b}));

    // The prefab moves its door half a metre and says something else, and paints its step;
    // the yard stays.
    let answer = run(
        &mut s,
        "prefab.set",
        json!({"id": "house", "children": [
            {"name": "Door", "offset": [0.5, 0, 4.5],
             "components": [{"type": "interactable", "prompt": "Pull"}]},
            {"name": "Yard", "offset": [0, 0, 8], "rotation_y_deg": 90,
             "components": [{"type": "zone", "shape": "box", "size": [6, 4]}]},
            {"name": "Step", "offset": [1, 0, 4.75],
             "components": [{"type": "shape", "kind": "box", "size": [2, 0.2, 1],
                             "color": [0.25, 0.5, 0.75]}]}
        ]}),
    );
    let ids = answer["instances"].as_array().unwrap();
    assert_eq!(ids.len(), 2, "{answer}");
    assert!(ids.contains(&json!(a["id"])) && ids.contains(&json!(b["id"])));

    // `a`'s door keeps what was edited in it, its prompt, and takes the rest from the new
    // prefab child: it stands half a metre further.
    let got = run(&mut s, "entity.get", json!({"id": door_a}));
    assert_eq!(got["prefab_child"], 0);
    assert_eq!(got["components"][0]["prompt"], "Kick");
    close(&got["position"], [10.5, 0.0, 14.5]);
    // `a`'s step keeps the place it was given and takes the colour.
    let got = run(&mut s, "entity.get", json!({"id": step_a}));
    assert_eq!(got["prefab_child"], 2);
    close(&got["position"], [12.0, 0.0, 14.75]);
    assert_eq!(got["components"][0]["color"], json!([0.25, 0.5, 0.75]));

    // `b` follows the prefab: its door is where a fresh instance of the prefab puts it.
    let got = run(&mut s, "entity.get", json!({"id": door_b}));
    assert_eq!(got["prefab_child"], 0);
    assert_eq!(got["components"][0]["prompt"], "Pull");
    let c = run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "house", "position": [-6, 0, 9], "rotation_y_deg": 33}),
    );
    let [door_c, _yard_c, _step_c] = children(&c);
    let fresh = look(&mut s, door_c);
    let followed = look(&mut s, door_b);
    assert_eq!(followed["position"], fresh["position"]);
    assert_eq!(followed["rotation_y_deg"], fresh["rotation_y_deg"]);
    assert_eq!(followed["components"], fresh["components"]);

    // `b`'s yard stays removed.
    gone(&mut s, yard_b);
    let got = run(&mut s, "entity.get", json!({"id": b["id"]}));
    assert_eq!(got["children"], json!([door_b, step_b]));

    // The file keeps the differences of before, and the world reads back the same.
    run(&mut s, "entity.remove", json!({"id": c["id"]}));
    let file = survives_save_and_load(&s);
    let edits = entry(&file, a["id"].as_u64().unwrap()).unwrap()["child_edits"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert_eq!(edits[0]["index"], 0);
    assert_eq!(edits[0]["overrides"][0]["prompt"], "Kick");
    assert_eq!(keys(&edits[0]), key_set(&["index", "overrides"]));
    assert_eq!(edits[1]["index"], 2);
    close(&edits[1]["position"], [12.0, 0.0, 14.75]);
    assert_eq!(keys(&edits[1]), key_set(&["index", "position"]));
    let fb = entry(&file, b["id"].as_u64().unwrap()).unwrap();
    assert_eq!(fb["children"][1], Value::Null, "{fb}");
    assert!(fb.get("child_edits").is_none(), "{fb}");
}

#[test]
fn a_child_the_prefab_no_longer_has_is_no_error_and_keeps_its_edit_as_an_entity_of_its_own() {
    let (mut s, a, b) = street();
    let [door_a, ..] = children(&a);
    let [door_b, ..] = children(&b);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": door_a, "component": {"type": "interactable", "prompt": "Kick"}}),
    );

    // The prefab loses its door.
    let answer = run(
        &mut s,
        "prefab.set",
        json!({"id": "house", "children": [
            {"name": "Yard", "offset": [0, 0, 8], "rotation_y_deg": 90,
             "components": [{"type": "zone", "shape": "box", "size": [6, 4]}]},
            {"name": "Step", "offset": [1, 0, 4.75],
             "components": [{"type": "shape", "kind": "box", "size": [2, 0.2, 1],
                             "color": [0.5, 0.5, 0.5]}]}
        ]}),
    );
    assert_eq!(answer["instances"].as_array().unwrap().len(), 2);

    // `a`'s door was edited: it stays where it was, as an entity of its own under the
    // house, and is no longer a child of the prefab.
    let got = run(&mut s, "entity.get", json!({"id": door_a}));
    assert_eq!(got["prefab_child"], Value::Null);
    assert_eq!(got["parent"], a["id"]);
    assert_eq!(got["name"], "Door");
    assert_eq!(got["components"][0]["prompt"], "Kick");
    close(&got["position"], [10.0, 0.0, 14.5]);
    // `b`'s door was not edited: it went with the prefab.
    gone(&mut s, door_b);

    // The file writes the kept door in full, with its parent.
    let file = survives_save_and_load(&s);
    let kept = entry(&file, door_a).unwrap();
    assert_eq!(kept["parent"], a["id"]);
    assert_eq!(kept["components"][0]["prompt"], "Kick");
    assert!(entry(&file, door_b).is_none());
    // Each instance names its children by prefab child of the new prefab, two long.
    let [_, yard_a, step_a] = children(&a);
    let [_, yard_b, step_b] = children(&b);
    let fa = entry(&file, a["id"].as_u64().unwrap()).unwrap();
    assert_eq!(fa["children"], json!([yard_a, step_a]), "{fa}");
    assert!(fa.get("child_edits").is_none(), "{fa}");
    let fb = entry(&file, b["id"].as_u64().unwrap()).unwrap();
    assert_eq!(fb["children"], json!([yard_b, step_b]), "{fb}");
    assert!(fb.get("child_edits").is_none(), "{fb}");
}
