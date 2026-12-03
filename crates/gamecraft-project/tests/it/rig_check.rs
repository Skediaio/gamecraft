//! A rig checked against the canonical skeleton (`rig_check`) and the report of `model.check`
//! (`model_check`): joints matched by name and through a joint map, a refused rig, extra joints
//! that follow their canonical ancestor, parents, the bind pose, weights counted per mesh, the
//! engine's own models passing, and hostile files that are a sentence, never a panic. The
//! models are built in the test, except the engine's mannequin and example weapon.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::model_check::{self, ModelReport};
use gamecraft_project::rig_check::{Verdict, read_joint_map};
use gamecraft_project::textures::pack_glb;
use serde_json::{Value, json};

const U16: u32 = 5123;
const F32: u32 = 5126;

/// A vertex of a fixture: its position and its influences `(joint, weight)`.
type Vertex = ([f32; 3], Vec<(u16, f32)>);

/// A joint of a fixture: its name, its parent among the joints and its translation in it.
struct J(&'static str, Option<usize>, [f32; 3]);

/// The canonical start of a body: `root`, `pelvis` 1 m up, `spine_01` and `spine_02` above it.
fn canonical() -> Vec<J> {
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
fn rig(
    joints: &[J],
    vertices: &[Vertex],
    ibm: Option<Vec<[f32; 16]>>,
) -> (Value, Vec<u8>) {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut push = |component: u32, kind: &str, count: usize, bytes: Vec<u8>| -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()}));
        bin.extend(bytes);
        accessors.push(json!({"bufferView": views.len() - 1, "componentType": component,
                              "count": count, "type": kind}));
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
    let sets = if vertices.iter().any(|(_, w)| w.len() > 4) { 2 } else { 1 };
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
        attributes[format!("WEIGHTS_{set}")] =
            json!(push(F32, "VEC4", vertices.len(), f32s(&ws)));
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

fn glb((doc, bin): &(Value, Vec<u8>)) -> Vec<u8> {
    pack_glb(&serde_json::to_vec(doc).unwrap(), Some(bin)).unwrap()
}

/// Three triangles, each of its three vertices bound to one joint by name index.
fn weighted(on: &[u16]) -> Vec<Vertex> {
    let mut out = Vec::new();
    for (t, &j) in on.iter().enumerate() {
        let x = t as f32;
        for p in [[x, 1.0, 0.0], [x + 0.5, 1.0, 0.0], [x, 1.5, 0.0]] {
            out.push((p, vec![(j, 1.0)]));
        }
    }
    out
}

fn check(bytes: &[u8], map: Option<&[u8]>) -> ModelReport {
    model_check::check(bytes, &|_: &str| None, map, "test.glb")
}

fn problems(r: &ModelReport) -> String {
    r.problems.join("\n")
}

/// Canonical names, a subset of the skeleton, every weighted joint canonical: `ok`, the joints
/// it lacks listed as a note.
#[test]
fn a_canonical_subset_is_ok() {
    let r = check(&glb(&rig(&canonical(), &weighted(&[1, 2, 3]), None)), None);
    assert_eq!(r.verdict, Verdict::Ok, "{}", problems(&r));
    let skin = &r.skins[0];
    assert_eq!((skin.weighted, skin.weighted_matched), (3, 3));
    assert_eq!(skin.missing.len(), 74 - 4);
    assert!(skin.missing.contains(&"head".to_string()));
    assert!(skin.extra.is_empty() && skin.extra_weighted.is_empty());
    assert!(r.notes.iter().any(|n| n.contains("4 of the 74")), "{:?}", r.notes);
    assert_eq!(r.nodes_total, 5);
    assert!(r.nodes[1].joint && r.nodes[1].parent.as_deref() == Some("root"));
    assert!(r.nodes[4].mesh);
}

