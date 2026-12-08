//! The triangles of a model's collision meshes for the `trimesh` collider
//! (`ModelSummary::collider.meshes`: one per collision mesh, where its node places them), the
//! cap per mesh and per asset, and `asset.extras.gamecraft.collider: "trimesh"` as the
//! collider a model that says `auto` takes. The models are built in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::inspect;
use gamecraft_project::model::ColliderSource;
use gamecraft_world::ModelCollider;
use gamecraft_world::trimesh::{MAX_MESH_TRIANGLES, MAX_MODEL_TRIANGLES};
use serde_json::{Value, json};

/// A mesh of the file: its name, its positions, its indices when it has them (else each
/// three positions are a triangle), and its mode when it is not 4 (triangles).
struct Prim {
    name: String,
    positions: Vec<[f32; 3]>,
    indices: Option<Vec<u32>>,
    mode: Option<u16>,
}

/// A node of the file.
struct Nd {
    name: String,
    mesh: Option<usize>,
    translation: [f64; 3],
    scale: [f64; 3],
    extras: Value,
}

impl Nd {
    fn new(name: &str, mesh: Option<usize>) -> Nd {
        Nd {
            name: name.to_string(),
            mesh,
            translation: [0.0; 3],
            scale: [1.0; 3],
            extras: Value::Null,
        }
    }

    fn at(mut self, x: f64, y: f64, z: f64) -> Nd {
        self.translation = [x, y, z];
        self
    }

    fn scaled(mut self, s: [f64; 3]) -> Nd {
        self.scale = s;
        self
    }

    fn made_of(mut self, material: &str) -> Nd {
        self.extras = json!({"gamecraft": {"material": material}});
        self
    }
}

/// The GLB of the meshes, shown by the nodes `roots` stand for, with `asset_extras` on the
/// asset.
fn glb(prims: &[Prim], nodes: &[Nd], roots: &[usize], asset_extras: Value) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut meshes: Vec<Value> = Vec::new();
    for prim in prims {
        let offset = bin.len();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &prim.positions {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
                bin.extend_from_slice(&p[k].to_le_bytes());
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": views.len() - 1,
            "componentType": 5126,
            "count": prim.positions.len(),
            "type": "VEC3",
            "min": lo,
            "max": hi,
        }));
        let mut primitive = json!({"attributes": {"POSITION": accessors.len() - 1}});
        if let Some(indices) = &prim.indices {
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            let offset = bin.len();
            for i in indices {
                bin.extend_from_slice(&i.to_le_bytes());
            }
            views
                .push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
            accessors.push(json!({
                "bufferView": views.len() - 1,
                "componentType": 5125,
                "count": indices.len(),
                "type": "SCALAR",
            }));
            primitive["indices"] = json!(accessors.len() - 1);
        }
        if let Some(mode) = prim.mode {
            primitive["mode"] = json!(mode);
        }
        meshes.push(json!({"name": prim.name, "primitives": [primitive]}));
    }
    let nodes: Vec<Value> = nodes
        .iter()
        .map(|n| {
            let mut node = json!({"name": n.name, "translation": n.translation, "scale": n.scale});
            if let Some(mesh) = n.mesh {
                node["mesh"] = json!(mesh);
            }
            if !n.extras.is_null() {
                node["extras"] = n.extras.clone();
            }
            node
        })
        .collect();
    let mut doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": meshes,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    if !asset_extras.is_null() {
        doc["asset"]["extras"] = asset_extras;
    }
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

fn read(bytes: &[u8]) -> gamecraft_project::ModelSummary {
    inspect(bytes, &|_: &str| None).unwrap()
}

