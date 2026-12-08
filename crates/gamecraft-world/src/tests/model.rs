//! The `model` component: its JSON form, its checks, the derived bounds and the collider box.

use crate::{
    Component, EntityDraft, MAX_MODEL_LOD_LEVELS, Model, ModelBounds, ModelBox, ModelCollider,
    World, is_asset_path, is_model_path,
};
use std::collections::BTreeMap;

fn model(asset: &str) -> Model {
    Model {
        asset: asset.into(),
        scale: 1.0,
        solid: true,
        collider: ModelCollider::Box,
        visible: true,
        lod_distances_m: None,
        draw_distance_m: None,
        attachments: Vec::new(),
        wears: Vec::new(),
        emissive: None,
    }
}

fn world_with(m: Model, yaw: f64, scale: f64) -> World {
    let mut w = World::new("m", 1);
    w.add_entity(EntityDraft {
        name: "Crate".into(),
        position: [10.0, 2.0, -4.0],
        rotation_y_deg: yaw,
        pitch_deg: 0.0,
        roll_deg: 0.0,
        scale: crate::Scale::uniform(scale),
        components: vec![Component::Model(m)],
        layer: None,
    })
    .unwrap();
    w
}

#[test]
fn a_model_reads_with_its_defaults_and_writes_back() {
    let c: Component =
        serde_json::from_str(r#"{"type": "model", "asset": "models/crate.glb"}"#).unwrap();
    assert_eq!(c.kind(), "model");
    let Component::Model(m) = &c else { panic!() };
    assert_eq!(m.scale, 1.0);
    assert!(!m.solid);
    // A collider left out is the asset's own default (else its box), written `auto`: what a
    // file declares in `asset.extras.gamecraft.collider`, as the distances of detail do.
    assert_eq!(m.collider, ModelCollider::Auto);
    let text = serde_json::to_string(&c).unwrap();
    assert_eq!(
        text,
        r#"{"type":"model","asset":"models/crate.glb","scale":1.0,"solid":false,"collider":"auto"}"#
    );
    // A `box` written is a `box` read: a document of before keeps its text, to the bit.
    let boxed: Component = serde_json::from_str(
        r#"{"type":"model","asset":"models/crate.glb","scale":1.0,"solid":false,"collider":"box"}"#,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&boxed).unwrap(),
        r#"{"type":"model","asset":"models/crate.glb","scale":1.0,"solid":false,"collider":"box"}"#
    );
    assert!(
        serde_json::from_str::<Component>(r#"{"type": "model", "asset": "a.glb", "colider": "x"}"#)
            .is_err()
    );
    assert!(Component::KINDS.contains(&"model"));
}

#[test]
fn a_hidden_model_is_written_only_when_hidden() {
    // Shown is the default and is left out: a world that never hides a model keeps its text.
    let shown: Component =
        serde_json::from_str(r#"{"type": "model", "asset": "models/crate.glb"}"#).unwrap();
    assert!(!serde_json::to_string(&shown).unwrap().contains("visible"));
    let hidden: Component =
        serde_json::from_str(r#"{"type": "model", "asset": "models/crate.glb", "visible": false}"#)
            .unwrap();
    let text = serde_json::to_string(&hidden).unwrap();
    assert_eq!(
        text,
        r#"{"type":"model","asset":"models/crate.glb","scale":1.0,"solid":false,"collider":"auto","visible":false}"#
    );
    let again: Component = serde_json::from_str(&text).unwrap();
    assert_eq!(again, hidden);
    assert!(Model::of("models/crate.glb").visible);
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type": "model", "asset": "models/crate.glb", "visible": "no"}"#
        )
        .is_err()
    );
    // The renderer and the far levels take a shown model only; what collides takes the model
    // hidden or not.
    let mut w = world_with(model("models/crate.glb"), 0.0, 1.0);
    let id = w.entities().next().unwrap().id;
    let e = w.entity(id).unwrap();
    assert!(e.visible_model().is_some());
    w.entity_mut(id).unwrap().model_mut().unwrap().visible = false;
    let e = w.entity(id).unwrap();
    assert!(e.visible_model().is_none());
    assert!(e.model().is_some());
    assert!(e.visible_shape().is_none());
    let e = w.entity_mut(id).unwrap();
    assert!(e.model_mut().is_some());
    assert!(e.shape_mut().is_none());
}

#[test]
fn asset_paths_are_plain_paths_inside_the_assets_folder() {
    for good in ["models/crate.glb", "crate.gltf", "a/b-c/d_e.1.glb"] {
        assert!(is_model_path(good), "{good}");
    }
    for bad in [
        "",
        "/models/crate.glb",
        "models//crate.glb",
        "../crate.glb",
        "models/./crate.glb",
        "models/crate.obj",
        "models/crate",
        "models\\crate.glb",
        "mödel.glb",
        "models/crate.glb/",
    ] {
        assert!(!is_model_path(bad), "{bad:?}");
    }
    assert!(is_asset_path("textures/wood.png"));
    assert!(!is_asset_path(&"a".repeat(201)));
}

#[test]
fn a_bad_model_names_the_field_and_what_is_allowed() {
    let bad = |change: fn(&mut Model)| {
        let mut w = world_with(model("crate.glb"), 0.0, 1.0);
        let id = w.entities().next().unwrap().id;
        let mut m = w.entity(id).unwrap().model().unwrap().clone();
        change(&mut m);
        w.entity_mut(id).unwrap().set_component(Component::Model(m));
        w.validate().unwrap_err().to_string()
    };
    let e = bad(|m| m.asset = "../escape.glb".into());
    assert!(
        e.contains("model.asset") && e.contains("models/crate.glb"),
        "{e}"
    );
    let e = bad(|m| m.scale = f64::NAN);
    assert!(e.contains("model.scale"), "{e}");
}

#[test]
fn bounds_are_derived_and_never_written() {
    let mut w = world_with(model("crate.glb"), 0.0, 1.0);
    let text = w.to_json().unwrap();
    let bounds = ModelBounds {
        min: [-0.5, 0.0, -0.5],
        max: [0.5, 1.0, 0.5],
    };
    w.set_model_bounds(BTreeMap::from([("crate.glb".to_string(), bounds)]));
    assert_eq!(w.model_bounds("crate.glb"), Some(&bounds));
    assert_eq!(w.to_json().unwrap(), text);
    // Invalid bounds are left out.
    w.set_model_bounds(BTreeMap::from([(
        "crate.glb".to_string(),
        ModelBounds {
            min: [0.0, f64::NAN, 0.0],
            max: [1.0; 3],
        },
    )]));
    assert_eq!(w.model_bounds("crate.glb"), None);
    // A clone carries them (a running world is a clone of the document).
    w.set_model_bounds(BTreeMap::from([("crate.glb".to_string(), bounds)]));
    assert_eq!(w.clone().model_bounds("crate.glb"), Some(&bounds));
}

#[test]
fn the_collider_box_is_the_bounds_scaled_and_turned_about_the_base() {
    let bounds = ModelBounds {
        min: [0.0, 0.0, -1.0],
        max: [2.0, 1.0, 0.0],
    };
    let mut m = model("crate.glb");
    m.scale = 2.0;
    let w = world_with(m, 90.0, 0.5);
    let e = w.entities().next().unwrap();
    let b = ModelBox::of(e, &bounds).unwrap();
    // Local centre (1, 0.5, -0.5) at scale 1; turned 90 degrees counter-clockwise from above,
    // +X goes to -Z and -Z goes to -X.
    let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
    assert!(close(b.center[0], 10.0 - 0.5), "{b:?}");
    assert!(close(b.center[1], 2.5), "{b:?}");
    assert!(close(b.center[2], -4.0 - 1.0), "{b:?}");
    assert_eq!(b.half, [1.0, 0.5, 0.5]);
    assert_eq!(b.yaw_deg, 90.0);
    let mut none = model("crate.glb");
    none.collider = ModelCollider::None;
    let w = world_with(none, 0.0, 1.0);
    assert_eq!(ModelBox::of(w.entities().next().unwrap(), &bounds), None);
}

#[test]
fn lod_distances_are_optional_increasing_and_never_past_the_draw_distance() {
    // Left out, the component writes exactly as before.
    let c = Component::Model(model("crate.glb"));
    assert_eq!(
        serde_json::to_string(&c).unwrap(),
        r#"{"type":"model","asset":"crate.glb","scale":1.0,"solid":true,"collider":"box"}"#
    );
    let c: Component = serde_json::from_str(
        r#"{"type": "model", "asset": "crate.glb", "lod_distances_m": [40, 150.5], "draw_distance_m": 800}"#,
    )
    .unwrap();
    let Component::Model(m) = &c else { panic!() };
    assert_eq!(m.lod_distances_m.as_deref(), Some(&[40.0, 150.5][..]));
    assert_eq!(m.draw_distance_m, Some(800.0));
    let text = serde_json::to_string(&c).unwrap();
    assert!(
        text.contains(r#""lod_distances_m":[40.0,150.5],"draw_distance_m":800.0"#),
        "{text}"
    );
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type": "model", "asset": "a.glb", "lod_distance_m": [4]}"#
        )
        .is_err(),
        "an unknown field is refused"
    );
    // A model with them validates, and round-trips through the world.
    let mut w = world_with(model("crate.glb"), 0.0, 1.0);
    let id = w.entities().next().unwrap().id;
    w.entity_mut(id).unwrap().set_component(c);
    w.validate().unwrap();
    assert_eq!(
        w.entity(id)
            .unwrap()
            .model()
            .unwrap()
            .lod_distances_m
            .as_deref(),
        Some(&[40.0, 150.5][..])
    );

    // The world refuses the entity that carries such distances as it is added.
    let bad = |change: fn(&mut Model)| {
        let mut m = model("crate.glb");
        change(&mut m);
        let mut w = World::new("m", 1);
        w.add_entity(EntityDraft {
            name: "Crate".into(),
            components: vec![Component::Model(m)],
            ..EntityDraft::default()
        })
        .err()
        .map_or_else(|| "it was accepted".to_string(), |e| e.to_string())
    };
    let e = bad(|m| m.lod_distances_m = Some(vec![40.0, 40.0]));
    assert!(
        e.contains("model.lod_distances_m[1]") && e.contains("40"),
        "{e}"
    );
    let e = bad(|m| m.lod_distances_m = Some(vec![100.0, 60.0]));
    assert!(
        e.contains("model.lod_distances_m[1]") && e.contains("100"),
        "{e}"
    );
    let e = bad(|m| m.lod_distances_m = Some(vec![40.0, 0.0]));
    assert!(
        e.contains("model.lod_distances_m[1]") && e.contains("above 0"),
        "{e}"
    );
    let e = bad(|m| m.lod_distances_m = Some(vec![-1.0]));
    assert!(e.contains("model.lod_distances_m[0]"), "{e}");
    let e = bad(|m| m.lod_distances_m = Some(vec![10.0; MAX_MODEL_LOD_LEVELS]));
    assert!(
        e.contains("model.lod_distances_m") && e.contains("8 distances") && e.contains("at most 7"),
        "{e}"
    );
    let e = bad(|m| {
        m.lod_distances_m = Some(vec![40.0, 150.0]);
        m.draw_distance_m = Some(100.0);
    });
    assert!(
        e.contains("model.lod_distances_m") && e.contains("150") && e.contains("draw_distance_m"),
        "{e}"
    );
    // Equal to the draw distance is past it too.
    let e = bad(|m| {
        m.lod_distances_m = Some(vec![100.0]);
        m.draw_distance_m = Some(100.0);
    });
    assert!(e.contains("model.draw_distance_m"), "{e}");
    let e = bad(|m| m.draw_distance_m = Some(0.0));
    assert!(
        e.contains("model.draw_distance_m") && e.contains("above 0"),
        "{e}"
    );
    let e = bad(|m| m.draw_distance_m = Some(f64::INFINITY));
    assert!(
        e.contains("model.draw_distance_m") && e.contains("finite"),
        "{e}"
    );
    // Seven distances for eight levels, and a draw distance beyond the last, are fine.
    let mut ok = model("crate.glb");
    ok.lod_distances_m = Some((1..8).map(|k| 10.0 * f64::from(k)).collect());
    ok.draw_distance_m = Some(1000.0);
    world_with(ok, 0.0, 1.0).validate().unwrap();
}

#[test]
fn an_emissive_override_round_trips_is_written_only_when_set_and_names_what_is_wrong() {
    // Without it nothing is written: the text a model has without one.
    let plain: Component =
        serde_json::from_str(r#"{"type": "model", "asset": "models/lamp.glb"}"#).unwrap();
    assert_eq!(
        serde_json::to_string(&plain).unwrap(),
        r#"{"type":"model","asset":"models/lamp.glb","scale":1.0,"solid":false,"collider":"auto"}"#
    );
    // With it: after the rest of the component, and the same when read again.
    let text = r#"{"type":"model","asset":"models/lamp.glb","scale":1.0,"solid":false,"collider":"box","emissive":{"color":[1.0,0.5,0.25],"strength":40.0}}"#;
    let lit: Component = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::to_string(&lit).unwrap(), text);
    let Component::Model(m) = &lit else {
        panic!("a model")
    };
    assert_eq!(
        m.emissive.map(|e| (e.color, e.strength)),
        Some(([1.0, 0.5, 0.25], 40.0))
    );
    // A world that carries it is valid.
    let mut w = World::new("m", 1);
    w.add_entity(EntityDraft {
        name: "Lamp".into(),
        position: [0.0; 3],
        components: vec![lit],
        layer: None,
        ..EntityDraft::default()
    })
    .unwrap();
    // A wrong value names the field: a channel above 1, a strength below 0 or above the most.
    for (emissive, field) in [
        (
            r#"{"color":[1.0,1.5,0.25],"strength":1.0}"#,
            "model.emissive.color[1]",
        ),
        (
            r#"{"color":[1.0,0.5,0.25],"strength":-1.0}"#,
            "model.emissive.strength",
        ),
        (
            r#"{"color":[1.0,0.5,0.25],"strength":100000.0}"#,
            "model.emissive.strength",
        ),
    ] {
        let c: Component = serde_json::from_str(&format!(
            r#"{{"type":"model","asset":"models/lamp.glb","emissive":{emissive}}}"#
        ))
        .unwrap();
        let e = w
            .add_entity(EntityDraft {
                name: "Bad".into(),
                position: [0.0; 3],
                components: vec![c],
                layer: None,
                ..EntityDraft::default()
            })
            .unwrap_err()
            .to_string();
        assert!(e.contains(field), "{field}: {e}");
    }
    // A shape it does not have is refused too: a strength left out, a key that is not one.
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"model","asset":"models/lamp.glb","emissive":{"color":[1.0,0.5,0.25]}}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"model","asset":"models/lamp.glb","emissive":{"color":[1.0,0.5,0.25],"strength":1.0,"pulse":2}}"#
        )
        .is_err()
    );
}
