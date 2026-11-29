//! What a model declares for the first person as the host reads it
//! (`gamecraft_project::lod::held`, `ModelSummary::held`): `extras.gamecraft.hold` on a node
//! of the scene, the node it names as its sight, and a node that declares a reticle (the
//! centre of an optic's lens). What is broken is a warning that names the field. The models
//! are built in the test (`common/gltf.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

mod common;

use common::gltf::{Mesh, Model, Node};
use gamecraft_world::{HeldModel, Hold};
use serde_json::json;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

fn close3(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| close(*x, *y))
}

#[test]
fn a_node_declares_how_the_model_is_held_and_which_node_is_its_sight() {
    // A rifle: its body (the node that declares the hold), a rear sight above it and an
    // optic's lens node under the body, turned a quarter so that its disc faces forward.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("rifle", Some(0))
                .at(0.0, 1.5, 0.0)
                .children(&[1, 2])
                .extras(json!({"gamecraft": {
                    "hold": {"hip_m": [0.12, -0.18, -0.25], "hip_deg": [1.0, -2.0, 5.0],
                             "eye_relief_m": 0.15, "sight": "rear_sight"}
                }})),
            Node::new("rear_sight", None).at(0.0, 0.074, 0.12),
            Node::new("lens", None)
                .at(0.0, 0.034, -0.039)
                .extras(json!({"gamecraft": {
                    "reticle": {"shape": "dot", "radius_moa": 2, "aperture_m": 0.013}
                }})),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    let hold = s.held.hold.expect("a hold");
    assert!(close3(hold.hip_m, [0.12, -0.18, -0.25]), "{hold:?}");
    assert!(close3(hold.hip_deg, [1.0, -2.0, 5.0]), "{hold:?}");
    assert!(close(hold.eye_relief_m, 0.15), "{hold:?}");
    // The sight node stands relative to the rifle's node: 0.074 above its 1.5.
    assert!(close3(hold.sight_m, [0.0, 1.574, 0.12]), "{hold:?}");
    // The lens is where its node stands in the asset's axes, whatever its turn: the reader
    // of the reticles and the reader of the hold give the same centre.
    let lens = s.held.lens_m.expect("a lens");
    assert!(close3(lens, [0.0, 1.534, -0.039]), "{lens:?}");
    assert_eq!(s.reticles.len(), 1, "one reticle is declared");
    assert!(
        close3(s.reticles[0].centre(), lens),
        "the reticle's centre is the lens: {:?} against {lens:?}",
        s.reticles[0].centre()
    );
    assert!(
        s.warnings().is_empty(),
        "nothing is broken: {:?}",
        s.warnings()
    );
}

#[test]
fn a_model_without_a_declaration_is_held_by_the_defaults() {
    let s = Model::named().inspect().unwrap();
    assert_eq!(s.held, HeldModel::default());
    let hold = s.held.hold();
    assert_eq!(hold, Hold::default());
}

#[test]
fn what_is_broken_in_a_declaration_is_a_warning_naming_the_field() {
    let m =
        Model::new(
            &[Mesh(1)],
            vec![Node::new("rifle", Some(0)).at(0.5, 0.0, 0.0).extras(
                json!({"gamecraft": {"hold": {
                    "hip_m": [0.1, "far"],
                    "hip_deg": 181.0,
                    "eye_relief_m": 0.0,
                    "sight": "nowhere",
                    "colour": "red"
                }}}),
            )],
            &[0],
        );
    let s = m.inspect().unwrap();
    let hold = s.held.hold.expect("the hold is read all the same");
    let defaults = Hold::default();
    assert_eq!(hold.hip_m, defaults.hip_m);
    assert_eq!(hold.hip_deg, defaults.hip_deg);
    assert_eq!(hold.eye_relief_m, defaults.eye_relief_m);
    assert_eq!(hold.sight_m, defaults.sight_m);
    let warnings = s.warnings().join("\n");
    for field in ["hip_m", "hip_deg", "eye_relief_m", "sight", "colour"] {
        assert!(warnings.contains(&format!("hold.{field}")), "{warnings}");
    }
    assert!(warnings.contains("`nowhere`"), "{warnings}");
    assert!(warnings.contains("node 0 (`rifle`)"), "{warnings}");
    assert!(hold.is_valid());

    // A hold that is not an object: said, the model is held by the defaults.
    let m = Model::new(
        &[Mesh(1)],
        vec![Node::new("a", Some(0)).extras(json!({"gamecraft": {"hold": "hip"}}))],
        &[0],
    );
    let s = m.inspect().unwrap();
    let warnings = s.warnings().join("\n");
    assert!(warnings.contains("hold is \"hip\""), "{warnings}");
    assert_eq!(s.held.hold, Some(Hold::default()));

    // A list that is not three numbers: said, that field keeps its default.
    let m = Model::new(
        &[Mesh(1)],
        vec![Node::new("b", Some(0)).extras(json!({"gamecraft": {"hold": {"hip_deg": [0, 1]}}}))],
        &[0],
    );
    let s = m.inspect().unwrap();
    let warnings = s.warnings().join("\n");
    assert!(warnings.contains("hold.hip_deg is [0,1]"), "{warnings}");
    assert_eq!(s.held.hold(), Hold::default());
    // The first node in the file's order that declares a hold is the one read.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("a", Some(0))
                .extras(json!({"gamecraft": {"hold": {"hip_m": [1.0, 0.0, 0.0]}}})),
            Node::new("b", None).extras(json!({"gamecraft": {"hold": {"hip_m": [2.0, 0.0, 0.0]}}})),
        ],
        &[0, 1],
    );
    let s = m.inspect().unwrap();
    assert_eq!(s.held.hold().hip_m, [1.0, 0.0, 0.0]);

    // A sight node outside the scene has no place: said, the default sight line is kept.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("rifle", Some(0)).extras(json!({"gamecraft": {"hold": {"sight": "ghost"}}})),
            Node::new("ghost", None),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    let warnings = s.warnings().join("\n");
    assert!(warnings.contains("`ghost`"), "{warnings}");
    assert_eq!(s.held.hold().sight_m, Hold::default().sight_m);
}
