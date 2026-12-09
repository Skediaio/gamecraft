//! The `decomposed` collider of a model: the JSON forms of the collider, the settings and
//! their caps, the parts the simulation hands over, what an entity's model collides as, and
//! that a body may have one where the `trimesh` collider is refused.

use crate::decompose::Decompose;
use crate::limits::{
    DECOMPOSE_MAX_PARTS, DECOMPOSE_PARTS_MAX, DECOMPOSE_RESOLUTION, DECOMPOSE_RESOLUTION_MAX,
    DECOMPOSE_RESOLUTION_MIN,
};
use crate::trimesh::TriMesh;
use crate::{
    Body, Component, ConvexHull, EntityDraft, MAX_MODEL_PARTS, Model, ModelBounds, ModelCollider,
    ModelDecomposition, ModelHull, ModelHulls, ModelMesh, ModelMeshes, ModelPart, Scale, World,
};
use gamecraft_math::Orientation;
use std::collections::BTreeMap;

const ASSET: &str = "models/ruin.glb";

/// The box around the L of two walls, as the host measures a model.
fn bounds() -> ModelBounds {
    ModelBounds {
        min: [0.0; 3],
        max: [6.0, 3.0, 6.0],
    }
}

/// One closed triangle of a mesh, to stand for the triangles the host hands over.
fn one_triangle() -> TriMesh {
    TriMesh::new(
        vec![[0.0, 0.0, 0.0], [6.0, 0.0, 0.0], [0.0, 3.0, 0.0]],
        vec![0, 1, 2],
    )
}

/// A box as a hull: what a convex part of a wall is.
fn box_hull(min: [f64; 3], max: [f64; 3]) -> ConvexHull {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    ConvexHull::of_mesh(&[
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y0, z1],
        [x0, y0, z1],
        [x0, y1, z0],
        [x1, y1, z0],
        [x1, y1, z1],
        [x0, y1, z1],
    ])
    .unwrap()
}

fn ruin(collider: ModelCollider) -> Model {
    Model {
        collider,
        ..Model::of(ASSET)
    }
}

fn world_with(m: Model, extra: Vec<Component>) -> Result<World, crate::WorldError> {
    let mut w = World::new("m", 1);
    w.add_entity(EntityDraft {
        name: "Ruin".into(),
        position: [10.0, 2.0, -4.0],
        rotation_y_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
        scale: Scale::ONE,
        components: {
            let mut components = vec![Component::Model(m)];
            components.extend(extra);
            components
        },
        layer: None,
    })?;
    w.set_model_bounds(BTreeMap::from([(ASSET.to_string(), bounds())]));
    Ok(w)
}

fn meshes() -> BTreeMap<String, ModelMeshes> {
    BTreeMap::from([(
        ASSET.to_string(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "Ruin".into(),
                material: Some("stone".into()),
                mesh: one_triangle(),
            }],
            notes: Vec::new(),
        },
    )])
}

/// The decomposition of the L into its two walls, made with `resolution` and `max_parts` from
/// the asset's one mesh.
fn decomposition(resolution: u32, max_parts: u32) -> ModelDecomposition {
    ModelDecomposition {
        resolution,
        max_parts,
        meshes: meshes().remove(ASSET).unwrap().meshes,
        parts: ModelHulls {
            hulls: vec![
                ModelHull {
                    name: "Ruin".into(),
                    material: Some("stone".into()),
                    hull: box_hull([0.0, 0.0, 0.0], [6.0, 3.0, 2.0]),
                },
                ModelHull {
                    name: "Ruin".into(),
                    material: None,
                    hull: box_hull([0.0, 0.0, 2.0], [2.0, 3.0, 6.0]),
                },
            ],
            notes: Vec::new(),
        },
    }
}

