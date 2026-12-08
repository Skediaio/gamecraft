//! The `trimesh` collider of a model: the JSON form of the collider, the meshes the host
//! hands over, what an entity's model collides as, and that a body never has one.

use crate::trimesh::{MAX_MESH_TRIANGLES, TriMesh};
use crate::{
    Body, Component, EntityDraft, Model, ModelBounds, ModelCollider, ModelMesh, ModelMeshes,
    ModelPart, Scale, World,
};
use gamecraft_math::Orientation;
use std::collections::BTreeMap;

const ASSET: &str = "models/ruin.glb";

/// An L-shaped wall 3 m high: an arm 6 m along x from the origin, 2 m wide, and an arm 6 m
/// along z from the origin, 2 m wide. Its outside faces only (an open mesh, as a collision
/// mesh is often drawn), each face two triangles; the inner corner of the L is at (2, 0, 2).
fn ell() -> TriMesh {
    // An axis-aligned quad from (x0, y0, z0) to (x1, y1, z1) with one coordinate pair fixed:
    // its four corners and two triangles, wound to face `facing`.
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], facing: [f64; 3]| {
        let base = positions.len() as u32;
        positions.extend([a, b, c, d]);
        // The normal of (a, b, c) by the right-hand rule; wind so that it points as `facing`.
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let same = n[0] * facing[0] + n[1] * facing[1] + n[2] * facing[2] > 0.0;
        if same {
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        } else {
            indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    };
    let h = 3.0;
    // The south face of the x arm (z = 0), the west face of the z arm (x = 0).
    quad(
        [0.0, 0.0, 0.0],
        [6.0, 0.0, 0.0],
        [6.0, h, 0.0],
        [0.0, h, 0.0],
        [0.0, 0.0, -1.0],
    );
    quad(
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 6.0],
        [0.0, h, 6.0],
        [0.0, h, 0.0],
        [-1.0, 0.0, 0.0],
    );
    // The north face of the x arm (z = 2, from x = 2 to 6) and the east face of the z arm
    // (x = 2, from z = 2 to 6): the two faces of the inner corner.
    quad(
        [2.0, 0.0, 2.0],
        [6.0, 0.0, 2.0],
        [6.0, h, 2.0],
        [2.0, h, 2.0],
        [0.0, 0.0, 1.0],
    );
    quad(
        [2.0, 0.0, 2.0],
        [2.0, 0.0, 6.0],
        [2.0, h, 6.0],
        [2.0, h, 2.0],
        [1.0, 0.0, 0.0],
    );
    // The ends: east (x = 6) and north (z = 6).
    quad(
        [6.0, 0.0, 0.0],
        [6.0, 0.0, 2.0],
        [6.0, h, 2.0],
        [6.0, h, 0.0],
        [1.0, 0.0, 0.0],
    );
    quad(
        [0.0, 0.0, 6.0],
        [2.0, 0.0, 6.0],
        [2.0, h, 6.0],
        [0.0, h, 6.0],
        [0.0, 0.0, 1.0],
    );
    // The top of both arms.
    quad(
        [0.0, h, 0.0],
        [6.0, h, 0.0],
        [6.0, h, 2.0],
        [0.0, h, 2.0],
        [0.0, 1.0, 0.0],
    );
    quad(
        [0.0, h, 0.0],
        [2.0, h, 0.0],
        [2.0, h, 6.0],
        [0.0, h, 6.0],
        [0.0, 1.0, 0.0],
    );
    TriMesh::new(positions, indices)
}

