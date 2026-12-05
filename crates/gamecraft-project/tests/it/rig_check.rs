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
use serde_json::json;

#[path = "../fixtures/rig.rs"]
mod fixtures;

use fixtures::*;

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
    assert!(
        r.notes.iter().any(|n| n.contains("4 of the 74")),
        "{:?}",
        r.notes
    );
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
    assert_eq!(
        r.skins[0].mapped.get("Hips").map(String::as_str),
        Some("pelvis")
    );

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
    assert!(
        problems(&r).contains("`pouch` (follows `spine_02`)"),
        "{}",
        problems(&r)
    );
    assert!(
        r.notes.iter().any(|n| n.contains("`ik_target`")),
        "{:?}",
        r.notes
    );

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
        (
            wrong.joint.as_str(),
            wrong.parent.as_deref(),
            wrong.canonical_parent.as_str()
        ),
        ("spine_01", Some("root"), "pelvis")
    );
    assert!(
        problems(&r).contains("`spine_01` is under `root`"),
        "{}",
        problems(&r)
    );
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
        (
            mesh.mesh.as_str(),
            mesh.vertices,
            mesh.unweighted,
            mesh.off_sum,
            mesh.over_four
        ),
        ("body", 6, 1, 1, 1)
    );
    let text = problems(&r);
    assert!(text.contains("without any weight"), "{text}");
    assert!(text.contains("do not sum to 1"), "{text}");
    assert!(text.contains("more than four"), "{text}");
}

fn repo_file(path: &str) -> Vec<u8> {
    let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path);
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
    assert!(
        body.sockets
            .iter()
            .any(|s| s.name == "socket_hand_r" && s.joint.as_deref() == Some("hand_r"))
    );
    let weapon = check(&repo_file("examples/models/example-weapon.glb"), None);
    assert_eq!(weapon.verdict, Verdict::Ok, "{}", problems(&weapon));
    assert!(weapon.skins.is_empty());
    assert!(
        weapon.lod.as_ref().is_some_and(|l| l.levels >= 2),
        "{:?}",
        weapon.lod
    );
    assert!(weapon.clips.iter().any(|c| c.name == "fire"));
    // The report is JSON with the verdict by name.
    assert_eq!(body.to_json()["verdict"], "ok");
}

/// An extension the engine does not read is left out by name, a problem; one it approximates
/// (a texture transform, since 2026-12-05) is read and said per material instead (`features`).
#[test]
fn extensions_left_out_are_named() {
    let (mut doc, bin) = rig(&canonical(), &weighted(&[1]), None);
    doc["extensionsUsed"] = json!([
        "KHR_materials_unlit",
        "KHR_materials_emissive_strength",
        "KHR_texture_transform"
    ]);
    let r = check(&glb(&(doc, bin)), None);
    assert_eq!(r.extensions.read, ["KHR_materials_emissive_strength"]);
    assert_eq!(r.extensions.approximated, ["KHR_texture_transform"]);
    assert_eq!(r.extensions.left_out, ["KHR_materials_unlit"]);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    assert!(
        problems(&r).contains("`KHR_materials_unlit`"),
        "{}",
        problems(&r)
    );
}

/// Hostile files: each a report with a sentence, never a panic.
#[test]
fn hostile_files_are_sentences() {
    let good = glb(&rig(&canonical(), &weighted(&[1, 2]), None));
    // Cut short.
    let r = check(&good[..good.len() / 2], None);
    assert_eq!(r.verdict, Verdict::Refused);
    assert!(
        !r.readable && problems(&r).contains("cannot be read"),
        "{}",
        problems(&r)
    );
    // A joint index the skin does not have.
    let mut vertices = weighted(&[1]);
    vertices[0].1 = vec![(40, 1.0)];
    let r = check(&glb(&rig(&canonical(), &vertices, None)), None);
    assert!(problems(&r).contains("joint 40"), "{}", problems(&r));
    // A matrix that is not a finite number.
    let mut nan = [0.0f32; 16];
    nan[0] = f32::NAN;
    let r = check(
        &glb(&rig(&canonical(), &weighted(&[1]), Some(vec![nan; 4]))),
        None,
    );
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

/// Every shared fixture gives the verdict it is meant to give (the renderer's agreement test
/// in `gamecraft-render/tests/rig_check.rs` draws the same ones).
#[test]
fn every_fixture_gives_its_verdict() {
    for (f, want) in all() {
        let r = check(&f.glb, f.joint_map);
        assert_eq!(r.verdict.name(), want, "{}: {}", f.name, problems(&r));
    }
}
