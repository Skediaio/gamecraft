//! The skins of a glTF model as the host reads them (`inspect`, `skin::read`): the joints, the
//! root and the inverse bind matrices of a skin; the bounding box and the collision parts of a
//! skinned primitive measured in the bind pose, where the transform of its node is not applied;
//! a socket under a joint with its frame in it; every hostile skin refused with its sentence and
//! measured as a rigid one; the animations listed; and a mutated file that never panics. The
//! models are built in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::model::open;
use gamecraft_project::skin::{self, MAX_JOINTS, Skeleton};
use gamecraft_project::textures::pack_glb;
use gamecraft_project::{inspect, lod};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ARMATURE: usize = 0;
const JOINT_A: usize = 1;
const JOINT_B: usize = 2;
const PLANK: usize = 3;

const U16: u32 = 5123;
const U32: u32 = 5125;
const F32: u32 = 5126;

/// A quarter turn about +Y, taking +x to -z: `[x, y, z, w]`.
const QUARTER_Y: [f64; 4] = [
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
];

/// The identity matrix, column-major.
fn identity() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

/// A translation, column-major.
fn moved(x: f64, y: f64, z: f64) -> [f64; 16] {
    let mut m = identity();
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

/// The corners of the plank, where the file has them.
const CORNERS: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [2.0, 0.0, 0.0],
    [2.0, 0.2, 0.0],
    [0.0, 0.2, 0.0],
    [0.0, 0.0, 0.1],
    [2.0, 0.0, 0.1],
    [2.0, 0.2, 0.1],
    [0.0, 0.2, 0.1],
];

/// The triangles of the plank over its eight corners.
const FACES: [usize; 36] = [
    0, 1, 5, 0, 5, 4, // bottom
    3, 7, 6, 3, 6, 2, // top
    0, 3, 2, 0, 2, 1, // front
    4, 5, 6, 4, 6, 7, // back
    0, 4, 7, 0, 7, 3, // left
    1, 2, 6, 1, 6, 5, // right
];

/// A glTF document in the making: its accessors appended to one binary buffer.
struct Doc {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    json: Value,
}

impl Doc {
    /// Appends the bytes of an accessor of `count` elements and gives its index.
    fn accessor(&mut self, component: u32, kind: &str, count: usize, bytes: &[u8]) -> usize {
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        self.views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": bytes.len(),
        }));
        self.accessors.push(json!({
            "bufferView": self.views.len() - 1,
            "componentType": component,
            "count": count,
            "type": kind,
        }));
        self.accessors.len() - 1
    }

    /// The GLB of the document.
    fn glb(&self) -> Vec<u8> {
        let mut json = self.json.clone();
        json["buffers"] = json!([{"byteLength": self.bin.len()}]);
        json["bufferViews"] = json!(self.views);
        json["accessors"] = json!(self.accessors);
        pack_glb(&serde_json::to_vec(&json).unwrap(), Some(&self.bin)).unwrap()
    }

    fn inspect(&self) -> Result<gamecraft_project::ModelSummary, String> {
        inspect(&self.glb(), &|_: &str| None)
    }

    /// The skins as [`skin::read`] gives them over the scene's walk.
    fn skeleton(&self) -> Skeleton {
        let bytes = self.glb();
        let (doc, blob) = open(&bytes).unwrap();
        let buffers: Vec<Option<Vec<u8>>> = vec![blob.clone()];
        let data = |b: gltf::Buffer| buffers.get(b.index()).and_then(|d| d.as_deref());
        let plan = lod::plan(&doc, gamecraft_project::model::split_glb(&bytes).unwrap().0);
        let visits = lod::walk(&doc, &plan).unwrap();
        skin::read(&doc, &visits, &data)
    }

    /// The same document with its skin taken out: the rigid twin of a skinned file.
    fn rigid(&self) -> Doc {
        let mut rigid = Doc {
            bin: self.bin.clone(),
            views: self.views.clone(),
            accessors: self.accessors.clone(),
            json: self.json.clone(),
        };
        for node in rigid.json["nodes"].as_array_mut().unwrap() {
            node.as_object_mut().unwrap().remove("skin");
        }
        rigid.json["skins"] = json!([]);
        rigid
    }
}