/// An L-shaped wall 3 m high: an arm 6 m along x, 2 m wide, and an arm 6 m along z, 2 m wide;
/// its eight outside faces, two triangles each, as 16 corners (two per triangle).
fn ell() -> Vec<[f32; 3]> {
    let h = 3.0f32;
    let quads: [[[f32; 3]; 4]; 8] = [
        [
            [0.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            [6.0, h, 0.0],
            [0.0, h, 0.0],
        ],
        [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 6.0],
            [0.0, h, 6.0],
            [0.0, h, 0.0],
        ],
        [
            [2.0, 0.0, 2.0],
            [6.0, 0.0, 2.0],
            [6.0, h, 2.0],
            [2.0, h, 2.0],
        ],
        [
            [2.0, 0.0, 2.0],
            [2.0, 0.0, 6.0],
            [2.0, h, 6.0],
            [2.0, h, 2.0],
        ],
        [
            [6.0, 0.0, 0.0],
            [6.0, 0.0, 2.0],
            [6.0, h, 2.0],
            [6.0, h, 0.0],
        ],
        [
            [0.0, 0.0, 6.0],
            [2.0, 0.0, 6.0],
            [2.0, h, 6.0],
            [0.0, h, 6.0],
        ],
        [[0.0, h, 0.0], [6.0, h, 0.0], [6.0, h, 2.0], [0.0, h, 2.0]],
        [[0.0, h, 0.0], [2.0, h, 0.0], [2.0, h, 6.0], [0.0, h, 6.0]],
    ];
    quads
        .iter()
        .flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d])
        .collect()
}

/// A quad 2 m by 2 m on the ground, indexed: four corners, two triangles.
fn quad() -> Prim {
    Prim {
        name: "Quad".into(),
        positions: vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 2.0],
            [0.0, 0.0, 2.0],
        ],
        indices: Some(vec![0, 1, 2, 0, 2, 3]),
        mode: None,
    }
}

#[test]
fn the_mesh_of_a_node_is_its_triangles_where_its_node_places_them() {
    let s = read(&glb(
        &[Prim {
            name: "WallMesh".into(),
            positions: ell(),
            indices: None,
            mode: None,
        }],
        &[Nd::new("Wall", Some(0))
            .at(10.0, 0.0, 0.0)
            .scaled([2.0, 1.0, 2.0])
            .made_of("stone")],
        &[0],
        Value::Null,
    ));
    assert_eq!(s.collider.source, ColliderSource::Meshes);
    assert_eq!(s.collider.parts.len(), 1);
    assert_eq!(s.collider.meshes.len(), 1, "{:?}", s.collider.mesh_notes);
    assert!(
        s.collider.mesh_notes.is_empty(),
        "{:?}",
        s.collider.mesh_notes
    );
    let mesh = &s.collider.meshes[0];
    assert_eq!(mesh.name, "Wall");
    assert_eq!(mesh.material.as_deref(), Some("stone"));
    assert!(mesh.mesh.is_valid());
    assert_eq!(mesh.mesh.triangle_count(), 16);
    assert_eq!(mesh.mesh.positions.len(), 16 * 3);
    // Where the node places them: 10 m along x, twice as wide.
    let b = mesh.mesh.bounds().unwrap();
    assert_eq!(b.min, [10.0, 0.0, 0.0]);
    assert_eq!(b.max, [22.0, 3.0, 12.0]);
    // Every corner is one the file has, placed.
    assert!(
        mesh.mesh
            .positions
            .iter()
            .all(|p| p[0] >= 10.0 && p[1] >= 0.0)
    );
    // The hulls of the same mesh are there too, as before.
    assert_eq!(s.collider.hulls.len(), 1);
    assert_eq!(s.default_collider, None);
}

#[test]
fn an_indexed_mesh_keeps_its_triangles_over_shared_corners() {
    let s = read(&glb(
        &[quad()],
        &[Nd::new("Floor", Some(0))],
        &[0],
        Value::Null,
    ));
    assert_eq!(s.collider.meshes.len(), 1, "{:?}", s.collider.mesh_notes);
    let mesh = &s.collider.meshes[0];
    assert_eq!(mesh.name, "Floor");
    assert_eq!(mesh.material, None);
    assert_eq!(mesh.mesh.positions.len(), 4);
    assert_eq!(mesh.mesh.indices, vec![0, 1, 2, 0, 2, 3]);
    assert_eq!(mesh.mesh.triangle_count(), 2);
}

