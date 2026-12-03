//! What a model declares for the first person as the host reads it
//! (`gamecraft_project::lod::held`, `ModelSummary::held`): `extras.gamecraft.hold` on a node
//! of the scene, the node it names as its sight, and the lens, which is the centre of the
//! first reticle the reader of the reticles lists (a reticle that cannot be drawn is no
//! lens). What is broken is a warning that names the field. The models are built in the test
//! (`common/gltf.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use crate::common;

use common::gltf::{Mesh, Model, Node};
use gamecraft_world::{Focus, HeldModel, Hold};
use serde_json::{Value, json};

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

/// An optic with two reticles on two empty nodes of its scene, `first` on the node that comes
/// first in the file's order. Each says its aperture, so neither needs a scale.
fn two_reticles(first: Value, second: Value) -> Model {
    Model::new(
        &[Mesh(1)],
        vec![
            Node::new("tube", Some(0)).children(&[1, 2]),
            Node::new("lens_a", None)
                .at(0.02, 0.034, -0.039)
                .extras(json!({"gamecraft": {"reticle": first}})),
            Node::new("lens_b", None)
                .at(-0.01, 0.05, -0.039)
                .extras(json!({"gamecraft": {"reticle": second}})),
        ],
        &[0],
    )
}

#[test]
fn the_lens_is_the_centre_of_the_reticle_the_reader_of_the_reticles_lists_first() {
    let drawn = json!({"shape": "dot", "aperture_m": 0.013});
    // Two that can be drawn: the first in the file's order is the lens, as it is the first
    // reticle listed.
    let s = two_reticles(drawn.clone(), drawn.clone())
        .inspect()
        .unwrap();
    assert_eq!(s.reticles.len(), 2, "{:?}", s.reticles);
    assert!(close3(s.reticles[0].centre(), [0.02, 0.034, -0.039]));
    assert!(close3(s.reticles[1].centre(), [-0.01, 0.05, -0.039]));
    assert_eq!(s.held.lens_m, Some(s.reticles[0].centre()));
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());

    // The first cannot be drawn (a shape that is not known): the reader of the reticles lists
    // the second alone, and the lens is its centre. There is one reader of the lens node, so
    // the warning of the refused reticle is the only message.
    let refused = json!({"shape": "chevron", "aperture_m": 0.013});
    let s = two_reticles(refused, drawn).inspect().unwrap();
    assert_eq!(s.reticles.len(), 1, "{:?}", s.reticles);
    assert_eq!(s.reticles[0].node, 2);
    assert!(close3(s.reticles[0].centre(), [-0.01, 0.05, -0.039]));
    assert_eq!(
        s.held.lens_m,
        Some(s.reticles[0].centre()),
        "the lens is the centre of the reticle listed first"
    );
    let warnings = s.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("no reticle is drawn on this node"),
        "{warnings:?}"
    );
}

#[test]
fn a_reticle_that_cannot_be_drawn_is_no_lens() {
    // An optic whose only reticle has an aperture out of range: the reader of the reticles
    // refuses it with a sentence, and it is no lens either.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("tube", Some(0)).children(&[1]),
            Node::new("lens", None)
                .at(0.0, 0.034, -0.039)
                .extras(json!({"gamecraft": {"reticle": {"aperture_m": 0.5}}})),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    assert!(s.reticles.is_empty(), "{:?}", s.reticles);
    assert_eq!(s.held, HeldModel::default(), "no lens");
    let warnings = s.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("no reticle is drawn on this node"),
        "{warnings:?}"
    );

    // A rifle with such an optic built in and a declared sight node: no lens, so it is aimed
    // on the sight node; the hold is read as before, and nothing more is said.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("rifle", Some(0))
                .at(0.0, 1.5, 0.0)
                .children(&[1, 2])
                .extras(json!({"gamecraft": {"hold": {"sight": "rear_sight"}}})),
            Node::new("lens", None)
                .at(0.0, 0.034, -0.039)
                .extras(json!({"gamecraft": {"reticle": {"aperture_m": 0.5}}})),
            Node::new("rear_sight", None).at(0.0, 0.074, 0.12),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    assert_eq!(s.held.lens_m, None, "no lens");
    let hold = s.held.hold.expect("the hold is read all the same");
    assert!(close3(hold.sight_m, [0.0, 1.574, 0.12]), "{hold:?}");
    let warnings = s.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("aperture_m"), "{warnings:?}");
}

