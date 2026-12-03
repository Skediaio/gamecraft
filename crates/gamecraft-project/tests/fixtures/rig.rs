//! Skinned glTF models built in code for the rig check (`gamecraft_project::rig_check`):
//! shared by the tests of `gamecraft-project` and the agreement test of `gamecraft-render`
//! (the renderer draws what `model.check` says, fixture for fixture).

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::textures::pack_glb;
use serde_json::{Value, json};

pub const U16: u32 = 5123;
pub const F32: u32 = 5126;

/// A vertex of a fixture: its position and its influences `(joint, weight)`.
pub type Vertex = ([f32; 3], Vec<(u16, f32)>);

/// A joint of a fixture: its name, its parent among the joints and its translation in it.
pub struct J(pub &'static str, pub Option<usize>, pub [f32; 3]);

/// The canonical start of a body: `root`, `pelvis` 1 m up, `spine_01` and `spine_02` above it.
pub fn canonical() -> Vec<J> {
    vec![
        J("root", None, [0.0; 3]),
        J("pelvis", Some(0), [0.0, 1.0, 0.0]),
        J("spine_01", Some(1), [0.0, 0.0, 0.0]),
        J("spine_02", Some(2), [0.0, 0.1, 0.0]),
    ]
}

/// A skinned model of the joints `joints` (nodes 0.., in that order, the skin over all of them)
/// and one triangle per vertex triple of `vertices`: each vertex with its influences
/// `(joint, weight)` (up to eight: two sets). The inverse bind matrices are the inverses of the
/// joints' rest translations, unless `ibm` says otherwise. The mesh node comes last, at the
/// scene's top.
pub fn rig(joints: &[J], vertices: &[Vertex], ibm: Option<Vec<[f32; 16]>>) -> (Value, Vec<u8>) {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut push = |component: u32, kind: &str, count: usize, bytes: Vec<u8>| -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()}));
        bin.extend(bytes);
        accessors.push(
            json!({"bufferView": views.len() - 1, "componentType": component,
                              "count": count, "type": kind}),
        );
        accessors.len() - 1
    };
    let f32s = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let u16s = |v: &[u16]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    // Positions with their bounds.
    let positions: Vec<f32> = vertices.iter().flat_map(|(p, _)| *p).collect();
    let position = push(F32, "VEC3", vertices.len(), f32s(&positions));
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for (p, _) in vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let sets = if vertices.iter().any(|(_, w)| w.len() > 4) {
        2
    } else {
        1
    };
    let mut attributes = json!({"POSITION": position});
    for set in 0..sets {
        let mut js = Vec::new();
        let mut ws = Vec::new();
        for (_, influences) in vertices {
            for k in 0..4 {
                let (j, w) = influences.get(set * 4 + k).copied().unwrap_or((0, 0.0));
                js.push(j);
                ws.push(w);
            }
        }
        attributes[format!("JOINTS_{set}")] = json!(push(U16, "VEC4", vertices.len(), u16s(&js)));
        attributes[format!("WEIGHTS_{set}")] = json!(push(F32, "VEC4", vertices.len(), f32s(&ws)));
    }
    let indices: Vec<u16> = (0..vertices.len() as u16).collect();
    let index = push(U16, "SCALAR", indices.len(), u16s(&indices));
    // The rest translations in model space, and their inverses.
    let mut global = Vec::new();
    for j in joints {
        let up = j.1.map_or([0.0; 3], |p: usize| global[p]);
        global.push([up[0] + j.2[0], up[1] + j.2[1], up[2] + j.2[2]]);
    }
    let ibm = ibm.unwrap_or_else(|| {
        global
            .iter()
            .map(|g| {
                let mut m = [0.0f32; 16];
                m[0] = 1.0;
                m[5] = 1.0;
                m[10] = 1.0;
                m[15] = 1.0;
                m[12] = -g[0];
                m[13] = -g[1];
                m[14] = -g[2];
                m
            })
            .collect()
    });
    let flat: Vec<f32> = ibm.iter().flatten().copied().collect();
    let matrices = push(F32, "MAT4", ibm.len(), f32s(&flat));
    accessors[position]["min"] = json!(lo);
    accessors[position]["max"] = json!(hi);
    let mut nodes: Vec<Value> = joints
        .iter()
        .map(|j| json!({"name": j.0, "translation": j.2}))
        .collect();
    for (i, j) in joints.iter().enumerate() {
        if let Some(p) = j.1 {
            let children = nodes[p]
                .as_object_mut()
                .unwrap()
                .entry("children")
                .or_insert(json!([]));
            children.as_array_mut().unwrap().push(json!(i));
        }
    }
    let mesh_node = nodes.len();
    nodes.push(json!({"name": "body", "mesh": 0, "skin": 0}));
    let roots: Vec<usize> = joints
        .iter()
        .enumerate()
        .filter(|(_, j)| j.1.is_none())
        .map(|(i, _)| i)
        .chain([mesh_node])
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": [{"name": "body", "primitives": [{"attributes": attributes, "indices": index}]}],
        "skins": [{"name": "Armature", "joints": (0..joints.len()).collect::<Vec<_>>(),
                   "inverseBindMatrices": matrices}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    (doc, bin)
}