/// The box around the L, as the host measures a model.
fn bounds() -> ModelBounds {
    ModelBounds {
        min: [0.0, 0.0, 0.0],
        max: [6.0, 3.0, 6.0],
    }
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
                mesh: ell(),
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
fn the_trimesh_collider_reads_and_writes_as_a_string() {
    let c: Component = serde_json::from_str(
        r#"{"type": "model", "asset": "models/ruin.glb", "collider": "trimesh"}"#,
    )
    .unwrap();
    let Component::Model(m) = &c else { panic!() };
    assert_eq!(m.collider, ModelCollider::Trimesh);
    assert_eq!(m.collider.name(), "trimesh");
    assert!(m.collider.collides());
    assert_eq!(m.collider.convex_from(), None);
    assert_eq!(
        serde_json::to_string(&c).unwrap(),
        r#"{"type":"model","asset":"models/ruin.glb","scale":1.0,"solid":false,"collider":"trimesh"}"#
    );
    // The nearest valid values name it.
    let err = serde_json::from_str::<Component>(
        r#"{"type": "model", "asset": "models/ruin.glb", "collider": "trimeshh"}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("trimesh") && err.contains("convex"), "{err}");
    let err = serde_json::from_str::<Component>(
        r#"{"type": "model", "asset": "models/ruin.glb", "collider": {"shape": "trimesh"}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("collider") && err.contains("trimesh"), "{err}");
}

#[test]
fn a_trimesh_model_collides_as_the_meshes_of_its_asset() {
    let mut w = world_with(ruin(ModelCollider::Trimesh), Vec::new()).unwrap();
    // Until the host hands them over: the bounding box, as before, and said why.
    let given = parts(&w);
    assert_eq!(given.len(), 1);
    assert!(matches!(given[0].0, ModelPart::Box(_)));
    let trouble = w.model_mesh_trouble(w.entities().next().unwrap()).unwrap();
    assert!(
        trouble.contains("entity 1 (\"Ruin\")")
            && trouble.contains("trimesh")
            && trouble.contains("meshes")
            && trouble.contains("bounding box"),
        "{trouble}"
    );
    w.set_model_meshes(meshes());
    let given = parts(&w);
    assert_eq!(given.len(), 1);
    let ModelPart::Mesh(mesh) = &given[0].0 else {
        panic!()
    };
    assert_eq!(given[0].1.as_deref(), Some("stone"));
    assert_eq!(mesh.indices, ell().indices);
    // Placed for the entity at [10, 2, -4].
    let b = mesh.bounds().unwrap();
    assert_eq!(b.min, [10.0, 2.0, -4.0]);
    assert_eq!(b.max, [16.0, 5.0, 2.0]);
    assert!(w.model_mesh_trouble(w.entities().next().unwrap()).is_none());
    // The box around a mesh is in the entity's frame: the box the bounds always gave.
    let id = w.entities().next().unwrap().id;
    let around = given[0].0.box_around(w.entity(id).unwrap()).unwrap();
    assert_eq!(around.center, [13.0, 3.5, -1.0]);
    assert_eq!(around.half, [3.0, 1.5, 3.0]);
    let mut boxes = Vec::new();
    w.model_boxes_with_materials(w.entity(id).unwrap(), &mut |b, material| {
        boxes.push((b, material.map(str::to_string)));
    });
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].1.as_deref(), Some("stone"));
    // The trouble of another collider is not this one's.
    w.entity_mut(id).unwrap().model_mut().unwrap().collider = ModelCollider::Box;
    assert!(w.model_mesh_trouble(w.entity(id).unwrap()).is_none());
    w.entity_mut(id).unwrap().model_mut().unwrap().collider = ModelCollider::Trimesh;
    // A mesh the host measured but that is left out: said, naming it.
    let mut measured = meshes();
    measured.get_mut(ASSET).unwrap().meshes.clear();
    measured.get_mut(ASSET).unwrap().notes =
        vec!["the mesh `Ruin` has more triangles than a collision mesh may hold".into()];
    w.set_model_meshes(measured);
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
    let trouble = w.model_mesh_trouble(w.entity(id).unwrap()).unwrap();
    assert!(
        trouble.contains("`Ruin`") && trouble.contains("triangles"),
        "{trouble}"
    );
    assert!(w.model_meshes(ASSET).is_some());
    w.set_model_meshes(BTreeMap::new());
    assert!(w.model_meshes(ASSET).is_none());
    assert!(w.all_model_meshes().is_empty());
}

#[test]
fn a_turned_scaled_model_turns_and_scales_its_mesh() {
    let mut w = world_with(ruin(ModelCollider::Trimesh), Vec::new()).unwrap();
    w.set_model_meshes(meshes());
    let id = w.entities().next().unwrap().id;
    {
        let entity = w.entity_mut(id).unwrap();
        entity.rotation_y_deg = 90.0;
        entity.scale = Scale::uniform(2.0);
        entity.model_mut().unwrap().scale = 0.5;
    }
    let given = parts(&w);
    let ModelPart::Mesh(mesh) = &given[0].0 else {
        panic!()
    };
    let direct = ell()
        .placed([1.0; 3], &Orientation::yaw(90.0), [10.0, 2.0, -4.0])
        .unwrap();
    assert_eq!(mesh.positions, direct.positions);
    // Meshes that are not valid are not taken: the box, and the note stays.
    let mut measured = meshes();
    measured.get_mut(ASSET).unwrap().meshes[0]
        .mesh
        .indices
        .push(500);
    w.set_model_meshes(measured);
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
    let trouble = w.model_mesh_trouble(w.entity(id).unwrap()).unwrap();
    assert!(
        trouble.contains("has not handed over") || trouble.contains("bounding box"),
        "{trouble}"
    );
}

#[test]
fn a_model_written_auto_takes_its_asset_s_trimesh() {
    let mut w = world_with(ruin(ModelCollider::Auto), Vec::new()).unwrap();
    let id = w.entities().next().unwrap().id;
    assert_eq!(
        w.model_collider(w.entity(id).unwrap()),
        Some(&ModelCollider::Box)
    );
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
    w.set_model_defaults(BTreeMap::from([(
        ASSET.to_string(),
        ModelCollider::Trimesh,
    )]));
    assert_eq!(
        w.model_collider(w.entity(id).unwrap()),
        Some(&ModelCollider::Trimesh)
    );
    assert!(
        w.model_mesh_trouble(w.entity(id).unwrap()).is_some(),
        "the file says trimesh and no mesh was handed over"
    );
    w.set_model_meshes(meshes());
    assert!(matches!(parts(&w)[0].0, ModelPart::Mesh(_)));
    // What a mesh is made of keeps its material in the world.
    let users = w.material_users("stone");
    assert_eq!(users.model_parts, vec![(id, ASSET.to_string())]);
    assert!(w.material_users("wood").is_empty());
}

#[test]
fn a_model_with_a_body_is_refused_the_trimesh_collider() {
    let err = world_with(
        ruin(ModelCollider::Trimesh),
        vec![Component::Body(Body::default())],
    )
    .err()
    .map(|e| e.to_string())
    .expect("a body of a trimesh model is refused");
    assert!(
        err.contains("model.collider")
            && err.contains("trimesh")
            && err.contains("`convex`")
            && err.contains("body"),
        "{err}"
    );
    // With another collider the same model is a body of its box, as before.
    assert!(
        world_with(
            ruin(ModelCollider::Box),
            vec![Component::Body(Body::default())]
        )
        .is_ok()
    );
    // `auto` is the simulation's to know: the document takes it.
    assert!(
        world_with(
            ruin(ModelCollider::Auto),
            vec![Component::Body(Body::default())]
        )
        .is_ok()
    );
}

#[test]
fn a_mesh_with_too_many_triangles_is_not_taken() {
    let mut w = world_with(ruin(ModelCollider::Trimesh), Vec::new()).unwrap();
    // As many triangles as a collision mesh may hold, over three corners: taken.
    let full = TriMesh::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        (0..MAX_MESH_TRIANGLES).flat_map(|_| [0, 1, 2]).collect(),
    );
    assert!(full.is_valid());
    let mut measured = meshes();
    measured.get_mut(ASSET).unwrap().meshes[0].mesh = full;
    w.set_model_meshes(measured);
    assert!(matches!(parts(&w)[0].0, ModelPart::Mesh(_)));
    // One triangle more: left out whole, and the model is its bounding box, said.
    let mut measured = meshes();
    measured.get_mut(ASSET).unwrap().meshes[0].mesh = TriMesh::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        (0..MAX_MESH_TRIANGLES + 1)
            .flat_map(|_| [0, 1, 2])
            .collect(),
    );
    w.set_model_meshes(measured);
    assert!(matches!(parts(&w)[0].0, ModelPart::Box(_)));
    let trouble = w.model_mesh_trouble(w.entities().next().unwrap()).unwrap();
    assert!(trouble.contains("bounding box"), "{trouble}");
}