fn handed(resolution: u32, max_parts: u32) -> BTreeMap<String, Vec<ModelDecomposition>> {
    BTreeMap::from([(
        ASSET.to_string(),
        vec![decomposition(resolution, max_parts)],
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

fn trouble(w: &World) -> Option<String> {
    w.model_decomposition_trouble(w.entities().next().unwrap())
}

#[test]
fn the_decomposed_collider_reads_and_writes_in_both_forms() {
    for (text, collider) in [
        ("box", ModelCollider::Box),
        ("mesh", ModelCollider::Mesh),
        ("none", ModelCollider::None),
        ("auto", ModelCollider::Auto),
        ("convex", ModelCollider::Convex { from: None }),
        ("decomposed", ModelCollider::Decomposed(Decompose::DEFAULT)),
    ] {
        let c: Component = serde_json::from_str(&format!(
            r#"{{"type": "model", "asset": "models/ruin.glb", "collider": "{text}"}}"#
        ))
        .unwrap();
        let Component::Model(m) = &c else { panic!() };
        assert_eq!(m.collider, collider, "{text}");
        assert_eq!(m.collider.name(), text);
        assert!(
            serde_json::to_string(&c)
                .unwrap()
                .contains(&format!("\"collider\":\"{text}\""))
        );
    }
    assert_eq!(
        ModelCollider::Decomposed(Decompose::DEFAULT).decompose(),
        Some(Decompose::DEFAULT)
    );
    assert_eq!(ModelCollider::Convex { from: None }.decompose(), None);
    assert!(ModelCollider::Decomposed(Decompose::DEFAULT).collides());
    // The object without a setting is every one left out: written `"decomposed"`.
    let c: Component = serde_json::from_str(
        r#"{"type": "model", "asset": "models/ruin.glb", "collider": {"shape": "decomposed"}}"#,
    )
    .unwrap();
    let Component::Model(m) = &c else { panic!() };
    assert_eq!(m.collider, ModelCollider::Decomposed(Decompose::DEFAULT));
    assert_eq!(
        serde_json::to_string(&c).unwrap(),
        r#"{"type":"model","asset":"models/ruin.glb","scale":1.0,"solid":false,"collider":"decomposed"}"#
    );
    // Each setting alone, and both: written in the order `shape`, `resolution`, `max_parts`.
    for (text, settings) in [
        (
            r#"{"shape": "decomposed", "resolution": 48}"#,
            Decompose {
                resolution: Some(48),
                max_parts: None,
            },
        ),
        (
            r#"{"shape": "decomposed", "max_parts": 3}"#,
            Decompose {
                resolution: None,
                max_parts: Some(3),
            },
        ),
        (
            r#"{"shape": "decomposed", "max_parts": 3, "resolution": 48}"#,
            Decompose {
                resolution: Some(48),
                max_parts: Some(3),
            },
        ),
    ] {
        let c: Component = serde_json::from_str(&format!(
            r#"{{"type": "model", "asset": "models/ruin.glb", "collider": {text}}}"#
        ))
        .unwrap();
        let Component::Model(m) = &c else { panic!() };
        assert_eq!(m.collider, ModelCollider::Decomposed(settings), "{text}");
        let written = serde_json::to_string(&c).unwrap();
        assert!(
            written.contains(r#""collider":{"shape":"decomposed""#) && written.ends_with("}}"),
            "{written}"
        );
        assert_eq!(
            written.contains(r#""resolution":48"#),
            settings.resolution.is_some()
        );
        assert_eq!(
            written.contains(r#""max_parts":3"#),
            settings.max_parts.is_some()
        );
        // Written in the order `shape`, `resolution`, `max_parts`, however they were read.
        if let (Some(first), Some(second)) = (written.find("resolution"), written.find("max_parts"))
        {
            assert!(first < second, "{written}");
        }
        // A setting written `null` is one left out.
        let c: Component = serde_json::from_str(
            r#"{"type": "model", "asset": "models/ruin.glb", "collider": {"shape": "decomposed", "resolution": null, "max_parts": null}}"#,
        )
        .unwrap();
        let Component::Model(m) = &c else { panic!() };
        assert_eq!(m.collider, ModelCollider::Decomposed(Decompose::DEFAULT));
    }
}

#[test]
fn a_wrong_decomposed_collider_is_refused_naming_the_collider() {
    let err = |collider: &str| {
        serde_json::from_str::<Component>(&format!(
            r#"{{"type": "model", "asset": "models/ruin.glb", "collider": {collider}}}"#
        ))
        .unwrap_err()
        .to_string()
    };
    for (wrong, said) in [
        (r#""decomposedd""#, vec!["collider", "decomposed"]),
        (
            r#"{"shape": "decomposed", "resolutio": 48}"#,
            vec!["collider", "`resolutio`", "`resolution`"],
        ),
        (
            r#"{"shape": "decomposed", "max_parts": 2.5}"#,
            vec!["collider", "`max_parts`", "2.5"],
        ),
        (
            r#"{"shape": "decomposed", "resolution": "48"}"#,
            vec!["collider", "`resolution`"],
        ),
        (
            r#"{"shape": "decomposed", "resolution": -8}"#,
            vec!["collider", "`resolution`"],
        ),
        (
            r#"{"shape": "decomposed", "resolution": 4294967296}"#,
            vec!["collider", "`resolution`"],
        ),
        (
            r#"{"shape": "decomposed", "from": "Ruin"}"#,
            vec!["collider", "`from`"],
        ),
        (
            r#"{"shape": "convex", "resolution": 48}"#,
            vec!["collider", "`resolution`", "`decomposed`"],
        ),
        (r#"{"resolution": 48}"#, vec!["collider", "`shape`"]),
    ] {
        let err = err(wrong);
        for said in said {
            assert!(err.contains(said), "{wrong}: {err}");
        }
    }
    // Nothing is refused for a count of 1, the smallest a setting may name: its range is the
    // document's to say.
    let c: Component = serde_json::from_str(
        r#"{"type": "model", "asset": "models/ruin.glb", "collider": {"shape": "decomposed", "resolution": 1, "max_parts": 1}}"#,
    )
    .unwrap();
    let Component::Model(m) = &c else { panic!() };
    assert_eq!(
        m.collider,
        ModelCollider::Decomposed(Decompose {
            resolution: Some(1),
            max_parts: Some(1)
        })
    );
}

#[test]
fn the_settings_are_capped_and_named() {
    assert_eq!(
        (
            DECOMPOSE_RESOLUTION_MIN,
            DECOMPOSE_RESOLUTION_MAX,
            DECOMPOSE_RESOLUTION
        ),
        (8, 64, 32)
    );
    assert_eq!((DECOMPOSE_PARTS_MAX, DECOMPOSE_MAX_PARTS), (32, 8));
    let crate_world = |resolution: Option<u32>, max_parts: Option<u32>| {
        world_with(
            ruin(ModelCollider::Decomposed(Decompose {
                resolution,
                max_parts,
            })),
            Vec::new(),
        )
    };
    // The ends of both ranges are taken.
    for (resolution, max_parts) in [
        (None, None),
        (Some(DECOMPOSE_RESOLUTION_MIN), Some(1)),
        (Some(DECOMPOSE_RESOLUTION_MAX), Some(DECOMPOSE_PARTS_MAX)),
    ] {
        assert!(
            crate_world(resolution, max_parts).is_ok(),
            "{resolution:?} {max_parts:?}"
        );
    }
    for (resolution, max_parts, field, value) in [
        (
            Some(DECOMPOSE_RESOLUTION_MIN - 1),
            None,
            "model.collider.resolution",
            "7",
        ),
        (
            Some(DECOMPOSE_RESOLUTION_MAX + 1),
            None,
            "model.collider.resolution",
            "65",
        ),
        (None, Some(0), "model.collider.max_parts", "0"),
        (
            None,
            Some(DECOMPOSE_PARTS_MAX + 1),
            "model.collider.max_parts",
            "33",
        ),
    ] {
        let err = crate_world(resolution, max_parts)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(err.contains(field) && err.contains(value), "{err}");
    }
    // Left out: the defaults. From elsewhere, outside the range: the nearest end.
    assert_eq!(Decompose::DEFAULT.resolved(), (32, 8));
    assert_eq!(
        Decompose {
            resolution: Some(48),
            max_parts: Some(3)
        }
        .resolved(),
        (48, 3)
    );
    assert_eq!(
        Decompose {
            resolution: Some(1),
            max_parts: Some(1000)
        }
        .resolved(),
        (8, 32)
    );
    assert_eq!(
        Decompose {
            resolution: Some(1000),
            max_parts: Some(0)
        }
        .resolved(),
        (64, 1)
    );
    assert!(Decompose::DEFAULT.is_valid());
    assert!(
        !Decompose {
            resolution: Some(7),
            max_parts: None
        }
        .is_valid()
    );
    assert!(
        !Decompose {
            resolution: None,
            max_parts: Some(65)
        }
        .is_valid()
    );
    // A decomposition is kept under the settings it resolves to.
    let of = Decompose::of(48, 3);
    assert_eq!(of.resolved(), (48, 3));
    assert!(of.is_valid());
}

#[test]
fn a_decomposed_model_collides_as_the_parts_of_its_asset() {
    let mut w = world_with(
        ruin(ModelCollider::Decomposed(Decompose::DEFAULT)),
        Vec::new(),
    )
    .unwrap();
    // Until the host hands the triangles over there is nothing to make parts from: the
    // bounding box, as before, and the trouble says so.
    let given = parts(&w);
    assert_eq!(given.len(), 1);
    assert!(matches!(given[0].0, ModelPart::Box(_)));
    let said = trouble(&w).unwrap();
    assert!(
        said.contains("entity ")
            && said.contains("\"Ruin\"")
            && said.contains("decomposed")
            && said.contains("not handed over the meshes")
            && said.contains("bounding box"),
        "{said}"
    );
    w.set_model_meshes(meshes());
    // The triangles are there and the simulation has not run yet.
    let said = trouble(&w).unwrap();
    assert!(said.contains("has not made its parts yet"), "{said}");
    // Made with other settings than the model's: not the parts it takes.
    w.set_model_decompositions(handed(48, 8));
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
    assert!(w.model_decomposition(ASSET, Decompose::DEFAULT).is_none());
    assert_eq!(w.model_decompositions(ASSET).len(), 1);
    w.set_model_decompositions(handed(32, 8));
    let entity = w.entities().next().unwrap();
    let found = w.model_decomposition(ASSET, Decompose::DEFAULT).unwrap();
    assert_eq!((found.resolution, found.max_parts), (32, 8));
    // Found under settings that resolve to the same two.
    assert!(
        w.model_decomposition(
            ASSET,
            Decompose {
                resolution: Some(32),
                max_parts: Some(8)
            }
        )
        .is_some()
    );
    let given = parts(&w);
    assert_eq!(given.len(), 2);
    let ModelPart::Hull(first) = &given[0].0 else {
        panic!()
    };
    assert_eq!(given[0].1.as_deref(), Some("stone"));
    // Placed for the entity at [10, 2, -4]: each part where the entity's frame puts it.
    let b = first.bounds().unwrap();
    assert_eq!(b.min, [10.0, 2.0, -4.0]);
    assert_eq!(b.max, [16.0, 5.0, -2.0]);
    let ModelPart::Hull(second) = &given[1].0 else {
        panic!()
    };
    assert_eq!(given[1].1, None);
    let b = second.bounds().unwrap();
    assert_eq!(b.min, [10.0, 2.0, -2.0]);
    assert_eq!(b.max, [12.0, 5.0, 2.0]);
    assert_eq!(
        first.faces(),
        box_hull([0.0, 0.0, 0.0], [6.0, 3.0, 2.0]).faces()
    );
    assert!(trouble(&w).is_none());
    // A turned, scaled model turns and scales every part.
    let id = entity.id;
    {
        let entity = w.entity_mut(id).unwrap();
        entity.rotation_y_deg = 90.0;
        entity.scale = Scale::uniform(2.0);
        entity.model_mut().unwrap().scale = 0.5;
    }
    let given = parts(&w);
    let ModelPart::Hull(turned) = &given[1].0 else {
        panic!()
    };
    let direct = box_hull([0.0, 0.0, 2.0], [2.0, 3.0, 6.0])
        .placed([1.0; 3], &Orientation::yaw(90.0), [10.0, 2.0, -4.0])
        .unwrap();
    assert_eq!(turned.points(), direct.points());
    // A mesh with no part of its own leaves a note, and the model the parts its other
    // meshes have, or its box when there are none.
    let mut partial = decomposition(32, 8);
    partial.parts.hulls.truncate(1);
    partial
        .parts
        .notes
        .push("the mesh `Slab` is flat".to_owned());
    w.set_model_decompositions(BTreeMap::from([(ASSET.to_string(), vec![partial])]));
    assert_eq!(parts(&w).len(), 1);
    let said = trouble(&w).unwrap();
    assert!(
        said.contains("Slab") && said.contains("the parts its other meshes have"),
        "{said}"
    );
    let mut none = decomposition(32, 8);
    none.parts.hulls.clear();
    none.parts.notes = vec!["the mesh `Ruin` is on one line".to_owned()];
    w.set_model_decompositions(BTreeMap::from([(ASSET.to_string(), vec![none])]));
    let given = parts(&w);
    assert!(matches!(given[0].0, ModelPart::Box(_)));
    let said = trouble(&w).unwrap();
    assert!(
        said.contains("`Ruin`") && said.contains("one line") && said.contains("bounding box"),
        "{said}"
    );
    // For any other model there is no trouble of this kind.
    w.entity_mut(id).unwrap().model_mut().unwrap().collider = ModelCollider::Box;
    assert!(trouble(&w).is_none());
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
}

#[test]
fn an_invalid_decomposition_is_not_taken() {
    let mut w = world_with(
        ruin(ModelCollider::Decomposed(Decompose::DEFAULT)),
        Vec::new(),
    )
    .unwrap();
    // A setting outside its range.
    w.set_model_decompositions(handed(4, 8));
    assert!(w.all_model_decompositions().is_empty());
    // Nothing it was made from.
    let mut nothing = decomposition(32, 8);
    nothing.meshes.clear();
    w.set_model_decompositions(BTreeMap::from([(ASSET.to_string(), vec![nothing])]));
    assert!(w.all_model_decompositions().is_empty());
    // A part that is not a valid hull: one squashed flat.
    let mut broken = decomposition(32, 8);
    broken.parts.hulls[1].hull = box_hull([0.0; 3], [1.0; 3])
        .placed([1.0, 0.0, 1.0], &Orientation::default(), [0.0; 3])
        .unwrap();
    assert!(!broken.parts.hulls[1].hull.is_valid());
    w.set_model_decompositions(BTreeMap::from([(ASSET.to_string(), vec![broken])]));
    assert!(w.all_model_decompositions().is_empty());
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
    // A part named too long.
    let mut long = decomposition(32, 8);
    long.parts.hulls[0].name = "r".repeat(crate::MAX_COLLIDER_NAME_CHARS + 1);
    w.set_model_decompositions(BTreeMap::from([(ASSET.to_string(), vec![long])]));
    assert!(w.all_model_decompositions().is_empty());
    // At most `MAX_MODEL_PARTS` parts, and as many notes, are kept.
    let mut many = decomposition(32, 8);
    let part = many.parts.hulls[0].clone();
    many.parts.hulls = vec![part; MAX_MODEL_PARTS + 3];
    many.parts.notes = vec!["a note".to_owned(); MAX_MODEL_PARTS + 3];
    w.set_model_decompositions(BTreeMap::from([(ASSET.to_string(), vec![many])]));
    let kept = w.model_decomposition(ASSET, Decompose::DEFAULT).unwrap();
    assert_eq!(kept.parts.hulls.len(), MAX_MODEL_PARTS);
    assert_eq!(kept.parts.notes.len(), MAX_MODEL_PARTS);
    // The list of an asset holds one per group of settings, and they replace what was there.
    w.set_model_decompositions(BTreeMap::from([(
        ASSET.to_string(),
        vec![decomposition(32, 8), decomposition(48, 3)],
    )]));
    assert_eq!(w.model_decompositions(ASSET).len(), 2);
    assert!(w.model_decomposition(ASSET, Decompose::of(48, 3)).is_some());
    w.set_model_decompositions(BTreeMap::new());
    assert!(w.all_model_decompositions().is_empty());
    assert_eq!(w.model_decompositions(ASSET).len(), 0);
    // Derived data changes no text.
    let before = w.to_json().unwrap();
    w.set_model_decompositions(handed(32, 8));
    assert_eq!(w.to_json().unwrap(), before);
}

#[test]
fn a_model_with_a_body_may_be_decomposed() {
    assert!(
        world_with(
            ruin(ModelCollider::Decomposed(Decompose::DEFAULT)),
            vec![Component::Body(Body::default())]
        )
        .is_ok()
    );
    // The refusal of the `trimesh` collider names it as the way to a body of a concave mesh.
    let err = world_with(
        ruin(ModelCollider::Trimesh),
        vec![Component::Body(Body::default())],
    )
    .err()
    .map(|e| e.to_string())
    .unwrap();
    assert!(
        err.contains("model.collider")
            && err.contains("`decomposed`")
            && err.contains("`convex`")
            && err.contains("`box`"),
        "{err}"
    );
}

#[test]
fn a_model_written_auto_takes_its_asset_s_decomposed() {
    let mut w = world_with(ruin(ModelCollider::Auto), Vec::new()).unwrap();
    let id = w.entities().next().unwrap().id;
    let collider = |w: &World| w.entity(id).and_then(|e| w.model_collider(e).cloned());
    w.set_model_defaults(BTreeMap::from([(
        ASSET.to_string(),
        ModelCollider::Decomposed(Decompose {
            resolution: Some(48),
            max_parts: None,
        }),
    )]));
    assert_eq!(
        collider(&w),
        Some(ModelCollider::Decomposed(Decompose {
            resolution: Some(48),
            max_parts: None
        }))
    );
    // The default's settings, not the defaults'.
    w.set_model_decompositions(handed(32, 8));
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
    w.set_model_decompositions(handed(48, 8));
    assert!(matches!(parts(&w)[0].0, ModelPart::Hull(_)));
    // A default with a setting outside its range is not kept.
    w.set_model_defaults(BTreeMap::from([(
        ASSET.to_string(),
        ModelCollider::Decomposed(Decompose {
            resolution: Some(1000),
            max_parts: None,
        }),
    )]));
    assert!(w.all_model_defaults().is_empty());
    assert_eq!(collider(&w), Some(ModelCollider::Box));
}
