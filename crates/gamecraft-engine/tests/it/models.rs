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

/// A model that wears gear says how its worn list comes out (`entity.get`'s `gear`): each
/// item with its layer (the slot's usual one where it sets none), the regions it hides and
/// those a higher layer covers over it, with by which; the union over everything worn; and
/// what is not worn, said. Nothing hidden (rule 4). A model without gear has no `gear`.
#[test]
fn entity_get_says_the_layers_and_regions_of_worn_gear() {
    let mut s = Session::new(World::new("m", 1));
    s.run(
        "entity.add",
        &json!({"name": "Bare", "position": [0, 0, 0],
                "components": [{"type": "model", "asset": "models/crate.glb"}]}),
    )
    .unwrap();
    assert!(
        s.run("entity.get", &json!({"id": "Bare"}))
            .unwrap()
            .get("gear")
            .is_none()
    );
    s.run(
        "entity.add",
        &json!({"name": "Dressed", "position": [0, 0, 0],
        "components": [{"type": "character"}, {"type": "model", "asset": "characters/body.glb",
        "wears": [
            {"id": "shirt", "slot": "uniform_top", "mesh": "gear/shirt.glb",
             "hides": ["body_torso", "body_upperarm_l", "body_upperarm_r"]},
            {"id": "vest", "slot": "armour", "mesh": "gear/vest.glb", "hides": ["body_torso"]},
            {"id": "twin", "slot": "armour", "mesh": "gear/vest2.glb"},
            {"id": "pouches", "mesh": "gear/pouches.glb", "layer": 50, "hides": ["body_upperarm_l"]}
        ]}]}),
    )
    .unwrap();
    let got = s.run("entity.get", &json!({"id": "Dressed"})).unwrap();
    let gear = &got["gear"];
    println!("{gear}");
    let item = |id: &str| {
        gear["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert_eq!(item("shirt")["layer"], 20, "a shirt takes its slot's layer");
    assert_eq!(item("vest")["layer"], 40);
    assert_eq!(item("pouches")["layer"], 50, "its own, set");
    assert_eq!(item("shirt")["mesh"], "gear/shirt.glb");
    assert_eq!(item("shirt")["mount"], "skeleton");
    assert_eq!(
        item("shirt")["hides"],
        json!(["body_torso", "body_upperarm_l", "body_upperarm_r"])
    );
    // The vest covers the shirt's torso, the pouches its left upper arm: those go.
    assert_eq!(
        item("shirt")["hidden"],
        json!(["body_torso", "body_upperarm_l"])
    );
    assert_eq!(item("shirt")["hidden_by"], json!(["vest", "pouches"]));
    assert_eq!(
        item("vest")["hidden"],
        json!(["body_upperarm_l"]),
        "the pouches are over the vest too"
    );
    assert_eq!(item("vest")["hidden_by"], json!(["pouches"]));
    assert_eq!(
        item("pouches")["hidden"],
        json!([]),
        "nothing over the pouches"
    );
    assert_eq!(item("pouches")["hidden_by"], json!([]));
    assert!(item("twin").is_null(), "the second of a slot is not worn");
    assert_eq!(
        gear["hides"],
        json!(["body_torso", "body_upperarm_l", "body_upperarm_r"]),
        "the union over everything worn: what the body is not drawn in"
    );
    assert_eq!(gear["problems"].as_array().unwrap().len(), 1, "{gear}");
    assert!(
        gear["problems"][0]
            .as_str()
            .unwrap()
            .contains("`twin` is not worn"),
        "{gear}"
    );
    // The lowest layer first.
    let order: Vec<&str> = gear["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["shirt", "vest", "pouches"]);
    // Nothing of it is in the document beyond the list as given.
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains("body_upperarm_l") && !text.contains("hidden_by"),
        "{text}"
    );
}

/// A region that is no region is refused where the list is set, naming the field, the name
/// and the nearest region; the session does not change.
#[test]
fn an_unknown_region_is_refused_with_the_nearest_one() {
    let mut s = Session::new(World::new("m", 1));
    let wears = |region: &str| json!([{"id": "coat", "slot": "uniform_top", "mesh": "gear/coat.glb", "hides": [region]}]);
    let add = |region: &str| {
        json!({"name": "Dressed", "position": [0, 0, 0],
               "components": [{"type": "character"},
                              {"type": "model", "asset": "characters/body.glb", "wears": wears(region)}]})
    };
    common::refuse(
        &mut s,
        "entity.add",
        add("body_torsoo"),
        &[
            "model.wears[0].hides[0]",
            "body_torsoo",
            "the nearest is `body_torso`",
            "body_shin_l",
        ],
    );
    common::refuse(
        &mut s,
        "entity.add",
        add("upperarm_l"),
        &[
            "model.wears[0].hides[0]",
            "the nearest is `body_upperarm_l`",
        ],
    );
    common::refuse(
        &mut s,
        "entity.add",
        add("zzzzzzzzzzzz"),
        &["model.wears[0].hides[0]", "it must be a body region"],
    );
    s.run("entity.add", &add("body_torso")).unwrap();
    let got = s.run("entity.get", &json!({"id": "Dressed"})).unwrap();
    assert_eq!(got["gear"]["items"][0]["hidden"], json!([]), "{got}");
}