#[test]
fn the_focus_is_declared_by_a_hold_and_by_a_reticle_and_what_is_broken_keeps_the_default() {
    // A rifle declaring how the view focuses with it in hand, and an optic's lens declaring
    // how it focuses through it.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("rifle", Some(0))
                .at(0.0, 1.5, 0.0)
                .children(&[1, 2])
                .extras(json!({"gamecraft": {"hold": {
                    "sight": "rear_sight", "focus_zoom": 0.5, "focus_steady": 0.6
                }}})),
            Node::new("rear_sight", None).at(0.0, 0.074, 0.12),
            Node::new("lens", None).at(0.0, 0.034, -0.039).extras(
                json!({"gamecraft": {"reticle": {
                    "shape": "dot", "aperture_m": 0.013, "focus_zoom": 1.0, "focus_steady": 0.25
                }}}),
            ),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    let hold = s.held.hold.expect("a hold");
    assert_eq!(
        hold.focus,
        Focus {
            zoom: 0.5,
            steady: 0.6
        }
    );
    assert!(hold.is_valid());
    assert_eq!(s.reticles.len(), 1);
    assert_eq!(
        s.reticles[0].focus,
        Focus {
            zoom: 1.0,
            steady: 0.25
        }
    );
    assert_eq!(
        s.held.lens_focus,
        Some(Focus {
            zoom: 1.0,
            steady: 0.25
        }),
        "the lens's focus is the reticle's"
    );
    assert!(
        s.warnings().is_empty(),
        "nothing is broken: {:?}",
        s.warnings()
    );
    // Nothing declared: the defaults (the estimate, and no change to the sway).
    let s = Model::named().inspect().unwrap();
    assert_eq!(s.held.hold().focus, Focus::default());
    assert_eq!(Focus::default().zoom, gamecraft_world::FOCUS_ZOOM_DEFAULT);
    assert_eq!(Focus::default().steady, 1.0);
    // Out of range or not a number: refused, a warning names the field, and the default is
    // used; the rest of the declaration stands.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("rifle", Some(0))
                .at(0.0, 1.5, 0.0)
                .children(&[1, 2])
                .extras(json!({"gamecraft": {"hold": {
                    "sight": "rear_sight", "focus_zoom": 0.2, "focus_steady": "lots"
                }}})),
            Node::new("rear_sight", None).at(0.0, 0.074, 0.12),
            Node::new("lens", None).at(0.0, 0.034, -0.039).extras(
                json!({"gamecraft": {"reticle": {
                    "shape": "dot", "aperture_m": 0.013, "focus_zoom": 3.0, "focus_steady": null
                }}}),
            ),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    let hold = s.held.hold.expect("the hold is read all the same");
    assert_eq!(hold.focus, Focus::default(), "{hold:?}");
    assert!(hold.is_valid());
    assert!(close3(hold.sight_m, [0.0, 1.574, 0.12]), "{hold:?}");
    assert_eq!(s.reticles[0].focus, Focus::default());
    assert_eq!(s.held.lens_focus, Some(Focus::default()));
    let warnings = s.warnings().join("\n");
    for said in [
        "hold.focus_zoom is 0.2, not a number from 0.3 to 1",
        "hold.focus_steady is \"lots\", not a number from 0 to 1",
        "reticle.focus_zoom is 3.0, not a number from 0.3 to 1",
        "reticle.focus_steady is null, not a number from 0 to 1",
        "the default is used",
    ] {
        assert!(warnings.contains(said), "{warnings}");
    }
    assert_eq!(s.warnings().len(), 4, "{warnings}");
    // The ends themselves are fine.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("rifle", Some(0))
                .extras(json!({"gamecraft": {"hold": {"focus_zoom": 0.3, "focus_steady": 0.0}}})),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    assert_eq!(
        s.held.hold().focus,
        Focus {
            zoom: 0.3,
            steady: 0.0
        }
    );
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
}