fn f32s(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn matrices(ms: &[[f64; 16]]) -> Vec<u8> {
    f32s(&ms.iter().flatten().map(|&v| v as f32).collect::<Vec<_>>())
}

fn close(
    a: impl IntoIterator<Item = f64>,
    b: impl IntoIterator<Item = f64>,
    tolerance: f64,
) -> bool {
    a.into_iter()
        .zip(b)
        .all(|(x, y)| (x - y).abs() <= tolerance)
}

/// The smallest box around points.
fn box_of(points: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in points {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

fn raw_corners() -> Vec<[f64; 3]> {
    CORNERS.iter().map(|c| c.map(f64::from)).collect()
}

/// A plank from the origin to (2, 0.2, 0.1): eight corners shared by twelve triangles. Its
/// vertices near x = 0 hang on joint A, those near x = 2 on joint B, by linear weights.
///
/// The nodes: `Armature` (the root of the scene) with `joint_a`, `joint_b` (moved 1 m up) and
/// `Plank` (the mesh, with the skin `PlankSkin` of joints A and B) below it. The inverse bind
/// matrices are the inverses of the joints' rest transforms: the bind pose is the rest pose.
/// Accessors: 0 POSITION, 1 JOINTS_0, 2 WEIGHTS_0, 3 indices, 4 the inverse bind matrices.
fn plank() -> Doc {
    let mut doc = Doc {
        bin: Vec::new(),
        views: Vec::new(),
        accessors: Vec::new(),
        json: json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [ARMATURE]}],
            "nodes": [
                {"name": "Armature", "children": [JOINT_A, JOINT_B, PLANK]},
                {"name": "joint_a"},
                {"name": "joint_b", "translation": [0.0, 1.0, 0.0]},
                {"name": "Plank", "mesh": 0, "skin": 0},
            ],
            "meshes": [{"primitives": [{
                "attributes": {"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2},
                "indices": 3,
            }]}],
            "skins": [{
                "name": "PlankSkin",
                "joints": [JOINT_A, JOINT_B],
                "inverseBindMatrices": 4,
            }],
            "animations": [],
        }),
    };
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    let mut positions = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    for c in CORNERS {
        for k in 0..3 {
            lo[k] = lo[k].min(c[k]);
            hi[k] = hi[k].max(c[k]);
        }
        positions.extend_from_slice(&c); // The share of joint B grows from 0 at x = 0 to 0.75 at x = 2: the far end hangs on
        // both joints.
        let b = 0.75 * c[0] / 2.0;
        joints.extend_from_slice(&[0, 1, 0, 0]);
        weights.extend_from_slice(&[1.0 - b, b, 0.0, 0.0]);
    }
    assert_eq!(doc.accessor(F32, "VEC3", 8, &f32s(&positions)), 0);
    doc.accessors[0]["min"] = json!(lo);
    doc.accessors[0]["max"] = json!(hi);
    assert_eq!(doc.accessor(U16, "VEC4", 8, &u16s(&joints)), 1);
    assert_eq!(doc.accessor(F32, "VEC4", 8, &f32s(&weights)), 2);
    let faces: Vec<u16> = FACES.iter().map(|&i| i as u16).collect();
    assert_eq!(doc.accessor(U16, "SCALAR", 36, &u16s(&faces)), 3);
    assert_eq!(
        doc.accessor(
            F32,
            "MAT4",
            2,
            &matrices(&[identity(), moved(0.0, -1.0, 0.0)])
        ),
        4
    );
    doc
}

#[test]
fn a_plank_bound_to_two_joints_reads_its_joints_root_and_matrices_and_measures_the_bind_pose() {
    let mut doc = plank();
    // Joint B is turned a quarter about +Y in the file, and the mesh was bound while the joint
    // still stood unturned (an identity inverse bind matrix): in the bind pose its share of
    // every vertex is turned with it.
    doc.json["nodes"][JOINT_B]["rotation"] = json!(QUARTER_Y);
    let at = doc.views[4]["byteOffset"].as_u64().unwrap() as usize;
    doc.bin[at..at + 128].copy_from_slice(&matrices(&[identity(), identity()]));

    // Hand-computed: the share of joint A stays, the share of joint B is turned a quarter
    // about +Y: (x, y, z) goes to (z, y, -x).
    let hand: Vec<[f64; 3]> = CORNERS
        .iter()
        .map(|c| {
            let (cx, cy, cz) = (f64::from(c[0]), f64::from(c[1]), f64::from(c[2]));
            let b = 0.75 * cx / 2.0;
            let a = 1.0 - b;
            // Joint B stands 1 m up: its share is turned and lifted.
            [a * cx + b * cz, cy + b, a * cz - b * cx]
        })
        .collect();
    let (lo, hi) = box_of(&hand);
    let s = doc.inspect().unwrap();
    assert!(
        close(s.bounds.min, lo, 1e-5) && close(s.bounds.max, hi, 1e-5),
        "{:?} against {lo:?} {hi:?}",
        (s.bounds.min, s.bounds.max)
    );
    assert!(
        close(s.bounds.min, [0.0, 0.0, -1.5], 1e-5),
        "{:?}",
        s.bounds
    );
    assert!(
        close(s.bounds.max, [0.575, 0.95, 0.1], 1e-5),
        "{:?}",
        s.bounds
    );
    // The part of the `mesh` collider is measured in the bind pose too.
    assert_eq!(s.collider.parts.len(), 1);
    assert!(close(
        s.collider.parts[0].center,
        [0.2875, 0.475, -0.7],
        1e-5
    ));
    assert!(close(s.collider.parts[0].half, [0.2875, 0.475, 0.8], 1e-5));

    let skeleton = doc.skeleton();
    assert!(skeleton.warnings.is_empty(), "{:?}", skeleton.warnings);
    assert!(skeleton.refused.is_empty(), "{:?}", skeleton.refused);
    let skin = &skeleton.skins[0];
    assert_eq!(skin.name.as_deref(), Some("PlankSkin"));
    assert_eq!(skin.joints, vec![JOINT_A, JOINT_B]);
    assert_eq!(skin.root, Some(ARMATURE), "the joints' common ancestor");
    assert_eq!(skin.depth, 1);
    assert_eq!(skin.inverse_bind, vec![identity(), identity()]);
    assert!(!skin.bind_is_rest());
    // The joints and weights as the file gives them, heaviest first.
    let (_, vertices) = skeleton.vertices_of(PLANK, 0).unwrap();
    assert_eq!(
        vertices.joints[0],
        [0, 0, 0, 0],
        "x = 0 hangs on joint A alone"
    );
    assert!((vertices.weights[0][0] - 1.0).abs() < 1e-9);
    assert_eq!(vertices.joints[1], [1, 0, 0, 0], "heaviest first");
    assert!(
        (vertices.weights[1][0] - 0.75).abs() < 1e-9,
        "{:?}",
        vertices.weights[1]
    );
    assert!(
        (vertices.weights[1][1] - 0.25).abs() < 1e-9,
        "{:?}",
        vertices.weights[1]
    );
    assert_eq!(vertices.influences, 2);
    assert_eq!(skeleton.influences, 2);
    let points: Vec<[f64; 3]> = skeleton.points_of(PLANK, 0, &CORNERS).unwrap().collect();
    for (p, h) in points.iter().zip(&hand) {
        assert!(close(*p, *h, 1e-5), "{p:?} against {h:?}");
    }

    // What the summary shows (`asset.list`).
    let summary = s.skeleton.as_ref().unwrap();
    assert_eq!(summary.joints, 2);
    assert_eq!(summary.root.as_deref(), Some("Armature"));
    assert_eq!(
        summary.names,
        vec!["joint_a".to_string(), "joint_b".to_string()]
    );
    assert_eq!(summary.depth, 1);
    assert_eq!(summary.influences, 2);
    assert!(!summary.bind_is_rest);
    assert_eq!(summary.skins.len(), 1);
    assert_eq!(summary.skins[0].name.as_deref(), Some("PlankSkin"));
    assert_eq!(summary.skins[0].joints, 2);
    assert_eq!(summary.skins[0].root.as_deref(), Some("Armature"));
    assert!(summary.skins[0].refused.is_none());

    // A declared `skeleton` that is above every joint is the root as it is.
    doc.json["skins"][0]["skeleton"] = json!(ARMATURE);
    assert_eq!(doc.skeleton().skins[0].root, Some(ARMATURE));
}

