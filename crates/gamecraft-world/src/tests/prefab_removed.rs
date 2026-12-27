//! An instance may lack a component of its prefab (`docs/design/journal.md`, *Prefabs*): the
//! removal is written as `removed_components` on the instance and read back, a prefab changed
//! afterwards does not bring the component back, an instance inside an instance keeps its
//! removal, a component others need is refused as for any entity, and the file refuses what it
//! cannot hold.

use crate::{
    Body, Component, EntityId, Health, Prefab, PrefabChild, Shape, ShapeKind, Spawn, Tags, World,
};
use serde_json::{Value, json};

fn boxed(size: [f64; 3]) -> Component {
    Component::Shape(Shape {
        visible: true,
        kind: ShapeKind::Box,
        size,
        color: [0.58, 0.54, 0.48],
        solid: true,
        ..crate::Shape::default()
    })
}

/// A creature of a shape, a health and a tag: an entity that can lose any of the three.
pub(crate) fn creature() -> Prefab {
    Prefab {
        id: "creature".into(),
        name: "Creature".into(),
        components: vec![
            boxed([1.0, 1.0, 1.0]),
            Component::Health(Health::default()),
            Component::Tags(Tags {
                tags: vec!["creature".into()],
            }),
        ],
        children: vec![],
    }
}

/// A world with the creature prefab and `n` instances of it.
fn creatures(n: usize) -> World {
    let mut w = World::new("creatures", 3);
    w.put_prefab(creature()).unwrap();
    for i in 0..n {
        w.spawn_prefab(
            "creature",
            Spawn {
                position: [i as f64 * 3.0, 0.0, 0.0],
                ..Spawn::default()
            },
        )
        .unwrap();
    }
    w
}

/// Reads `w` back from its text, checks the world and the text are the same, returns the
/// text as JSON.
fn round_trip(w: &World) -> Value {
    let text = w.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, w, "the world reads back the same");
    assert_eq!(back.to_json().unwrap(), text, "the text is stable");
    serde_json::from_str(&text).unwrap()
}

fn entry(file: &Value, id: EntityId) -> Option<&Value> {
    file["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"].as_u64() == Some(id.0))
}

/// Takes `kind` off the entity `id` of `w`, as `entity.remove_component` does.
fn remove(w: &mut World, id: EntityId, kind: &str) {
    w.entity_mut(id).unwrap().remove_component(kind).unwrap();
}

fn kinds(w: &World, id: EntityId) -> Vec<&str> {
    w.entity(id)
        .unwrap()
        .components
        .iter()
        .map(Component::kind)
        .collect()
}

#[test]
fn an_instance_that_lost_a_component_writes_it_as_removed_and_reads_back() {
    let mut w = creatures(2);
    // The first instance loses its health; the second stays whole.
    remove(&mut w, EntityId(1), "health");
    w.validate().unwrap();
    assert_eq!(kinds(&w, EntityId(1)), ["shape", "tags"]);
    let file = round_trip(&w);
    let first = entry(&file, EntityId(1)).unwrap();
    assert_eq!(first["removed_components"], json!(["health"]), "{first}");
    assert!(first.get("overrides").is_none(), "{first}");
    let second = entry(&file, EntityId(2)).unwrap();
    assert!(second.get("removed_components").is_none(), "{second}");
    let back = World::from_json(&w.to_json().unwrap()).unwrap();
    assert_eq!(kinds(&back, EntityId(1)), ["shape", "tags"]);
    assert_eq!(kinds(&back, EntityId(2)), ["shape", "health", "tags"]);
    // The world says what the instance lacks, as it says its overrides.
    assert_eq!(
        w.removed_components_of(EntityId(1)),
        vec!["health".to_owned()]
    );
    assert!(w.removed_components_of(EntityId(2)).is_empty());
    // Putting the component back as the prefab gives it makes the instance whole again:
    // nothing is removed then, and the text is the one a whole instance always had (the
    // component sits at the end of the entity's list in memory, where `set_component` put
    // it; the file writes an instance by its differences, so nothing of that order shows).
    let whole = w
        .prefab("creature")
        .unwrap()
        .component("health")
        .unwrap()
        .clone();
    w.entity_mut(EntityId(1)).unwrap().set_component(whole);
    w.validate().unwrap();
    assert!(w.removed_components_of(EntityId(1)).is_empty());
    assert!(w.overrides_of(EntityId(1)).is_empty());
    let text = w.to_json().unwrap();
    let whole_text = creatures(2).to_json().unwrap();
    assert_eq!(
        text, whole_text,
        "a whole instance writes the text it always did"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(kinds(&back, EntityId(1)), ["shape", "health", "tags"]);
}

#[test]
fn a_world_whose_instances_are_whole_writes_the_text_it_did() {
    let w = creatures(2);
    let text = w.to_json().unwrap();
    assert!(!text.contains("removed_components"), "{text}");
    // Overrides as before.
    let mut w = creatures(1);
    w.entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Tags(Tags {
            tags: vec!["tame".into()],
        }));
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"overrides\"") && !text.contains("removed_components"),
        "{text}"
    );
}

