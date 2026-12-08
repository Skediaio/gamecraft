//! The `convex` collider of a model and the asset's default: the JSON forms of the collider,
//! the hulls the host hands over, and what an entity's model collides as.

use crate::hull::decimate;
use crate::{
    Component, ConvexHull, EntityDraft, MAX_COLLIDER_NAME_CHARS, Model, ModelBounds, ModelCollider,
    ModelHull, ModelHulls, ModelPart, Scale, World,
};
use gamecraft_math::Orientation;
use std::collections::BTreeMap;

const ASSET: &str = "models/rock.glb";

/// A wedge 2 m long and 2 m wide, 1 m high at its near edge and flat at its far edge: the
/// empty corner above the far edge is inside the box around it and outside the hull.
fn wedge() -> ConvexHull {
    ConvexHull::build(&[
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
        [0.0, 1.0, 0.0],
        [2.0, 1.0, 0.0],
    ])
    .unwrap()
}

/// The box around the wedge, as the host measures a model.
fn bounds() -> ModelBounds {
    ModelBounds {
        min: [0.0, 0.0, 0.0],
        max: [2.0, 1.0, 2.0],
    }
}

fn rock(collider: ModelCollider) -> Model {
    Model {
        collider,
        ..Model::of(ASSET)
    }
}

fn world_with(m: Model) -> World {
    let mut w = World::new("m", 1);
    w.add_entity(EntityDraft {
        name: "Rock".into(),
        position: [10.0, 2.0, -4.0],
        rotation_y_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
        scale: Scale::ONE,
        components: vec![Component::Model(m)],
        layer: None,
    })
    .unwrap();
    w.set_model_bounds(BTreeMap::from([(ASSET.to_string(), bounds())]));
    w
}

fn hulls() -> BTreeMap<String, ModelHulls> {
    BTreeMap::from([(
        ASSET.to_string(),
        ModelHulls {
            hulls: vec![ModelHull {
                name: "Rock".into(),
                material: Some("stone".into()),
                hull: wedge(),
            }],
            notes: Vec::new(),
        },
    )])
}

/// What the model of the world's entity collides as: each part with its material.
fn parts(w: &World) -> Vec<(ModelPart, Option<String>)> {
    let entity = w.entities().next().unwrap();
    let mut out = Vec::new();
    w.model_parts_placed(entity, &mut |part, material| {
        out.push((part.clone(), material.map(str::to_string)));
    });
    out
}