#[test]
fn the_usual_export_binds_in_the_rest_pose() {
    let s = plank().inspect().unwrap();
    let (lo, hi) = box_of(&raw_corners());
    assert_eq!(
        (s.bounds.min, s.bounds.max),
        (lo, hi),
        "the raw positions, to the bit"
    );
    assert!(s.skeleton.as_ref().unwrap().bind_is_rest);
    assert_eq!(s.skeleton.as_ref().unwrap().joints, 2);
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    // The usual export measures as the same file without its skin.
    let bare = plank().rigid().inspect().unwrap();
    assert_eq!(
        (s.triangles, s.bounds, s.collider),
        (bare.triangles, bare.bounds, bare.collider)
    );
    assert!(bare.skeleton.is_none());
}

#[test]
fn the_transform_of_a_skinned_node_is_not_applied_where_a_rigid_one_s_is() {
    let mut doc = plank();
    doc.json["nodes"][PLANK]["translation"] = json!([10.0, 5.0, 0.0]);
    let s = doc.inspect().unwrap();
    // The bind pose ignores where the node stands.
    let (lo, hi) = box_of(&raw_corners());
    let skeleton = doc.skeleton();
    assert_eq!(
        (s.bounds.min, s.bounds.max),
        (lo, hi),
        "{:?} skeleton {:?} warnings {:?} vertices {:?}",
        s.bounds,
        s.skeleton,
        s.warnings(),
        skeleton
            .vertices_of(PLANK, 0)
            .map(|(_, v)| (v.joints.clone(), v.weights.clone()))
    );
    // The same node without a skin: the rigid model is moved.
    let rigid = doc.rigid();
    let s = rigid.inspect().unwrap();
    assert!(
        close(s.bounds.min, [10.0, 5.0, 0.0], 1e-6),
        "{:?}",
        s.bounds
    );
    assert!(
        close(s.bounds.max, [12.0, 5.2, 0.1], 1e-6),
        "{:?}",
        s.bounds
    );
}

/// A file whose skin is refused: the sentence is in the summary and in the model's warnings,
/// and the model measures as the rigid twin of it. Gives the skin's entry of the summary.
fn refused(doc: &Doc, declared: usize, said: &str) -> gamecraft_project::SkinSummary {
    let s = doc.inspect().unwrap();
    let summary = s.skeleton.as_ref().expect("the file has skins");
    assert_eq!(summary.skins.len(), 1, "{summary:?}");
    let skin = &summary.skins[0];
    let why = skin
        .refused
        .as_deref()
        .unwrap_or_else(|| panic!("{skin:?}"));
    assert!(why.contains(said), "{why}");
    assert!(why.starts_with("skin 0 (`PlankSkin`) is refused"), "{why}");
    assert!(
        s.warnings().iter().any(|w| w.contains(said)),
        "{:?}",
        s.warnings()
    );
    assert_eq!(summary.joints, 0, "nothing of it is read");
    assert!(summary.names.is_empty());
    assert!(!summary.bind_is_rest);
    assert_eq!(
        skin.joints, declared,
        "what the file declares is still said"
    );
    assert!(skin.root.is_none());
    assert_eq!(skin.depth, 0);
    // Measured as the rigid file, and no skin is read.
    let bare = doc.rigid().inspect().unwrap();
    assert_eq!(
        (s.triangles, s.bounds, s.collider),
        (bare.triangles, bare.bounds, bare.collider)
    );
    assert!(doc.skeleton().skins.is_empty());
    skin.clone()
}

#[test]
fn a_joint_index_the_skin_does_not_have_refuses_the_skin() {
    let mut doc = plank();
    let at = doc.views[1]["byteOffset"].as_u64().unwrap() as usize;
    // The joints of the first vertex: [5, 1, 0, 0].
    doc.bin[at..at + 2].copy_from_slice(&5u16.to_le_bytes());
    refused(
        &doc,
        2,
        "its `JOINTS_0` names joint 5 of vertex 0 where the skin has 2 joints (0 to 1)",
    );
}