#[test]
fn a_prefab_changed_afterwards_does_not_bring_the_component_back() {
    let mut w = creatures(2);
    remove(&mut w, EntityId(1), "health");
    // The prefab gains a tag and its health doubles.
    let mut changed = creature();
    if let Some(Component::Health(health)) =
        changed.components.iter_mut().find(|c| c.kind() == "health")
    {
        health.max *= 2.0;
        health.current *= 2.0;
    }
    if let Some(Component::Tags(tags)) = changed.components.iter_mut().find(|c| c.kind() == "tags")
    {
        tags.tags.push("wild".into());
    }
    w.put_prefab(changed).unwrap();
    w.validate().unwrap();
    assert_eq!(kinds(&w, EntityId(1)), ["shape", "tags"]);
    assert_eq!(kinds(&w, EntityId(2)), ["shape", "health", "tags"]);
    // What the prefab says now is what the whole instance has, and the one that lost its
    // health took the new tag all the same.
    let tag_of = |id: EntityId| match w
        .entity(id)
        .unwrap()
        .components
        .iter()
        .find(|c| c.kind() == "tags")
    {
        Some(Component::Tags(tags)) => tags.tags.clone(),
        _ => panic!("tags"),
    };
    assert_eq!(tag_of(EntityId(1)), ["creature", "wild"]);
    assert_eq!(tag_of(EntityId(2)), ["creature", "wild"]);
    let file = round_trip(&w);
    assert_eq!(
        entry(&file, EntityId(1)).unwrap()["removed_components"],
        json!(["health"])
    );
    // A prefab that drops the type the instance lost: nothing to remove any more, and the
    // instance is as the prefab.
    let mut bare = creature();
    bare.components.retain(|c| c.kind() != "health");
    w.put_prefab(bare).unwrap();
    assert_eq!(kinds(&w, EntityId(1)), ["shape", "tags"]);
    assert!(w.removed_components_of(EntityId(1)).is_empty());
    let file = round_trip(&w);
    assert!(
        entry(&file, EntityId(1))
            .unwrap()
            .get("removed_components")
            .is_none()
    );
}

#[test]
fn an_instance_inside_an_instance_keeps_its_removal() {
    // A crate (shape and health) placed inside a store with a wall of its own.
    let crate_prefab = Prefab {
        id: "crate".into(),
        name: "Crate".into(),
        components: vec![boxed([0.8, 0.8, 0.8]), Component::Health(Health::default())],
        children: vec![],
    };
    let store = Prefab {
        id: "store".into(),
        name: "Store".into(),
        components: vec![],
        children: vec![
            PrefabChild {
                name: "wall".into(),
                offset: [2.0, 0.0, 0.0],
                rotation_y_deg: 0.0,
                prefab: None,
                components: vec![boxed([0.2, 2.0, 4.0])],
            },
            PrefabChild {
                name: "crate".into(),
                offset: [0.0, 0.0, 1.0],
                rotation_y_deg: 0.0,
                prefab: Some("crate".into()),
                components: vec![],
            },
        ],
    };
    let mut w = World::new("store", 5);
    w.put_prefab(crate_prefab.clone()).unwrap();
    w.put_prefab(store).unwrap();
    let spawned = w.spawn_prefab("store", Spawn::default()).unwrap();
    let instance = spawned.id;
    let wall = spawned.children[0];
    let nested = spawned.children[1];
    assert_eq!(kinds(&w, wall), ["shape"]);
    assert_eq!(kinds(&w, nested), ["shape", "health"]);
    // The store itself loses nothing (it has no components); the nested crate loses its
    // health, as a child edit with `removed_components`, and keeps it lost.
    remove(&mut w, nested, "health");
    w.validate().unwrap();
    let file = round_trip(&w);
    let edits = entry(&file, instance).unwrap()["child_edits"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0]["index"], json!(1));
    assert_eq!(edits[0]["removed_components"], json!(["health"]));
    // The nested crate's prefab gains a tag: the crate takes it, and keeps no health.
    let mut changed = crate_prefab.clone();
    changed.components.push(Component::Tags(Tags {
        tags: vec!["wood".into()],
    }));
    w.put_prefab(changed).unwrap();
    w.validate().unwrap();
    assert_eq!(kinds(&w, nested), ["shape", "tags"]);
    let file = round_trip(&w);
    let edits = entry(&file, instance).unwrap()["child_edits"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        edits[0]["removed_components"],
        json!(["health"]),
        "{edits:?}"
    );
}

