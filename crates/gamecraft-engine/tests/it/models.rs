//! Models through the session: the component as entity.add takes it, the derived bounds a host
//! hands over, a running world that takes them, and the component list.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use gamecraft_engine::Session;
use gamecraft_world::{ModelBounds, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn bounds() -> BTreeMap<String, ModelBounds> {
    BTreeMap::from([(
        "models/crate.glb".to_string(),
        ModelBounds {
            min: [-0.5, 0.0, -0.5],
            max: [0.5, 1.0, 0.5],
        },
    )])
}

fn session() -> Session {
    let mut s = Session::new(World::new("m", 1));
    s.run(
        "entity.add",
        &json!({"name": "Crate", "position": [0, 0, -3],
                "components": [{"type": "model", "asset": "models/crate.glb", "solid": true}]}),
    )
    .unwrap();
    s
}

#[test]
fn entity_add_takes_a_model_and_a_bad_asset_names_the_field() {
    let mut s = session();
    let got = s.run("entity.get", &json!({"id": "Crate"})).unwrap();
    let text = got.to_string();
    assert!(
        text.contains("models/crate.glb") && text.contains("\"collider\":\"auto\""),
        "{text}"
    );
    let e = s
        .run(
            "entity.add",
            &json!({"position": [0, 0, 0], "components": [{"type": "model", "asset": "/etc/passwd.glb"}]}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("model.asset"), "{e}");
}

#[test]
fn the_host_s_bounds_reach_the_document_its_history_and_the_running_world() {
    let mut s = session();
    s.run(
        "entity.set",
        &json!({"id": "Crate", "position": [0, 0, -4]}),
    )
    .unwrap();
    let revision = s.revision();
    s.set_model_bounds(bounds());
    assert_eq!(
        s.revision(),
        revision,
        "derived data is no change of the document"
    );
    assert!(s.document().model_bounds("models/crate.glb").is_some());
    s.undo().unwrap();
    assert!(s.document().model_bounds("models/crate.glb").is_some());
    s.redo().unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.set_model_bounds(BTreeMap::new());
    assert!(s.current_world().model_bounds("models/crate.glb").is_none());
    s.set_model_bounds(bounds());
    assert!(s.current_world().model_bounds("models/crate.glb").is_some());
}

#[test]
fn the_component_list_documents_the_model() {
    let mut s = session();
    let list = s.run("component.list", &json!({})).unwrap();
    let model = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "model")
        .cloned()
        .unwrap_or(Value::Null);
    assert_eq!(model["example"]["asset"], "models/crate.glb");
}

#[test]
fn a_model_s_emissive_override_is_added_set_and_got_and_written_only_when_given() {
    let mut s = Session::new(World::new("m", 1));
    let plain = s.document().to_json().unwrap();
    assert!(!plain.contains("emissive"), "{plain}");
    // Added with it: got back as given, the rest of the component as ever.
    s.run(
        "entity.add",
        &json!({"name": "Lamp", "position": [0, 0, 0],
                "components": [{"type": "model", "asset": "models/crate.glb",
                                "emissive": {"color": [1.0, 0.5, 0.25], "strength": 40}}]}),
    )
    .unwrap();
    let got = s.run("entity.get", &json!({"id": "Lamp"})).unwrap();
    assert_eq!(
        got["components"][0]["emissive"],
        json!({"color": [1.0, 0.5, 0.25], "strength": 40.0}),
        "{got}"
    );
    assert_eq!(got["components"][0]["asset"], "models/crate.glb");
    // Set to another, then to none.
    s.run(
        "entity.set_component",
        &json!({"id": "Lamp",
                "component": {"type": "model", "asset": "models/crate.glb",
                              "emissive": {"color": [0.25, 0.5, 1.0], "strength": 5}}}),
    )
    .unwrap();
    let got = s.run("entity.get", &json!({"id": "Lamp"})).unwrap();
    assert_eq!(
        got["components"][0]["emissive"],
        json!({"color": [0.25, 0.5, 1.0], "strength": 5.0}),
        "{got}"
    );
    s.run(
        "entity.set_component",
        &json!({"id": "Lamp", "component": {"type": "model", "asset": "models/crate.glb"}}),
    )
    .unwrap();
    let got = s.run("entity.get", &json!({"id": "Lamp"})).unwrap();
    assert!(got["components"][0].get("emissive").is_none(), "{got}");
    // A world that does not use it keeps its text and its hash: nothing of it is written.
    s.run("entity.remove", &json!({"id": "Lamp"})).unwrap();
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("emissive"), "{text}");
    // Wrong values are refused, naming the field, and change nothing.
    s.run(
        "entity.add",
        &json!({"name": "Crate", "position": [0, 0, -3],
                "components": [{"type": "model", "asset": "models/crate.glb"}]}),
    )
    .unwrap();
    common::refuse(
        &mut s,
        "entity.add",
        json!({"position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/crate.glb",
                               "emissive": {"color": [1.0, 0.5, 2.0], "strength": 1}}]}),
        &["model.emissive.color[2]"],
    );
    common::refuse(
        &mut s,
        "entity.set_component",
        json!({"id": "Crate",
               "component": {"type": "model", "asset": "models/crate.glb",
                             "emissive": {"color": [1.0, 0.5, 0.25], "strength": -3}}}),
        &["model.emissive.strength"],
    );
}