/// Names of another tool and no map: no canonical root, nothing matched, refused by name. With
/// a joint map beside the model, the same file is `ok`.
#[test]
fn a_foreign_rig_is_refused_and_mapped_by_a_joint_map() {
    let joints = vec![
        J("Root", None, [0.0; 3]),
        J("Hips", Some(0), [0.0, 1.0, 0.0]),
        J("Spine", Some(1), [0.0, 0.0, 0.0]),
    ];
    let bytes = glb(&rig(&joints, &weighted(&[1, 2]), None));
    let r = check(&bytes, None);
    assert_eq!(r.verdict, Verdict::Refused);
    let text = problems(&r);
    assert!(text.contains("no canonical root"), "{text}");
    assert!(text.contains("only 0 of the 2 joints"), "{text}");
    assert!(text.contains("test.glb"), "the file is named: {text}");
    assert!(text.contains(".joints.json"), "the fix is named: {text}");

    let map = br#"{"Root": "root", "Hips": "pelvis", "Spine": "spine_01"}"#;
    let r = check(&bytes, Some(map));
    assert_eq!(r.verdict, Verdict::Ok, "{}", problems(&r));
    assert!(r.joint_map);
    assert_eq!(r.skins[0].mapped.get("Hips").map(String::as_str), Some("pelvis"));

    // A map entry to a name the skeleton does not have is left out, said.
    let mut said = Vec::new();
    let read = read_joint_map(br#"{"Hips": "hips", "Spine": "spine_01"}"#, &mut said).unwrap();
    assert_eq!(read.len(), 1);
    assert!(said[0].contains("`hips`"), "{said:?}");
    // A map that is not an object is an error that says the form.
    let err = read_joint_map(b"[1, 2]", &mut said).unwrap_err();
    assert!(err.contains("their_name"), "{err}");
    let r = check(&bytes, Some(b"not json"));
    assert!(problems(&r).contains("joint map"), "{}", problems(&r));
}

/// An extra joint that carries weight follows its nearest canonical ancestor and is a problem;
/// one that carries none is ignored with a note; one without a canonical ancestor is refused.
#[test]
fn extra_joints_follow_their_canonical_ancestor() {
    let mut joints = canonical();
    joints.push(J("pouch", Some(3), [0.1, 0.0, -0.2]));
    joints.push(J("ik_target", Some(0), [0.0; 3]));
    let r = check(&glb(&rig(&joints, &weighted(&[1, 4]), None)), None);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{}", problems(&r));
    let skin = &r.skins[0];
    assert_eq!(skin.extra_weighted[0].joint, "pouch");
    assert_eq!(skin.extra_weighted[0].follows.as_deref(), Some("spine_02"));
    assert_eq!(skin.extra, ["ik_target"]);
    assert_eq!(skin.follows[4].as_deref(), Some("spine_02"));
    assert!(problems(&r).contains("`pouch` (follows `spine_02`)"), "{}", problems(&r));
    assert!(r.notes.iter().any(|n| n.contains("`ik_target`")), "{:?}", r.notes);

    // A weighted extra joint at the top, with nothing canonical above it.
    let mut joints = canonical();
    joints.push(J("floating", None, [0.0, 2.0, 0.0]));
    let r = check(&glb(&rig(&joints, &weighted(&[1, 4]), None)), None);
    assert_eq!(r.verdict, Verdict::Refused);
    assert!(problems(&r).contains("`floating`"), "{}", problems(&r));
}

/// A canonical joint under another parent is a problem that names both parents.
#[test]
fn a_joint_under_another_parent_is_a_problem() {
    let joints = vec![
        J("root", None, [0.0; 3]),
        J("pelvis", Some(0), [0.0, 1.0, 0.0]),
        J("spine_01", Some(0), [0.0, 1.0, 0.0]),
    ];
    let r = check(&glb(&rig(&joints, &weighted(&[1, 2]), None)), None);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    let wrong = &r.skins[0].wrong_parent[0];
    assert_eq!(
        (wrong.joint.as_str(), wrong.parent.as_deref(), wrong.canonical_parent.as_str()),
        ("spine_01", Some("root"), "pelvis")
    );
    assert!(problems(&r).contains("`spine_01` is under `root`"), "{}", problems(&r));
}

/// Inverse bind matrices that are not the inverse of the rest: the bind pose is not the rest
/// pose, said by joint.
#[test]
fn a_bind_pose_that_is_not_the_rest_is_a_problem() {
    let ident = {
        let mut m = [0.0f32; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m
    };
    let r = check(
        &glb(&rig(&canonical(), &weighted(&[1, 2]), Some(vec![ident; 4]))),
        None,
    );
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    // `root` is at the origin: its identity is its rest; the others are not.
    assert_eq!(r.skins[0].bind_off, ["pelvis", "spine_01", "spine_02"]);
    assert!(problems(&r).contains("rest pose"), "{}", problems(&r));
}

/// Vertices without weights, weights that do not sum to one and more than four influences are
/// counted per mesh, each a problem.
#[test]
fn weights_are_counted_per_mesh() {
    let mut vertices = weighted(&[1, 2]);
    vertices[0].1 = vec![(1, 0.0)];
    vertices[1].1 = vec![(1, 0.5), (2, 0.2)];
    vertices[2].1 = vec![(0, 0.2), (1, 0.2), (2, 0.2), (3, 0.2), (1, 0.1), (2, 0.1)];
    let r = check(&glb(&rig(&canonical(), &vertices, None)), None);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    let mesh = &r.skins[0].meshes[0];
    assert_eq!(
        (mesh.mesh.as_str(), mesh.vertices, mesh.unweighted, mesh.off_sum, mesh.over_four),
        ("body", 6, 1, 1, 1)
    );
    let text = problems(&r);
    assert!(text.contains("without any weight"), "{text}");
    assert!(text.contains("do not sum to 1"), "{text}");
    assert!(text.contains("more than four"), "{text}");
}

fn repo_file(path: &str) -> Vec<u8> {
    let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    std::fs::read(&at).unwrap_or_else(|e| panic!("{}: {e}", at.display()))
}

/// The engine's own models pass: the mannequin on the canonical skeleton, the example weapon
/// without a skin.
#[test]
fn the_engine_s_own_models_pass() {
    let body = check(&repo_file("examples/characters/mannequin.glb"), None);
    assert_eq!(body.verdict, Verdict::Ok, "{}", problems(&body));
    assert_eq!(body.skins.len(), 1);
    let skin = &body.skins[0];
    assert_eq!(skin.joints, 74);
    assert!(skin.missing.is_empty() && skin.extra.is_empty(), "{skin:?}");
    assert!(skin.wrong_parent.is_empty() && skin.bind_off.is_empty());
    assert!(body.clips.iter().any(|c| c.name == "pose_stand"));
    assert!(body.sockets.iter().any(|s| s.name == "socket_hand_r"
        && s.joint.as_deref() == Some("hand_r")));
    let weapon = check(&repo_file("examples/models/example-weapon.glb"), None);
    assert_eq!(weapon.verdict, Verdict::Ok, "{}", problems(&weapon));
    assert!(weapon.skins.is_empty());
    assert!(weapon.lod.as_ref().is_some_and(|l| l.levels >= 2), "{:?}", weapon.lod);
    assert!(weapon.clips.iter().any(|c| c.name == "fire"));
    // The report is JSON with the verdict by name.
    assert_eq!(body.to_json()["verdict"], "ok");
}

/// An extension the engine does not read is left out by name, a problem.
#[test]
fn extensions_left_out_are_named() {
    let (mut doc, bin) = rig(&canonical(), &weighted(&[1]), None);
    doc["extensionsUsed"] = json!(["KHR_texture_transform", "KHR_materials_emissive_strength"]);
    let r = check(&glb(&(doc, bin)), None);
    assert_eq!(r.extensions.read, ["KHR_materials_emissive_strength"]);
    assert_eq!(r.extensions.left_out, ["KHR_texture_transform"]);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    assert!(problems(&r).contains("`KHR_texture_transform`"), "{}", problems(&r));
}

/// Hostile files: each a report with a sentence, never a panic.
#[test]
fn hostile_files_are_sentences() {
    let good = glb(&rig(&canonical(), &weighted(&[1, 2]), None));
    // Cut short.
    let r = check(&good[..good.len() / 2], None);
    assert_eq!(r.verdict, Verdict::Refused);
    assert!(!r.readable && problems(&r).contains("cannot be read"), "{}", problems(&r));
    // A joint index the skin does not have.
    let mut vertices = weighted(&[1]);
    vertices[0].1 = vec![(40, 1.0)];
    let r = check(&glb(&rig(&canonical(), &vertices, None)), None);
    assert!(problems(&r).contains("joint 40"), "{}", problems(&r));
    // A matrix that is not a finite number.
    let mut nan = [0.0f32; 16];
    nan[0] = f32::NAN;
    let r = check(&glb(&rig(&canonical(), &weighted(&[1]), Some(vec![nan; 4]))), None);
    assert!(problems(&r).contains("finite"), "{}", problems(&r));
    // A cycle in the node tree.
    let (mut doc, bin) = rig(&canonical(), &weighted(&[1]), None);
    doc["nodes"][3]["children"] = json!([1]);
    let r = check(&glb(&(doc, bin)), None);
    assert_ne!(r.verdict, Verdict::Ok, "{}", problems(&r));
    // An accessor of a billion vertices over a small buffer.
    let (mut doc, bin) = rig(&canonical(), &weighted(&[1]), None);
    doc["accessors"][0]["count"] = json!(1_000_000_000u64);
    let r = check(&glb(&(doc, bin)), None);
    assert_eq!(r.verdict, Verdict::Refused, "{}", problems(&r));
}

/// Every byte flipped or zeroed in turn, and parts of the document replaced: a report every
/// time.
#[test]
fn a_mutated_file_never_panics() {
    let good = glb(&rig(&canonical(), &weighted(&[1, 2, 3]), None));
    let stride = (good.len() / 300).max(1);
    for at in (0..good.len()).step_by(stride) {
        let mut bad = good.clone();
        bad[at] ^= 0xff;
        let _ = check(&bad, None);
        bad[at] = 0;
        let _ = check(&bad, None);
    }
    for (pointer, value) in [
        ("/skins/0/joints", json!([99])),
        ("/skins/0/joints", json!([])),
        ("/skins/0/inverseBindMatrices", json!(0)),
        ("/nodes/0/children", json!([0])),
        ("/nodes/4/skin", json!(3)),
        ("/meshes/0/primitives/0/attributes/JOINTS_0", json!(0)),
        ("/accessors/1/count", json!(4_000_000_000u64)),
    ] {
        let (mut doc, bin) = rig(&canonical(), &weighted(&[1, 2, 3]), None);
        if let Some(at) = doc.pointer_mut(pointer) {
            *at = value;
            let _ = check(&glb(&(doc, bin)), Some(b"{\"x\": 3}"));
        }
    }
}