#[test]
fn a_component_others_need_is_refused_as_for_any_entity() {
    // A creature with a body needs its shape: the same refusal as for an entity without a
    // prefab, naming the component and what it needs.
    let mut w = creatures(1);
    w.entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Body(Body::default()));
    w.validate().unwrap();
    w.entity_mut(EntityId(1))
        .unwrap()
        .remove_component("shape")
        .unwrap();
    let said = w
        .validate()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(said.contains("body"), "{said}");
    assert!(said.contains("shape") || said.contains("model"), "{said}");
}

#[test]
fn the_file_refuses_what_it_cannot_hold() {
    let w = creatures(1);
    let text = w.to_json().unwrap();
    let mut file: Value = serde_json::from_str(&text).unwrap();
    // Changes the instance's entry of the file as `edit` says.
    let edit = |file: &mut Value, edit: &dyn Fn(&mut Value)| {
        let entity = file["entities"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|e| e["id"] == json!(1))
            .unwrap();
        edit(entity);
    };
    // The refusal of the file as it stands, as a sentence.
    let refused = |file: &Value| {
        World::from_json(&file.to_string())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    };
    // A type the prefab has not is nothing to take off (a later pack may replace the
    // prefab without it): the world loads, and the next save leaves it out.
    edit(&mut file, &|e| e["removed_components"] = json!(["glow"]));
    let loaded = World::from_json(&file.to_string()).unwrap();
    assert_eq!(kinds(&loaded, EntityId(1)), ["shape", "health", "tags"]);
    assert!(loaded.removed_components_of(EntityId(1)).is_empty());
    let again = loaded.to_json().unwrap();
    assert!(!again.contains("removed_components"), "{again}");
    edit(&mut file, &|e| e["removed_components"] = json!(["tags"]));
    // Not a component type.
    edit(&mut file, &|e| e["removed_components"] = json!(["wings"]));
    let said = refused(&file);
    assert!(
        said.contains("removed_components")
            && said.contains("\"wings\"")
            && said.contains("component type"),
        "{said}"
    );
    // Both overridden and removed.
    edit(&mut file, &|e| {
        e["removed_components"] = json!(["tags"]);
        e["overrides"] = json!([{"type": "tags", "tags": ["tame"]}]);
    });
    let said = refused(&file);
    assert!(
        said.contains("removed_components")
            && said.contains("\"tags\"")
            && said.contains("overrides"),
        "{said}"
    );
    // Twice.
    edit(&mut file, &|e| {
        e["overrides"] = Value::Null;
        e["removed_components"] = json!(["tags", "tags"]);
    });
    let said = refused(&file);
    assert!(
        said.contains("removed_components") && said.contains("twice"),
        "{said}"
    );
    // Without a prefab, as `overrides` is.
    edit(&mut file, &|e| {
        e["removed_components"] = json!(["tags"]);
        e["prefab"] = Value::Null;
        e["components"] = json!([{"type": "shape", "kind": "box", "size": [1.0, 1.0, 1.0]}]);
    });
    let said = refused(&file);
    assert!(
        said.contains("removed_components") && said.contains("prefab"),
        "{said}"
    );
    // The right one reads.
    edit(&mut file, &|e| {
        e["prefab"] = json!("creature");
        e["components"] = Value::Null;
    });
    let back = World::from_json(&file.to_string()).unwrap();
    assert_eq!(kinds(&back, EntityId(1)), ["shape", "health"]);
}