pub fn glb((doc, bin): &(Value, Vec<u8>)) -> Vec<u8> {
    pack_glb(&serde_json::to_vec(doc).unwrap(), Some(bin)).unwrap()
}

/// Three triangles, each of its three vertices bound to one joint by name index.
pub fn weighted(on: &[u16]) -> Vec<Vertex> {
    let mut out = Vec::new();
    for (t, &j) in on.iter().enumerate() {
        let x = t as f32;
        for p in [[x, 1.0, 0.0], [x + 0.5, 1.0, 0.0], [x, 1.5, 0.0]] {
            out.push((p, vec![(j, 1.0)]));
        }
    }
    out
}

/// The identity matrix, column-major.
fn identity_f32() -> [f32; 16] {
    let mut m = [0.0f32; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

/// A named fixture: its bytes and the joint map beside it, if any.
pub struct Fixture {
    pub name: &'static str,
    pub glb: Vec<u8>,
    pub joint_map: Option<&'static [u8]>,
}

/// One fixture of every kind the check tells apart, each with the verdict it is meant to give:
/// `ok`, `drawn_with_problems` or `refused`.
pub fn all() -> Vec<(Fixture, &'static str)> {
    let foreign = vec![
        J("Root", None, [0.0; 3]),
        J("Hips", Some(0), [0.0, 1.0, 0.0]),
        J("Spine", Some(1), [0.0, 0.0, 0.0]),
    ];
    let mut pouch = canonical();
    pouch.push(J("pouch", Some(3), [0.1, 0.0, -0.2]));
    let mut floating = canonical();
    floating.push(J("floating", None, [0.0, 2.0, 0.0]));
    let reparented = vec![
        J("root", None, [0.0; 3]),
        J("pelvis", Some(0), [0.0, 1.0, 0.0]),
        J("spine_01", Some(0), [0.0, 1.0, 0.0]),
    ];
    let mut loose = weighted(&[1, 2]);
    loose[0].1 = vec![(1, 0.5), (2, 0.2)];
    let fixture = |name, glb, joint_map| Fixture {
        name,
        glb,
        joint_map,
    };
    let full = glb(&rig(&canonical(), &weighted(&[1, 2, 3]), None));
    vec![
        (fixture("canonical", full.clone(), None), "ok"),
        (
            fixture(
                "foreign",
                glb(&rig(&foreign, &weighted(&[1, 2]), None)),
                None,
            ),
            "refused",
        ),
        (
            fixture(
                "foreign_mapped",
                glb(&rig(&foreign, &weighted(&[1, 2]), None)),
                Some(br#"{"Root": "root", "Hips": "pelvis", "Spine": "spine_01"}"#),
            ),
            "ok",
        ),
        (
            fixture("pouch", glb(&rig(&pouch, &weighted(&[1, 4]), None)), None),
            "drawn_with_problems",
        ),
        (
            fixture(
                "floating",
                glb(&rig(&floating, &weighted(&[1, 4]), None)),
                None,
            ),
            "refused",
        ),
        (
            fixture(
                "reparented",
                glb(&rig(&reparented, &weighted(&[1, 2]), None)),
                None,
            ),
            "drawn_with_problems",
        ),
        (
            fixture(
                "bind_off",
                glb(&rig(
                    &canonical(),
                    &weighted(&[1, 2]),
                    Some(vec![identity_f32(); 4]),
                )),
                None,
            ),
            "drawn_with_problems",
        ),
        (
            fixture("loose_weights", glb(&rig(&canonical(), &loose, None)), None),
            "drawn_with_problems",
        ),
        (
            fixture("cut_short", full[..full.len() / 2].to_vec(), None),
            "refused",
        ),
    ]
}
