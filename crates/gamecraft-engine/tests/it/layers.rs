//! The `layer` of an entity through the commands: `entity.add`, `entity.set`, `prefab.spawn`,
//! `entity.scatter`, shown by `entity.get` and `world.inspect`.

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
use gamecraft_engine::{EXAMPLE_SPECIES, Session};
use gamecraft_world::{Entity, EntityId, World};
use serde_json::{Value, json};

/// A scatter of `count` oaks named `Oak 1`, `Oak 2`, ..., in a circle, with `layer` in its
/// parameters when given.
fn scatter(s: &mut Session, count: u64, layer: Option<Value>) -> Value {
    let mut params = json!({
        "count": count,
        "name": "Oak",
        "seed": 3,
        "center": [0, 0],
        "radius_m": 60,
        "components": [{"type": "plant", "species": EXAMPLE_SPECIES}]
    });
    if let Some(layer) = layer {
        params["layer"] = layer;
    }
    s.run("entity.scatter", &params).unwrap()
}

/// What a refusal says after `bad parameters: `, without the entity it names (`entity 4: `).
fn sentence(error: &str) -> &str {
    let (_, rest) = error.split_once("bad parameters: ").unwrap();
    match rest.strip_prefix("entity ") {
        Some(tail) => tail.split_once(": ").unwrap().1,
        None => rest,
    }
}

/// The entities of `world` from `first_id` to `last_id` of a scatter's answer, in id order.
fn copies<'a>(world: &'a World, answer: &Value) -> Vec<&'a Entity> {
    let (first, last) = (
        answer["first_id"].as_u64().unwrap(),
        answer["last_id"].as_u64().unwrap(),
    );
    world
        .entities()
        .filter(|e| (first..=last).contains(&e.id.0))
        .collect()
}

#[test]
fn entity_add_keeps_the_layer_and_get_and_inspect_show_it() {
    let mut s = example();
    let r = s
        .run(
            "entity.add",
            &json!({"name": "Hut", "position": [0, 0, 0], "layer": "village"}),
        )
        .unwrap();
    let id = r["id"].as_u64().unwrap();
    assert_eq!(
        s.document().entity(EntityId(id)).unwrap().layer.as_deref(),
        Some("village")
    );
    let got = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(got["layer"], json!("village"));
    let plain = s.run("entity.get", &json!({"id": 1})).unwrap();
    assert_eq!(plain["layer"], Value::Null, "the default layer is null");
    let inspect = s.run("world.inspect", &json!({})).unwrap();
    let listed = inspect["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == json!(id))
        .unwrap()
        .clone();
    assert_eq!(listed["layer"], json!("village"));
}

#[test]
fn entity_set_moves_an_entity_and_its_children_to_a_layer_and_back() {
    let mut s = example();
    s.run(
        "prefab.add",
        &json!({"id": "hut", "children": [{"name": "Door", "offset": [0, 0, -1]}]}),
    )
    .unwrap();
    let spawned = s
        .run(
            "prefab.spawn",
            &json!({"prefab": "hut", "position": [1, 0, 1], "layer": "village"}),
        )
        .unwrap();
    let root = spawned["id"].as_u64().unwrap();
    let child = spawned["children"][0].as_u64().unwrap();
    let layer_of = |s: &gamecraft_engine::Session, id: u64| {
        s.document().entity(EntityId(id)).unwrap().layer.clone()
    };
    assert_eq!(layer_of(&s, root).as_deref(), Some("village"));
    assert_eq!(layer_of(&s, child).as_deref(), Some("village"));
    s.run("entity.set", &json!({"id": root, "layer": "farm"}))
        .unwrap();
    assert_eq!(layer_of(&s, root).as_deref(), Some("farm"));
    assert_eq!(layer_of(&s, child).as_deref(), Some("farm"));
    s.run("entity.set", &json!({"id": root, "layer": ""}))
        .unwrap();
    assert_eq!(
        layer_of(&s, root),
        None,
        "an empty layer is the default one"
    );
    assert_eq!(layer_of(&s, child), None);
    s.undo().unwrap();
    assert_eq!(layer_of(&s, root).as_deref(), Some("farm"));
}

#[test]
fn a_layer_that_is_not_a_plain_name_is_refused_naming_the_parameter() {
    let mut s = example();
    refuse(
        &mut s,
        "entity.add",
        json!({"position": [0, 0, 0], "layer": "../outside"}),
        &["layer", "plain file name"],
    );
    refuse(
        &mut s,
        "entity.set",
        json!({"id": 1, "layer": "a/b"}),
        &["layer", "plain file name"],
    );
    s.run("prefab.add", &json!({"id": "hut"})).unwrap();
    refuse(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "hut", "position": [0, 0, 0], "layer": "x.json"}),
        &["layer", "plain file name"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"position": [0, 0, 0], "layer": 3}),
        &["layer"],
    );
}