#[test]
fn collider_nodes_give_the_meshes_and_the_drawn_meshes_do_not() {
    // A facade that is drawn (unit cubes, its own mesh) and a wall that only collides.
    let drawn = Prim {
        name: "FacadeMesh".into(),
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        indices: None,
        mode: None,
    };
    let wall = Prim {
        name: "WallMesh".into(),
        positions: ell(),
        indices: None,
        mode: None,
    };
    let s = read(&glb(
        &[drawn, wall],
        &[
            Nd::new("Facade", Some(0)),
            Nd::new("wall_collider", Some(1))
                .at(0.0, 0.0, 4.0)
                .made_of("brick"),
        ],
        &[0, 1],
        Value::Null,
    ));
    assert_eq!(s.collider.source, ColliderSource::Colliders);
    assert_eq!(s.collider.parts.len(), 1);
    assert_eq!(s.collider.meshes.len(), 1, "{:?}", s.collider.mesh_notes);
    let mesh = &s.collider.meshes[0];
    assert_eq!(mesh.name, "wall_collider");
    assert_eq!(mesh.material.as_deref(), Some("brick"));
    assert_eq!(mesh.mesh.triangle_count(), 16);
    let b = mesh.mesh.bounds().unwrap();
    assert_eq!(b.min, [0.0, 0.0, 4.0]);
    assert_eq!(b.max, [6.0, 3.0, 10.0]);
}

#[test]
fn a_mesh_over_the_cap_is_left_out_whole_and_said() {
    // A quad's two triangles, indexed `MAX_MESH_TRIANGLES + 1` times over two triangles: one
    // triangle over the cap.
    let mut indices = Vec::new();
    for _ in 0..(MAX_MESH_TRIANGLES / 2 + 1) {
        indices.extend([0, 1, 2, 0, 2, 3]);
    }
    let over = Prim {
        name: "HugeMesh".into(),
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        indices: Some(indices),
        mode: None,
    };
    let s = read(&glb(
        &[quad(), over],
        &[Nd::new("Floor", Some(0)), Nd::new("Huge", Some(1))],
        &[0, 1],
        Value::Null,
    ));
    assert_eq!(s.collider.meshes.len(), 1, "the quad is kept");
    assert_eq!(s.collider.meshes[0].name, "Floor");
    assert_eq!(
        s.collider.mesh_notes.len(),
        1,
        "{:?}",
        s.collider.mesh_notes
    );
    let note = &s.collider.mesh_notes[0];
    assert!(
        note.contains("`Huge`") && note.contains(&MAX_MESH_TRIANGLES.to_string()),
        "{note}"
    );
    // Exactly at the cap it is taken.
    let mut indices = Vec::new();
    for _ in 0..(MAX_MESH_TRIANGLES / 2) {
        indices.extend([0, 1, 2, 0, 2, 3]);
    }
    let at_cap = Prim {
        name: "BigMesh".into(),
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        indices: Some(indices),
        mode: None,
    };
    let s = read(&glb(
        &[at_cap.clone_as("BigMesh")],
        &[Nd::new("Big", Some(0))],
        &[0],
        Value::Null,
    ));
    assert!(
        s.collider.mesh_notes.is_empty(),
        "{:?}",
        s.collider.mesh_notes
    );
    assert_eq!(
        s.collider.meshes[0].mesh.triangle_count(),
        MAX_MESH_TRIANGLES
    );
}

impl Prim {
    /// The same mesh under another name.
    fn clone_as(&self, name: &str) -> Prim {
        Prim {
            name: name.into(),
            positions: self.positions.clone(),
            indices: self.indices.clone(),
            mode: self.mode,
        }
    }
}