#[test]
fn a_type_the_prefab_has_not_is_nothing_to_take_off_whichever_pack_says_so() {
    // The base pack places a crate that lost its health; a later pack replaces the prefab
    // without a health (or somebody edited the prefabs). The world still loads, the
    // instance is as the prefab, and a save drops the stale key. When a still later pack
    // brings the health back, the instance is whole again, as a new placement would be.
    let mut w = creatures(1);
    remove(&mut w, EntityId(1), "health");
    let text = w.to_json().unwrap();
    let mut file: Value = serde_json::from_str(&text).unwrap();
    let prefab = file["prefabs"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["id"] == json!("creature"))
        .unwrap();
    prefab["components"]
        .as_array_mut()
        .unwrap()
        .retain(|c| c["type"] != json!("health"));
    let loaded = World::from_json(&file.to_string()).unwrap();
    assert_eq!(kinds(&loaded, EntityId(1)), ["shape", "tags"]);
    assert!(loaded.removed_components_of(EntityId(1)).is_empty());
    let saved = loaded.to_json().unwrap();
    assert!(!saved.contains("removed_components"), "{saved}");
    let back = World::from_json(&saved).unwrap();
    assert_eq!(&back, &loaded, "the world reads back the same");
    // The health returns to the prefab by hand: the instance is whole, as `prefab.set`
    // would make it, since nothing says it should stay lost.
    let mut file: Value = serde_json::from_str(&saved).unwrap();
    let prefab = file["prefabs"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["id"] == json!("creature"))
        .unwrap();
    let components = prefab["components"].as_array_mut().unwrap();
    components.insert(1, json!({"type": "health", "max": 100, "current": 100}));
    let back = World::from_json(&file.to_string()).unwrap();
    assert_eq!(kinds(&back, EntityId(1)), ["shape", "health", "tags"]);
}

/// `collapse` is a block of the `character` component (where a body falls from when it goes
/// down), not a component type: a prefab cannot take it off an instance. The file refuses the
/// word by name, as any word that is no component type, and on the entity there is no
/// component of that kind to take. `health` it takes, and `character` whole, with its block;
/// what a block is, is the prefab's to say (a later pack may replace it without one).
#[test]
fn a_block_of_a_component_is_no_component_type_to_take_off() {
    let soldier = Prefab {
        id: "soldier".into(),
        name: "Soldier".into(),
        components: vec![
            Component::Character(crate::Character::falling()),
            Component::Health(Health::default()),
        ],
        children: vec![],
    };
    let mut w = World::new("soldiers", 5);
    w.put_prefab(soldier).unwrap();
    let id = w.spawn_prefab("soldier", Spawn::default()).unwrap().id;
    assert!(
        w.entity(id)
            .unwrap()
            .character()
            .unwrap()
            .collapse
            .is_some(),
        "the instance has the block"
    );
    // The file, with the word in the key of the instance.
    let mut file: Value = serde_json::from_str(&w.to_json().unwrap()).unwrap();
    let entity = file["entities"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["id"] == json!(id.0))
        .unwrap();
    entity["removed_components"] = json!(["collapse"]);
    let said = World::from_json(&file.to_string())
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        said.contains("removed_components")
            && said.contains("\"collapse\"")
            && said.contains("component type"),
        "{said}"
    );
    // On the entity: no component of that kind, so nothing comes off and the block stays.
    assert!(
        w.entity_mut(id)
            .unwrap()
            .remove_component("collapse")
            .is_none()
    );
    assert!(
        w.entity(id)
            .unwrap()
            .character()
            .unwrap()
            .collapse
            .is_some()
    );
    w.validate().unwrap();
    // `health` it takes, and `character` whole, with its block.
    w.entity_mut(id)
        .unwrap()
        .remove_component("health")
        .unwrap();
    assert!(w.entity(id).unwrap().health().is_none());
    assert_eq!(w.removed_components_of(id), vec!["health".to_owned()]);
    w.entity_mut(id)
        .unwrap()
        .remove_component("character")
        .unwrap();
    assert!(w.entity(id).unwrap().character().is_none());
    w.validate().unwrap();
}