#[test]
fn an_inverse_bind_matrix_accessor_of_another_count_or_type_refuses_the_skin() {
    // One matrix for two joints.
    let mut doc = plank();
    doc.accessors[4]["count"] = json!(1);
    refused(
        &doc,
        2,
        "its inverse bind matrix accessor 4 holds 1 matrices where the skin has 2 joints; a \
         skin has one per joint",
    );
    // Not MAT4.
    let mut doc = plank();
    doc.accessors[4]["type"] = json!("VEC4");
    refused(
        &doc,
        2,
        "the inverse bind matrix accessor 4 is Vec4 of F32, which is not allowed here",
    );
    // Not F32.
    let mut doc = plank();
    doc.accessors[4]["componentType"] = json!(U16);
    refused(
        &doc,
        2,
        "the inverse bind matrix accessor 4 is Mat4 of U16, which is not allowed here",
    );
    // Not finite.
    let mut doc = plank();
    let at = doc.views[4]["byteOffset"].as_u64().unwrap() as usize;
    doc.bin[at..at + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    refused(
        &doc,
        2,
        "the inverse bind matrix of its joint 0 (node 1 (`joint_a`)) is not made of finite \
         numbers",
    );
}

#[test]
fn weights_that_are_not_finite_or_sets_that_do_not_match_refuse_the_skin() {
    // A weight that is NaN.
    let mut doc = plank();
    let at = doc.views[2]["byteOffset"].as_u64().unwrap() as usize + 4;
    doc.bin[at..at + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    refused(
        &doc,
        2,
        "its `WEIGHTS_0` of vertex 0 is not a finite number",
    );
    // JOINTS_0 without WEIGHTS_0.
    let mut doc = plank();
    let attrs = doc.json["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap();
    attrs.remove("WEIGHTS_0");
    refused(
        &doc,
        2,
        "a primitive has `JOINTS_0` without `WEIGHTS_0`; give each vertex both",
    );
    // WEIGHTS_0 without JOINTS_0.
    let mut doc = plank();
    let attrs = doc.json["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap();
    attrs.remove("JOINTS_0");
    refused(
        &doc,
        2,
        "a primitive has `WEIGHTS_0` without `JOINTS_0`; give each vertex both",
    );
    // A set of another length than the positions.
    let mut doc = plank();
    doc.accessors[1]["count"] = json!(7);
    refused(
        &doc,
        2,
        "the JOINTS_0 accessor 1 holds 7 elements where the primitive has 8 vertices; one per \
         vertex",
    );
    // Joints and weights of a type or shape the format does not allow.
    let mut doc = plank();
    doc.accessors[1]["componentType"] = json!(F32);
    refused(
        &doc,
        2,
        "the JOINTS_0 accessor 1 is Vec4 of F32, which is not allowed here",
    );
    let mut doc = plank();
    doc.accessors[2]["type"] = json!("VEC3");
    refused(
        &doc,
        2,
        "the WEIGHTS_0 accessor 2 is Vec3 of F32, which is not allowed here",
    );
    let mut doc = plank();
    doc.accessors[2]["componentType"] = json!(U32);
    refused(
        &doc,
        2,
        "the WEIGHTS_0 accessor 2 is Vec4 of U32, which is not allowed here",
    );
}

#[test]
fn more_joints_than_a_palette_holds_refuse_the_skin() {
    // Joints `joint_a` and 256 more (nodes 4 to 257, without names): one too many.
    let mut doc = plank();
    let extra: Vec<Value> = (4..=MAX_JOINTS + 1)
        .map(|i| json!({"name": "", "translation": [0.0, i as f64, 0.0]}))
        .collect();
    let mut nodes = doc.json["nodes"].as_array().unwrap().clone();
    nodes.extend(extra);
    doc.json["nodes"] = json!(nodes);
    doc.json["skins"][0]["joints"] = json!((JOINT_A..=MAX_JOINTS + 1).collect::<Vec<_>>());
    doc.json["skins"][0]
        .as_object_mut()
        .unwrap()
        .remove("inverseBindMatrices");
    refused(
        &doc,
        257,
        "it has 257 joints, more than the 256 a skin may have",
    );
    // Exactly the most is read; the unnamed joints are said.
    doc.json["skins"][0]["joints"] = json!((JOINT_A..=MAX_JOINTS).collect::<Vec<_>>());
    let s = doc.inspect().unwrap();
    let summary = s.skeleton.as_ref().unwrap();
    assert_eq!((summary.joints, summary.names.len()), (MAX_JOINTS, 64));
    assert!(summary.skins[0].refused.is_none()); // Joint B is moved and the file gives no matrices: the bind pose is not the rest pose.
    assert!(!summary.bind_is_rest);
    assert!(
        s.warnings()
            .iter()
            .any(|w| w.contains("253 of the model's joints have no name (`node 4`, `node 5`")),
        "{:?}",
        s.warnings()
    );
}

#[test]
fn a_chain_of_joints_that_loops_refuses_the_skin() {
    let mut doc = plank();
    // Two joints outside the scene, each the parent of the other.
    let mut nodes = doc.json["nodes"].as_array().unwrap().clone();
    nodes.push(json!({"name": "lost_a", "children": [5]}));
    nodes.push(json!({"name": "lost_b", "children": [4]}));
    doc.json["nodes"] = json!(nodes);
    doc.json["skins"][0]["joints"] = json!([4, 5]);
    doc.json["skins"][0]
        .as_object_mut()
        .unwrap()
        .remove("inverseBindMatrices");
    refused(&doc, 2, "its joint node 4 lies in a loop of the node tree");
}

#[test]
fn a_skeleton_that_is_not_above_every_joint_is_a_sentence_and_the_common_ancestor_is_the_root() {
    let mut doc = plank();
    doc.json["skins"][0]["skeleton"] = json!(JOINT_A);
    let s = doc.inspect().unwrap();
    let said = "skin 0 (`PlankSkin`): its `skeleton` names node 1 (`joint_a`), which is not \
                above every joint; its joints' common ancestor, node 0 (`Armature`), is the root";
    assert!(
        s.warnings().iter().any(|w| w.contains(said)),
        "{:?}",
        s.warnings()
    );
    assert_eq!(doc.skeleton().skins[0].root, Some(ARMATURE));
    assert_eq!(
        s.skeleton.as_ref().unwrap().skins[0].root.as_deref(),
        Some("Armature")
    );
}

#[test]
fn a_vertex_without_a_weight_goes_to_joint_zero_and_a_negative_weight_is_clamped() {
    let mut doc = plank();
    let at = doc.views[2]["byteOffset"].as_u64().unwrap() as usize;
    // Vertex 0: no weight at all. Vertex 1: a negative one for joint A, 2 for joint B.
    doc.bin[at..at + 16].copy_from_slice(&f32s(&[0.0, 0.0, 0.0, 0.0]));
    doc.bin[at + 16..at + 32].copy_from_slice(&f32s(&[-1.0, 2.0, 0.0, 0.0]));
    let skeleton = doc.skeleton();
    assert!(skeleton.warnings.is_empty(), "{:?}", skeleton.warnings);
    assert!(skeleton.refused.is_empty(), "{:?}", skeleton.refused);
    let (_, vertices) = skeleton.vertices_of(PLANK, 0).unwrap();
    assert_eq!(vertices.joints[0], [0, 0, 0, 0]);
    assert_eq!(vertices.weights[0], [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(vertices.joints[1], [1, 0, 0, 0]);
    assert_eq!(vertices.weights[1], [1.0, 0.0, 0.0, 0.0]);
    // Vertex 0 (at the origin) is measured where joint A puts it: nowhere else.
    let s = doc.inspect().unwrap();
    assert!(close(s.bounds.min, [0.0, 0.0, 0.0], 1e-9), "{:?}", s.bounds);
}

#[test]
fn several_sets_are_folded_into_the_four_heaviest_influences() {
    let mut doc = plank();
    // A second set with four influences of its own for the first four vertices: joint B and
    // joint A twice each.
    let mut joints1 = Vec::new();
    let mut weights1 = Vec::new();
    for v in 0..8 {
        joints1.extend_from_slice(&[1u16, 0, 1, 0]);
        let extra = if v < 4 { 0.1f32 } else { 0.0 };
        weights1.extend_from_slice(&[extra, extra / 2.0, extra / 4.0, extra / 4.0]);
    }
    let set = doc.accessor(U16, "VEC4", 8, &u16s(&joints1));
    let set_w = doc.accessor(F32, "VEC4", 8, &f32s(&weights1));
    let attrs = doc.json["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap();
    attrs.insert("JOINTS_1".into(), json!(set));
    attrs.insert("WEIGHTS_1".into(), json!(set_w));
    let skeleton = doc.skeleton();
    assert!(skeleton.refused.is_empty(), "{:?}", skeleton.refused);
    let (_, vertices) = skeleton.vertices_of(PLANK, 0).unwrap();
    // Vertex 0 hangs on joint A with 1.0 and gets the second set's four: five influences,
    // of which the four heaviest are kept (the first of two equal ones), heaviest first, and
    // renormalised.
    assert_eq!(vertices.joints[0], [0, 1, 0, 1]);
    let want = [1.0, 0.1, 0.05, 0.025];
    for (got, w) in vertices.weights[0].iter().zip(want) {
        assert!((got - w / 1.175).abs() < 1e-7, "{:?}", vertices.weights[0]);
    }
    // Vertices 1 to 3 hang on both joints and get the second set's four: six.
    assert_eq!(
        vertices.influences, 6,
        "what the file gives, before the fold"
    );
    // A vertex at the far end, beyond the second set's reach, hangs on both joints and no
    // more.
    assert_eq!(vertices.joints[5], [1, 0, 0, 0]);
    assert!((vertices.weights[5][0] - 0.75).abs() < 1e-9);
    assert!((vertices.weights[5][1] - 0.25).abs() < 1e-9);
    assert_eq!(skeleton.influences, 6);
    assert_eq!(doc.inspect().unwrap().skeleton.unwrap().influences, 6);
}

#[test]
fn a_socket_under_a_joint_says_so_with_its_frame_in_it() {
    let mut doc = plank();
    // Joints: `joint_a` (1) with an unnamed joint below it (7, 1 m down), `joint_b` (2) turned
    // a quarter about +Y. Sockets: `socket_hand` (4) 0.5 m along the plank under joint B,
    // `socket_rail` (5) outside the skeleton, `socket_sole` (6) under the unnamed joint.
    doc.json["nodes"][JOINT_B]["rotation"] = json!(QUARTER_Y);
    let nodes = json!([
        {"name": "Armature", "children": [JOINT_A, JOINT_B, PLANK, 5]},
        {"name": "joint_a", "children": [7]},
        {"name": "joint_b", "rotation": QUARTER_Y, "children": [4]},
        {"name": "Plank", "mesh": 0, "skin": 0},
        {"name": "socket_hand", "translation": [0.5, 0.0, 0.0]},
        {"name": "socket_rail", "translation": [0.0, 0.0, 1.0]},
        {"name": "socket_sole"},
        {"translation": [0.0, -1.0, 0.0], "children": [6]},
    ]);
    doc.json["nodes"] = nodes;
    doc.json["skins"][0]["joints"] = json!([JOINT_A, JOINT_B, 7]);
    let ibm = doc.accessor(
        F32,
        "MAT4",
        3,
        &matrices(&[identity(), identity(), moved(0.0, 1.0, 0.0)]),
    );
    doc.json["skins"][0]["inverseBindMatrices"] = json!(ibm);

    let s = doc.inspect().unwrap();
    let hand = &s.sockets["hand"];
    assert_eq!(hand.joint.as_deref(), Some("joint_b"));
    assert!(
        close(hand.position, [0.0, 0.0, -0.5], 1e-6),
        "{:?}",
        hand.position
    );
    assert!(
        close(hand.local.position, [0.5, 0.0, 0.0], 1e-6),
        "{:?}",
        hand.local
    );
    assert!(
        close(hand.local.rotation, [0.0, 0.0, 0.0, 1.0], 1e-6),
        "{:?}",
        hand.local
    );
    // The rail lies outside the skeleton.
    let rail = &s.sockets["rail"];
    assert!(rail.joint.is_none());
    assert_eq!(rail.local, gamecraft_world::LocalFrame::IDENTITY);
    // The sole lies under a joint without a name: said, and no joint.
    assert!(s.sockets["sole"].joint.is_none());
    let said = "node 6 (`socket_sole`): the socket lies under joint node 7, which has no name; \
                name the joint; the socket keeps its place in the model and follows no joint";
    assert!(
        s.warnings().iter().any(|w| w.contains(said)),
        "{:?}",
        s.warnings()
    );
    // The depth counts the levels of joints.
    let summary = s.skeleton.as_ref().unwrap();
    assert_eq!((summary.depth, summary.skins[0].depth), (2, 2));
    assert_eq!(summary.root.as_deref(), Some("Armature"));
    assert_eq!(summary.names, vec!["joint_a", "joint_b", "node 7"]);
}

#[test]
fn a_socket_of_a_model_without_skins_follows_no_joint() {
    let mut doc = plank();
    let mut nodes = doc.json["nodes"].as_array().unwrap().clone();
    nodes.push(json!({"name": "socket_rail", "translation": [0.0, 0.0, 1.0]}));
    nodes[ARMATURE]["children"] = json!([JOINT_A, JOINT_B, PLANK, 4]);
    doc.json["nodes"] = json!(nodes);
    let s = doc.rigid().inspect().unwrap();
    assert!(s.skeleton.is_none());
    assert!(s.sockets["rail"].joint.is_none());
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
}

#[test]
fn a_primitive_of_a_skinned_node_without_joints_is_rigid() {
    let mut doc = plank();
    doc.json["nodes"][PLANK]["translation"] = json!([10.0, 0.0, 0.0]);
    let attrs = doc.json["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap();
    attrs.remove("JOINTS_0");
    attrs.remove("WEIGHTS_0");
    let s = doc.inspect().unwrap();
    assert!(
        close(s.bounds.min, [10.0, 0.0, 0.0], 1e-9),
        "{:?}",
        s.bounds
    );
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    assert!(s.skeleton.as_ref().unwrap().skins[0].refused.is_none());
}

#[test]
fn the_animations_of_the_file_are_listed_with_the_joints_they_move() {
    let mut doc = plank();
    // `walk`: one channel moving joint B, keys at 0 s and 1.5 s. `broken`: a time accessor
    // that is not floats. A third one without a name, two channels on one joint.
    let t1 = doc.accessor(F32, "SCALAR", 2, &f32s(&[0.0, 1.5]));
    let v1 = doc.accessor(F32, "VEC3", 2, &f32s(&[0.0, 1.0, 0.0, 0.0, 1.2, 0.0]));
    let t2 = doc.accessor(U16, "SCALAR", 2, &u16s(&[0, 1]));
    let v2 = doc.accessor(F32, "VEC3", 2, &f32s(&[0.0; 6]));
    let t3 = doc.accessor(F32, "SCALAR", 1, &f32s(&[2.25]));
    let v3 = doc.accessor(F32, "VEC3", 1, &f32s(&[0.0; 3]));
    doc.json["animations"] = json!([
        {
            "name": "walk",
            "channels": [{"sampler": 0, "target": {"node": JOINT_B, "path": "translation"}}],
            "samplers": [{"input": t1, "output": v1, "interpolation": "LINEAR"}]
        },
        {
            "name": "broken",
            "channels": [{"sampler": 0, "target": {"node": PLANK, "path": "translation"}}],
            "samplers": [{"input": t2, "output": v2}]
        },
        {
            "channels": [
                {"sampler": 0, "target": {"node": JOINT_A, "path": "rotation"}},
                {"sampler": 1, "target": {"node": JOINT_A, "path": "scale"}}
            ],
            "samplers": [
                {"input": t1, "output": v1},
                {"input": t3, "output": v3}
            ]
        }
    ]);
    let s = doc.inspect().unwrap();
    let a = &s.animations;
    assert_eq!(a.len(), 3);
    assert_eq!(a[0].name, "walk");
    assert!((a[0].duration_s - 1.5).abs() < 1e-9);
    assert_eq!((a[0].channels, a[0].joints), (1, 1));
    assert_eq!(a[1].name, "broken");
    assert_eq!(a[1].duration_s, 0.0, "its time accessor cannot be read");
    assert_eq!(
        (a[1].channels, a[1].joints),
        (1, 0),
        "the plank is no joint"
    );
    assert_eq!(a[2].name, "animation 2");
    assert!((a[2].duration_s - 2.25).abs() < 1e-9);
    assert_eq!(
        (a[2].channels, a[2].joints),
        (2, 1),
        "two channels, one joint"
    );
    // A file without animations lists none.
    assert!(plank().inspect().unwrap().animations.is_empty());
}

/// Whether a clip was made to loop is part of its listing (`extras.gamecraft.loop`, by the
/// name the listing gives the clip: a clip without a name is `animation <index>`, as
/// everywhere): the host hands it to the engine as the clip's make, and `anim.play` loops a
/// clip by it when `loop` is left out.
#[test]
fn a_clip_the_file_says_loops_is_listed_as_made_to_loop() {
    let mut doc = plank();
    let t1 = doc.accessor(F32, "SCALAR", 2, &f32s(&[0.0, 1.5]));
    let v1 = doc.accessor(F32, "VEC3", 2, &f32s(&[0.0, 1.0, 0.0, 0.0, 1.2, 0.0]));
    doc.json["animations"] = json!([
        {
            "name": "walk",
            "extras": {"gamecraft": {"loop": true}},
            "channels": [{"sampler": 0, "target": {"node": JOINT_B, "path": "translation"}}],
            "samplers": [{"input": t1, "output": v1, "interpolation": "LINEAR"}]
        },
        {
            "name": "nod",
            "extras": {"gamecraft": {"loop": "yes"}},
            "channels": [{"sampler": 0, "target": {"node": JOINT_B, "path": "translation"}}],
            "samplers": [{"input": t1, "output": v1, "interpolation": "LINEAR"}]
        },
        {
            "extras": {"gamecraft": {"loop": true}},
            "channels": [{"sampler": 0, "target": {"node": JOINT_B, "path": "translation"}}],
            "samplers": [{"input": t1, "output": v1, "interpolation": "LINEAR"}]
        }
    ]);
    let a = doc.inspect().unwrap().animations;
    let made: Vec<(&str, bool)> = a.iter().map(|c| (c.name.as_str(), c.looped)).collect();
    assert_eq!(
        made,
        [("walk", true), ("nod", false), ("animation 2", true)],
        "a clip without a name is declared by the name the listing gives it"
    );
}

/// What the file says of its clips and of a skin's joint names in `extras.gamecraft` is read
/// from its JSON: a clip's speed (a number above 0), whether it loops and how long it blends
/// (a number above 0), each by the clip's name; a skin's name map from canonical names to the
/// file's. A value of another kind is as good as one that is absent, and a file without them
/// says nothing.
#[test]
fn the_extras_of_the_clips_and_of_a_skin_s_names_are_read() {
    let json = br#"{"animations": [
        {"name": "walk", "extras": {"gamecraft": {"speed_mps": 1.6, "loop": true, "blend_s": 0.3}}},
        {"name": " ", "extras": {"gamecraft": {"speed_mps": -1, "loop": "yes", "blend_s": -2}}},
        {}],
        "skins": [{"name": "Armature", "extras": {"gamecraft": {"humanoid":
            {"pelvis": "Hips", "thigh_l": 7, "head": ""}}}}]}"#;
    let said = skin::clip_extras(json);
    assert_eq!(said.len(), 3, "{said:?}");
    assert_eq!(
        said[0],
        (
            "walk".to_string(),
            skin::ClipExtras {
                speed_mps: Some(1.6),
                looped: Some(true),
                blend_s: Some(0.3),
                get_up: skin::Moments::default(),
            }
        )
    );
    assert_eq!(said[1].0, "animation 1", "a clip without a name");
    assert_eq!(
        said[1].1,
        skin::ClipExtras::default(),
        "wrong kinds are absent"
    );
    assert_eq!(said[2].0, "animation 2");
    let names = skin::name_map(json, 0);
    assert_eq!(
        names,
        [("pelvis".to_string(), "Hips".to_string())]
            .into_iter()
            .collect::<BTreeMap<_, _>>()
    );
    assert!(skin::name_map(json, 1).is_empty(), "no such skin");
    assert!(skin::name_map(b"not json", 0).is_empty());
    assert!(skin::clip_extras(b"not json").is_empty());
}

/// The moments of a get-up clip are read from a clip's `extras.gamecraft`
/// (`docs/design/animation.md`, *Down and alive, and getting up*): from when it may be cut
/// short (`interruptible_s`) and from when the body bears its own weight again
/// (`weight_bearing_s`), seconds from the clip's start. A value of another kind, or one below
/// 0, is as good as one that is absent; which clips are get-ups is by their name
/// (`skin::get_up_clip`), not by whether they carry the numbers.
#[test]
fn the_moments_of_a_get_up_clip_are_read_from_its_extras() {
    let json = br#"{"animations": [
        {"name": "get_up", "extras": {"gamecraft": {"interruptible_s": 0.9, "weight_bearing_s": 1.4}}},
        {"name": "get_up_supine", "extras": {"gamecraft": {"interruptible_s": -1, "weight_bearing_s": "late"}}},
        {"name": "walk", "extras": {"gamecraft": {"interruptible_s": 0.5}}},
        {}]}"#;
    let said = skin::clip_extras(json);
    assert_eq!(said.len(), 4, "{said:?}");
    assert_eq!(
        said[0].1.get_up,
        skin::Moments {
            interruptible_s: Some(0.9),
            weight_bearing_s: Some(1.4),
        }
    );
    assert_eq!(
        said[1].1.get_up,
        skin::Moments::default(),
        "wrong kinds and negative numbers are absent"
    );
    assert_eq!(
        said[2].1.get_up,
        skin::Moments {
            interruptible_s: Some(0.5),
            weight_bearing_s: None,
        },
        "read by the clip whatever its name"
    );
    assert_eq!(said[3].1.get_up, skin::Moments::default());
    // Which clips are get-ups is by name.
    assert_eq!(
        ["get_up", "get_up_supine", "walk", "GET_UP"].map(skin::get_up_clip),
        [
            Some(skin::Lying::Prone),
            Some(skin::Lying::Supine),
            None,
            None
        ]
    );
}

/// `asset.list` says of a clip whether it is a get-up and what its file says of it: the
/// posture it starts from (`from`: `prone` or `supine`) and its two moments, null where the
/// file says nothing; a clip of another name is no get-up, whatever numbers it carries.
#[test]
fn a_get_up_clip_is_listed_with_its_posture_and_its_moments() {
    let mut doc = plank();
    let t1 = doc.accessor(F32, "SCALAR", 2, &f32s(&[0.0, 1.5]));
    let v1 = doc.accessor(F32, "VEC3", 2, &f32s(&[0.0, 1.0, 0.0, 0.0, 1.2, 0.0]));
    let clip = |name: Value, extras: Value| {
        json!({
            "name": name,
            "extras": {"gamecraft": extras},
            "channels": [{"sampler": 0, "target": {"node": JOINT_B, "path": "translation"}}],
            "samplers": [{"input": t1, "output": v1, "interpolation": "LINEAR"}]
        })
    };
    doc.json["animations"] = json!([
        clip(
            json!("get_up"),
            json!({"interruptible_s": 0.9, "weight_bearing_s": 1.4})
        ),
        clip(json!("get_up_supine"), json!({"weight_bearing_s": 2})),
        clip(
            json!("walk"),
            json!({"interruptible_s": 0.5, "weight_bearing_s": 0.6})
        ),
    ]);
    let a = doc.inspect().unwrap().animations;
    let said = |i: usize| a[i].get_up.map(|g| g.to_json());
    assert_eq!(
        said(0),
        Some(json!({"from": "prone", "interruptible_s": 0.9, "weight_bearing_s": 1.4}))
    );
    assert_eq!(
        said(1),
        Some(json!({"from": "supine", "interruptible_s": null, "weight_bearing_s": 2.0}))
    );
    assert_eq!(said(2), None, "a clip of another name is no get-up");
    // A get-up whose numbers are of the wrong kind or below 0 is still a get-up: it says
    // nothing of them.
    doc.json["animations"] = json!([clip(
        json!("get_up_supine"),
        json!({"interruptible_s": "soon", "weight_bearing_s": -3})
    )]);
    let a = doc.inspect().unwrap().animations;
    assert_eq!(
        a[0].get_up.map(|g| g.to_json()),
        Some(json!({"from": "supine", "interruptible_s": null, "weight_bearing_s": null}))
    );
}

#[test]
fn a_mutated_file_never_panics() {
    let good = plank().glb();
    for cut in [0, 1, 12, 20, 21, good.len() / 2, good.len() - 1] {
        let _ = inspect(&good[..cut], &|_: &str| None);
    }
    // Every byte in turn, at a stride: flipped, and zeroed.
    let stride = (good.len() / 300).max(1);
    for at in (0..good.len()).step_by(stride) {
        let mut bad = good.clone();
        bad[at] ^= 0xff;
        let _ = inspect(&bad, &|_: &str| None);
        bad[at] = 0;
        let _ = inspect(&bad, &|_: &str| None);
    }
    // The document with a part taken out or turned into something else.
    for (pointer, value) in [
        ("/skins", json!(null)),
        ("/skins", json!([{}])),
        (
            "/skins",
            json!([{"joints": [1, 2, 3], "inverseBindMatrices": 0}]),
        ),
        (
            "/skins",
            json!([{"joints": [3], "inverseBindMatrices": 4}, {"joints": [1]}]),
        ),
        ("/skins/0/joints", json!([99])),
        ("/skins/0/joints", json!("a")),
        ("/skins/0/joints", json!([])),
        ("/skins/0/inverseBindMatrices", json!(99)),
        ("/skins/0/inverseBindMatrices", json!(0)),
        ("/skins/0/inverseBindMatrices", json!(3)),
        ("/skins/0/skeleton", json!(99)),
        ("/skins/0/skeleton", json!(PLANK)),
        ("/skins/0/joints", json!([1, 1, 1])),
        ("/nodes/3/skin", json!(5)),
        ("/nodes/1/translation", json!([1e30, 0.0, 0.0])),
        ("/nodes/2/scale", json!([0.0, 0.0, 0.0])),
        ("/meshes/0/primitives/0/attributes/JOINTS_0", json!(3)),
        ("/meshes/0/primitives/0/attributes/WEIGHTS_0", json!(0)),
        ("/meshes/0/primitives/0/attributes/WEIGHTS_0", json!(4)),
        ("/meshes/0/primitives/0/attributes/JOINTS_7", json!(1)),
        ("/meshes/0/primitives/0/attributes/JOINTS_0", json!(4)),
        ("/meshes/0/primitives/0/attributes/JOINTS_1", json!(1)),
        ("/nodes/2/children", json!(2)),
        ("/nodes/2/children", json!([4, 4])),
        ("/nodes/1/children", json!([2])),
        ("/animations", json!([{"channels": [], "samplers": []}])),
        (
            "/animations",
            json!([{"samplers": [{"input": 1, "output": 2}]}]),
        ),
        (
            "/animations",
            json!([{"channels": [{"sampler": 0, "target": {"node": 1}}], "samplers": [{"input": 4, "output": 1}]}]),
        ),
    ] {
        let mut doc = plank();
        // A part the document has not is nothing to turn: the others are.
        if let Some(at) = doc.json.pointer_mut(pointer) {
            *at = value.clone();
            let _ = doc.inspect();
        }
    }
}