#[test]
fn the_colliders_read_and_write_in_both_forms() {
    for (text, collider) in [
        ("box", ModelCollider::Box),
        ("mesh", ModelCollider::Mesh),
        ("none", ModelCollider::None),
        ("auto", ModelCollider::Auto),
        ("convex", ModelCollider::Convex { from: None }),
    ] {
        let c: Component = serde_json::from_str(&format!(
            r#"{{"type": "model", "asset": "models/rock.glb", "collider": "{text}"}}"#
        ))
        .unwrap();
        let Component::Model(m) = &c else { panic!() };
        assert_eq!(m.collider, collider, "{text}");
        assert_eq!(m.collider.name(), text);
        assert!(serde_json::to_string(&c).unwrap().contains(&format!("\"collider\":\"{text}\"")));
    }
    let c: Component = serde_json::from_str(
        r#"{"type": "model", "asset": "models/rock.glb", "collider": {"shape": "convex", "from": "rock_LOD0"}}"#,
    )
    .unwrap();
    let Component::Model(m) = &c else { panic!() };
    assert_eq!(
        m.collider,
        ModelCollider::Convex {
            from: Some("rock_LOD0".into())
        }
    );
    assert_eq!(m.collider.convex_from(), Some("rock_LOD0"));
    assert_eq!(ModelCollider::Mesh.convex_from(), None);
    assert_eq!(
        serde_json::to_string(&c).unwrap(),
        r#"{"type":"model","asset":"models/rock.glb","scale":1.0,"solid":false,"collider":{"shape":"convex","from":"rock_LOD0"}}"#
    );
    // The object without a mesh is every collision mesh: `"convex"`.
    let c: Component =
        serde_json::from_str(r#"{"type": "model", "asset": "models/rock.glb", "collider": {"shape": "convex"}}"#)
            .unwrap();
    let Component::Model(m) = &c else { panic!() };
    assert_eq!(m.collider, ModelCollider::Convex { from: None });
    assert_eq!(
        serde_json::to_string(&c).unwrap(),
        r#"{"type":"model","asset":"models/rock.glb","scale":1.0,"solid":false,"collider":"convex"}"#
    );
    assert!(ModelCollider::Convex { from: None }.collides());
    assert!(!ModelCollider::None.collides());
    assert!(ModelCollider::Auto.collides());
    // The component's own constructor keeps the box it always wrote.
    assert_eq!(Model::of(ASSET).collider, ModelCollider::Box);
}

#[test]
fn a_wrong_collider_is_refused_naming_the_nearest() {
    let err = serde_json::from_str::<Component>(
        r#"{"type": "model", "asset": "models/rock.glb", "collider": "meshh"}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("collider") && err.contains("mesh") && err.contains("convex"), "{err}");
    let err = serde_json::from_str::<Component>(
        r#"{"type": "model", "asset": "models/rock.glb", "collider": 3}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("collider") && err.contains("convex"), "{err}");
    let err = serde_json::from_str::<Component>(
        r#"{"type": "model", "asset": "models/rock.glb", "collider": {"shape": "box"}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("collider") && err.contains("box") && err.contains("convex"), "{err}");
    for wrong in [
        r#"{"type": "model", "asset": "models/rock.glb", "collider": {"shape": "convex", "frm": "rock"}}"#,
        r#"{"type": "model", "asset": "models/rock.glb", "collider": {"shape": "convex", "from": 3}}"#,
        r#"{"type": "model", "asset": "models/rock.glb", "collider": {"from": "rock"}}"#,
        r#"{"type": "model", "asset": "models/rock.glb", "collider": []}"#,
    ] {
        let err = serde_json::from_str::<Component>(wrong).unwrap_err().to_string();
        assert!(err.contains("collider"), "{wrong}: {err}");
    }
    // A mesh named too long, or nothing, is refused by the document.
    let long = "r".repeat(MAX_COLLIDER_NAME_CHARS + 1);
    let mut w = World::new("m", 1);
    let err = w
        .add_entity(EntityDraft {
            name: "Rock".into(),
            position: [0.0; 3],
            rotation_y_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: Scale::ONE,
            components: vec![Component::Model(rock(ModelCollider::Convex {
                from: Some(long),
            }))],
            layer: None,
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("model.collider.from") && err.contains("rock"), "{err}");
    let err = w
        .add_entity(EntityDraft {
            name: "Rock".into(),
            position: [0.0; 3],
            rotation_y_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: Scale::ONE,
            components: vec![Component::Model(rock(ModelCollider::Convex {
                from: Some("  ".into()),
            }))],
            layer: None,
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("model.collider.from"), "{err}");
}

#[test]
fn a_convex_model_collides_as_the_hulls_of_its_asset() {
    let mut w = world_with(rock(ModelCollider::Convex { from: None }));
    // Until the host hands them over: the bounding box, as before.
    let given = parts(&w);
    assert_eq!(given.len(), 1);
    assert!(matches!(given[0].0, ModelPart::Box(_)));
    assert!(w.model_hull_trouble(w.entities().next().unwrap()).is_some());
    w.set_model_hulls(hulls());
    let given = parts(&w);
    assert_eq!(given.len(), 1);
    let ModelPart::Hull(hull) = &given[0].0 else { panic!() };
    assert_eq!(given[0].1.as_deref(), Some("stone"));
    // Placed for the entity at [10, 2, -4]: the hull's corners moved there.
    let b = hull.bounds().unwrap();
    assert_eq!(b.min, [10.0, 2.0, -4.0]);
    assert_eq!(b.max, [12.0, 3.0, -2.0]);
    assert_eq!(hull.faces(), wedge().faces());
    assert!(w.model_hull_trouble(w.entities().next().unwrap()).is_none());
    // The box around a hull is in the entity's frame: the box the bounds always gave.
    let entity = w.entities().next().unwrap();
    let around = given[0].0.box_around(entity).unwrap();
    assert_eq!(around.center, [11.0, 2.5, -3.0]);
    assert_eq!(around.half, [1.0, 0.5, 1.0]);
    // The boxes of the model: the box around the hull, for what only meets boxes.
    let mut boxes = Vec::new();
    w.model_boxes_with_materials(entity, &mut |b, material| {
        boxes.push((b, material.map(str::to_string)));
    });
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].0.center, [11.0, 2.5, -3.0]);
    assert_eq!(boxes[0].1.as_deref(), Some("stone"));
    // `from` naming the mesh takes that hull; naming none of them, the box again, and the
    // trouble says which meshes there are.
    w.entity_mut(entity.id).unwrap().model_mut().unwrap().collider = ModelCollider::Convex {
        from: Some("Rock".into()),
    };
    assert_eq!(parts(&w).len(), 1);
    assert!(matches!(parts(&w)[0].0, ModelPart::Hull(_)));
    w.entity_mut(entity.id).unwrap().model_mut().unwrap().collider = ModelCollider::Convex {
        from: Some("pebble".into()),
    };
    let given = parts(&w);
    assert!(matches!(given[0].0, ModelPart::Box(_)));
    let trouble = w.model_hull_trouble(w.entity(entity.id).unwrap()).unwrap();
    assert!(
        trouble.contains("entity ") && trouble.contains("\"Rock\"") && trouble.contains("pebble")
            && trouble.contains("`Rock`") && trouble.contains("bounding box"),
        "{trouble}"
    );
    assert!(ModelPart::Box(boxes[0].0).box_around(entity).is_some());
}

#[test]
fn a_turned_scaled_model_turns_and_scales_its_hull() {
    let mut w = world_with(rock(ModelCollider::Convex { from: None }));
    w.set_model_hulls(hulls());
    let id = w.entities().next().unwrap().id;
    {
        let entity = w.entity_mut(id).unwrap();
        entity.rotation_y_deg = 90.0;
        entity.scale = Scale::uniform(2.0);
        entity.model_mut().unwrap().scale = 0.5;
    }
    let given = parts(&w);
    let ModelPart::Hull(hull) = &given[0].0 else { panic!() };
    // A net scale of 1, turned a quarter turn: the hull is where the entity's frame puts it.
    assert_eq!(hull.volume_m3(), wedge().volume_m3());
    let direct = wedge()
        .placed([1.0; 3], &Orientation::yaw(90.0), [10.0, 2.0, -4.0])
        .unwrap();
    assert_eq!(hull.points(), direct.points());
    // Hulls that are not valid are not taken.
    w.set_model_hulls(BTreeMap::from([(
        ASSET.to_string(),
        ModelHulls {
            hulls: vec![ModelHull {
                name: "Rock".into(),
                material: None,
                hull: ConvexHull {
                    points: vec![],
                    faces: vec![],
                },
            }],
            notes: vec!["the mesh `Slab` is flat".into()],
        },
    )]));
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
    let trouble = w.model_hull_trouble(w.entity(id).unwrap()).unwrap();
    assert!(trouble.contains("Slab"), "{trouble}");
    assert!(w.model_hulls(ASSET).is_some());
    w.set_model_hulls(BTreeMap::new());
    assert!(w.model_hulls(ASSET).is_none());
    assert!(w.all_model_hulls().is_empty());
}

#[test]
fn a_model_written_auto_takes_its_asset_default() {
    let mut w = world_with(rock(ModelCollider::Auto));
    let entity = w.entities().next().unwrap();
    assert_eq!(w.model_collider(entity), Some(&ModelCollider::Box));
    let given = parts(&w);
    assert!(matches!(given[0].0, ModelPart::Box(_)));
    assert_eq!(given[0].1, None);
    // The file says the model is a mesh collider: it takes it.
    w.set_model_defaults(BTreeMap::from([(ASSET.to_string(), ModelCollider::Mesh)]));
    assert_eq!(w.model_collider(entity), Some(&ModelCollider::Mesh));
    w.set_model_defaults(BTreeMap::from([(
        ASSET.to_string(),
        ModelCollider::Convex { from: None },
    )]));
    assert_eq!(
        w.model_collider(entity),
        Some(&ModelCollider::Convex { from: None })
    );
    w.set_model_hulls(hulls());
    assert!(matches!(parts(&w)[0].0, ModelPart::Hull(_)));
    // A model with a collider of its own keeps it, whatever the file says.
    let mut own = world_with(rock(ModelCollider::None));
    own.set_model_defaults(BTreeMap::from([(
        ASSET.to_string(),
        ModelCollider::Mesh,
    )]));
    assert_eq!(
        own.model_collider(own.entities().next().unwrap()),
        Some(&ModelCollider::None)
    );
    assert_eq!(parts(&own).len(), 0);
    assert!(own.model_hull_trouble(own.entities().next().unwrap()).is_none());
    // A default of `auto` says nothing and is not kept.
    w.set_model_defaults(BTreeMap::from([(ASSET.to_string(), ModelCollider::Auto)]));
    assert_eq!(w.model_collider(entity), Some(&ModelCollider::Box));
    assert!(w.all_model_defaults().is_empty());
    w.set_model_defaults(BTreeMap::from([(
        ASSET.to_string(),
        ModelCollider::Convex {
            from: Some("x".repeat(MAX_COLLIDER_NAME_CHARS + 1)),
        },
    )]));
    assert!(w.all_model_defaults().is_empty());
    assert!(w.model_default(ASSET).is_none());
    // Derived data changes no revision.
    let before = w.to_json().unwrap();
    w.set_model_defaults(BTreeMap::from([(ASSET.to_string(), ModelCollider::Mesh)]));
    assert_eq!(w.to_json().unwrap(), before);
    let _ = decimate(&[], 1);
}

#[test]
fn a_document_of_before_keeps_its_text() {
    let text = r#"{"type":"model","asset":"models/crate.glb","scale":1.0,"solid":false,"collider":"box"}"#;
    let c: Component = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::to_string(&c).unwrap(), text);
    let auto = r#"{"type":"model","asset":"models/crate.glb","scale":1.0,"solid":false,"collider":"auto"}"#;
    let c: Component = serde_json::from_str(auto).unwrap();
    assert_eq!(serde_json::to_string(&c).unwrap(), auto);
}