#[test]
fn meshes_past_the_asset_s_cap_are_left_out_and_said() {
    // Five meshes of a fifth of the asset's cap each (all five together are five triangles
    // under it), then a step of five triangles: with the step the asset goes over, so the
    // step is left out and said, after the slabs.
    let per = MAX_MODEL_TRIANGLES / 5;
    let indices: Vec<u32> = std::iter::repeat_n([0, 1, 2], per).flatten().collect();
    let big = Prim {
        name: "SlabMesh".into(),
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0]],
        indices: Some(indices),
        mode: None,
    };
    let prims: Vec<Prim> = (0..5)
        .map(|i| big.clone_as(&format!("Slab{i}")))
        .chain([Prim {
            name: "StepMesh".into(),
            positions: (0..5)
                .flat_map(|i| {
                    let x = i as f32;
                    [[x, 1.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 1.0, 1.0]]
                })
                .collect(),
            indices: None,
            mode: None,
        }])
        .collect();
    let nodes: Vec<Nd> = (0..5)
        .map(|i| Nd::new(&format!("Slab{i}"), Some(i)))
        .chain([Nd::new("Step", Some(5))])
        .collect();
    let s = read(&glb(&prims, &nodes, &[0, 1, 2, 3, 4, 5], Value::Null));
    assert_eq!(s.collider.meshes.len(), 5, "{:?}", s.collider.mesh_notes);
    assert_eq!(s.collider.meshes[4].name, "Slab4");
    // The slabs are all there, the step is not: the total is under the cap.
    let total: usize = s
        .collider
        .meshes
        .iter()
        .map(|m| m.mesh.triangle_count())
        .sum();
    assert_eq!(total, 5 * per);
    assert_eq!(
        s.collider.mesh_notes.len(),
        1,
        "{:?}",
        s.collider.mesh_notes
    );
    assert!(
        s.collider.mesh_notes[0].contains("Step")
            && s.collider.mesh_notes[0].contains(&MAX_MODEL_TRIANGLES.to_string()),
        "{:?}",
        s.collider.mesh_notes
    );
}

#[test]
fn strips_and_fans_are_cut_into_triangles() {
    let strip = Prim {
        name: "Strip".into(),
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ],
        indices: None,
        mode: Some(5),
    };
    let s = read(&glb(
        &[strip],
        &[Nd::new("Strip", Some(0))],
        &[0],
        Value::Null,
    ));
    assert_eq!(s.collider.meshes.len(), 1, "{:?}", s.collider.mesh_notes);
    assert_eq!(s.collider.meshes[0].mesh.indices, vec![0, 1, 2, 2, 1, 3]);
    let fan = Prim {
        name: "Fan".into(),
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
        ],
        indices: None,
        mode: Some(6),
    };
    let s = read(&glb(&[fan], &[Nd::new("Fan", Some(0))], &[0], Value::Null));
    assert_eq!(s.collider.meshes[0].mesh.indices, vec![0, 1, 2, 0, 2, 3]);
    // Lines draw no triangles: a node of lines gives no mesh and no note, beside one with a
    // triangle, which gives one.
    let lines = Prim {
        name: "Lines".into(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        indices: None,
        mode: Some(1),
    };
    let triangle = Prim {
        name: "Floor".into(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        indices: None,
        mode: None,
    };
    let s = read(&glb(
        &[triangle, lines],
        &[Nd::new("Floor", Some(0)), Nd::new("Lines", Some(1))],
        &[0, 1],
        Value::Null,
    ));
    assert_eq!(s.collider.meshes.len(), 1, "{:?}", s.collider.mesh_notes);
    assert_eq!(s.collider.meshes[0].name, "Floor");
    assert!(
        s.collider.mesh_notes.is_empty(),
        "{:?}",
        s.collider.mesh_notes
    );
}

#[test]
fn a_file_may_declare_trimesh_as_its_default_collider() {
    let s = read(&glb(
        &[Prim {
            name: "RuinMesh".into(),
            positions: ell(),
            indices: None,
            mode: None,
        }],
        &[Nd::new("Ruin", Some(0))],
        &[0],
        json!({"gamecraft": {"collider": "trimesh"}}),
    ));
    assert_eq!(s.default_collider, Some(ModelCollider::Trimesh));
    assert_eq!(s.collider.meshes.len(), 1);
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    // What is not a collider is said, with `trimesh` among the nearest valid values.
    let s = read(&glb(
        &[Prim {
            name: "RuinMesh".into(),
            positions: ell(),
            indices: None,
            mode: None,
        }],
        &[Nd::new("Ruin", Some(0))],
        &[0],
        json!({"gamecraft": {"collider": "trimeshh"}}),
    ));
    assert_eq!(s.default_collider, None);
    let said = s
        .warnings()
        .iter()
        .find(|w| w.contains("is not a collider"))
        .cloned()
        .expect("said why");
    assert!(
        said.contains("`trimesh`") && said.contains("`convex`"),
        "{said}"
    );
    // The part the `mesh` collider has a box of is unchanged by the trimesh.
    assert_eq!(s.collider.parts.len(), 1, "{:?}", s.collider.parts);
}