#[test]
fn entity_scatter_puts_every_copy_on_the_layer() {
    let mut s = example();
    let r = scatter(&mut s, 30, Some(json!("forest")));
    assert_eq!(r["placed"], json!(30), "{r}");
    let (first, last) = (
        r["first_id"].as_u64().unwrap(),
        r["last_id"].as_u64().unwrap(),
    );
    let placed = copies(s.document(), &r);
    assert_eq!(placed.len(), 30);
    for e in &placed {
        assert_eq!(e.layer.as_deref(), Some("forest"), "{}", e.id);
    }
    // The entities that were there keep the default layer.
    assert!(
        s.document()
            .entities()
            .filter(|e| !(first..=last).contains(&e.id.0))
            .all(|e| e.layer.is_none())
    );
    // Shown with its layer, as an entity of entity.add is.
    let got = s.run("entity.get", &json!({"id": last})).unwrap();
    assert_eq!(got["layer"], json!("forest"));
    let inspect = s.run("world.inspect", &json!({"limit": 1000})).unwrap();
    let on_forest: Vec<u64> = inspect["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["layer"] == json!("forest"))
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    assert_eq!(on_forest, (first..=last).collect::<Vec<u64>>());
    // One undo step takes them all off the layer.
    let before = example().document().clone();
    s.undo().unwrap();
    assert_eq!(*s.document(), before);

    // On a running world: the copies of the world being played carry the layer, and the
    // document does not move.
    let mut s = playing();
    let doc = s.document().clone();
    let r = scatter(&mut s, 5, Some(json!("forest")));
    let placed = copies(s.current_world(), &r);
    assert_eq!(placed.len(), 5, "{r}");
    assert!(placed.iter().all(|e| e.layer.as_deref() == Some("forest")));
    assert_eq!(*s.document(), doc);
}

#[test]
fn a_scatter_without_a_layer_stays_on_the_default_layer_and_keeps_its_file() {
    // Without `layer`, with it null and with it empty: the same answer and the same document,
    // and no copy names a layer, so the files and hashes of existing worlds do not move.
    let mut plain = example();
    let mut null = example();
    let mut empty = example();
    let r = scatter(&mut plain, 40, None);
    assert_eq!(r["placed"], json!(40), "{r}");
    assert_eq!(scatter(&mut null, 40, Some(json!(null))), r);
    assert_eq!(scatter(&mut empty, 40, Some(json!(""))), r);
    assert_eq!(null.document(), plain.document());
    assert_eq!(empty.document(), plain.document());
    assert!(plain.document().entities().all(|e| e.layer.is_none()));
    let text = plain.document().to_json().unwrap();
    assert_eq!(null.document().to_json().unwrap(), text);
    assert_eq!(empty.document().to_json().unwrap(), text);
}

#[test]
fn a_scatter_on_a_layer_that_is_not_a_plain_name_is_refused_and_places_nothing() {
    let mut s = example();
    let template = json!([{"type": "plant", "species": EXAMPLE_SPECIES}]);
    for layer in [
        json!("a/b"),
        json!("../outside"),
        json!("x.json"),
        json!("my layer"),
    ] {
        let e = refuse(
            &mut s,
            "entity.scatter",
            json!({"count": 30, "center": [0, 0], "radius_m": 60, "layer": layer, "components": template}),
            &["layer is ", "plain file name"],
        )
        .to_string();
        assert!(
            e.contains(&format!("bad parameters: layer is {layer};")),
            "{e}"
        );
        // The sentence entity.add gives for that layer, the command and its entity apart.
        let add = s
            .run(
                "entity.add",
                &json!({"position": [0, 0, 0], "layer": layer}),
            )
            .unwrap_err()
            .to_string();
        assert_ne!(sentence(&add), add.as_str(), "entity.add names its entity");
        assert_eq!(sentence(&e), sentence(&add), "{layer}");
    }
    // Not a string.
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "layer": 3, "components": template}),
        &["`layer`", "string"],
    );
    // Refused before anything is placed, where no copy would have stood anyway.
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 30, "center": [1000, 1000], "radius_m": 10, "layer": "a/b", "components": template}),
        &["layer is \"a/b\"", "plain file name"],
    );
}

#[test]
fn a_scattered_layer_survives_save_and_reload() {
    let mut s = example();
    let r = scatter(&mut s, 30, Some(json!("forest")));
    let text = s.document().to_json().unwrap();
    // Written as entity.add writes a layer: on the copies, on nothing else.
    assert_eq!(text.matches("\"layer\": \"forest\"").count(), 30, "{text}");
    let reloaded = World::from_json(&text).unwrap();
    assert_eq!(&reloaded, s.document());
    let layers: Vec<Option<&str>> = copies(&reloaded, &r)
        .iter()
        .map(|e| e.layer.as_deref())
        .collect();
    assert_eq!(layers, vec![Some("forest"); 30]);
    assert_eq!(reloaded.to_json().unwrap(), text, "a stable order");
    // Back in a session, a copy answers with its layer, by id and by name.
    let mut again = Session::new(reloaded);
    for id in [json!(r["last_id"].as_u64().unwrap()), json!("oak 3")] {
        let got = again.run("entity.get", &json!({"id": id})).unwrap();
        assert_eq!(got["layer"], json!("forest"), "{got}");
    }
}
