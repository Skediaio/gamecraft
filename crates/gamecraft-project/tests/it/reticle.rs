//! A node of an optic's glTF declares its reticle in `extras.gamecraft.reticle`, as the host
//! reads it (`inspect`: `ModelSummary::reticles`: the lens's frame in the asset's own axes, its
//! aperture and its dot). Every field left out takes its default, every broken field is a
//! warning that names it, and a reticle that cannot be drawn (a shape that is not known, a
//! lens without a usable aperture) is a warning after which there is none. The models are
//! built in the test (`common/gltf.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::gltf::{Mesh, Model, Node};
use gamecraft_project::Reticle;
use gamecraft_project::reticle::{MAX_RETICLES, Shape};
use serde_json::{Value, json};

const BODY: usize = 0;
const LENS: usize = 1;

/// A tube with a lens node above the rail: the node's origin is the centre of the lens, its -Z
/// the sight's line, scaled to a lens of 13 mm unless the file says the aperture itself.
fn optic(lens: Node) -> Model {
    Model::new(
        &[Mesh(1)],
        vec![Node::new("Tube", Some(0)).children(&[LENS]), lens],
        &[BODY],
    )
}

/// The lens node at `at`, 13 mm on each axis of its plane, with `reticle` declared on it.
fn lens(at: [f64; 3], reticle: Value) -> Node {
    let mut lens = Node::new("reticle", None)
        .at(at[0], at[1], at[2])
        .scaled3([0.013, 0.013, 0.013]);
    lens.extras = json!({"gamecraft": {"reticle": reticle}});
    lens
}

/// A complete declaration.
fn dot() -> Value {
    json!({
        "shape": "dot",
        "radius_moa": 2,
        "color_srgb": [255, 40, 30],
        "brightness": 0.8,
        "aperture_m": 0.013,
    })
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

#[test]
fn a_node_declares_the_reticle_of_its_optic() {
    let s = optic(lens([0.0, 0.034, -0.039], dot())).inspect().unwrap();
    assert_eq!(s.reticles.len(), 1, "{:?}", s.reticles);
    let r = &s.reticles[0];
    assert_eq!(r.node, LENS);
    assert_eq!(r.shape, Shape::Dot);
    assert_eq!(r.shape.name(), "dot");
    assert_eq!(r.radius_moa, 2.0);
    assert_eq!(r.color_srgb, [255, 40, 30]);
    assert_eq!(r.brightness, 0.8);
    // The aperture the file gives, not the node's scale.
    assert_eq!(r.aperture_m, 0.013);
    assert!(close(r.centre(), [0.0, 0.034, -0.039]), "{:?}", r.centre());
    // The sight's line is the node's -Z, here the file's forward.
    assert!(close(r.axis().unwrap(), [0.0, 0.0, -1.0]));
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    // Nothing else changes: the model measures as one without the declaration.
    let mut bare = optic(Node::new("reticle", None));
    bare.nodes[LENS].scale = [0.013; 3];
    let bare = bare.inspect().unwrap();
    assert_eq!((s.triangles, s.bounds), (bare.triangles, bare.bounds));
    assert_eq!(s.collider, bare.collider);
    assert!(bare.reticles.is_empty());
}

#[test]
fn the_aperture_is_the_node_s_scale_where_the_file_gives_none() {
    // 13 mm on both axes of the lens's plane, flat along the sight's line: the lens's radius.
    let mut declaration = dot();
    declaration.as_object_mut().unwrap().remove("aperture_m");
    let s = optic(lens([0.0, 0.034, -0.039], declaration.clone()))
        .inspect()
        .unwrap();
    assert_eq!(s.reticles.len(), 1);
    // The scale as the file's single precision gives it.
    assert!(
        (s.reticles[0].aperture_m - 0.013).abs() < 1e-9,
        "{:?}",
        s.reticles
    );
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    // An ellipse of a lens (a node stretched along x): the smaller of the two is the clear
    // aperture.
    let mut stretched = lens([0.0, 0.034, -0.039], declaration.clone());
    stretched.scale = [0.02, 0.01, 0.02];
    let s = optic(stretched).inspect().unwrap();
    assert!((s.reticles[0].aperture_m - 0.01).abs() < 1e-9);
    // Under a tube twice the size the lens is twice the size too.
    let mut big = optic(lens([0.0, 0.034, -0.039], declaration));
    big.nodes[BODY].scale = [2.0; 3];
    let s = big.inspect().unwrap();
    assert!((s.reticles[0].aperture_m - 0.026).abs() < 1e-9);
    assert!((s.reticles[0].centre()[1] - 0.068).abs() < 1e-6);
}

#[test]
fn a_reticle_under_a_turned_parent_is_where_the_scene_puts_it() {
    // The tube turned a quarter about +Y: its forward (-Z) now points along -X.
    let mut m = optic(lens([0.0, 0.0, -0.1], dot()));
    m.nodes[BODY].rotation = [
        0.0,
        std::f64::consts::FRAC_1_SQRT_2,
        0.0,
        std::f64::consts::FRAC_1_SQRT_2,
    ];
    let s = m.inspect().unwrap();
    let r = &s.reticles[0];
    assert!(close(r.centre(), [-0.1, 0.0, 0.0]), "{:?}", r.centre());
    assert!(close(r.axis().unwrap(), [-1.0, 0.0, 0.0]));
    // Turned the other way round (its -Z towards +Z of the asset): the line follows.
    let mut m = optic(lens([0.5, 0.2, 0.0], dot()));
    m.nodes[LENS].rotation = [0.0, 1.0, 0.0, 0.0];
    let s = m.inspect().unwrap();
    assert!(close(s.reticles[0].axis().unwrap(), [0.0, 0.0, 1.0]));
    assert!(close(s.reticles[0].centre(), [0.5, 0.2, 0.0]));
}

/// One broken declaration: what the warnings say of it, and the dot that is drawn all the same
/// (`None`: none is).
fn broken(reticle: Value, said: &[&str]) -> Option<Reticle> {
    let s = optic(lens([0.0, 0.034, -0.039], reticle))
        .inspect()
        .unwrap();
    let warnings = s.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let warning = &warnings[0];
    for text in said {
        assert!(warning.contains(text), "{warning:?} does not say {text:?}");
    }
    assert!(
        warning.contains("node 1 (`reticle`)"),
        "the warning names the node: {warning:?}"
    );
    assert!(
        warning.contains("extras.gamecraft.reticle"),
        "the warning names the field: {warning:?}"
    );
    match s.reticles.len() {
        0 => None,
        1 => Some(s.reticles[0].clone()),
        n => panic!("{n} reticles"),
    }
}

#[test]
fn every_field_left_out_takes_its_default() {
    // Only the shape: the dot GameCraft draws by default, in a lens of the node's scale.
    let s = optic(lens([0.0, 0.034, -0.039], json!({"shape": "dot"})))
        .inspect()
        .unwrap();
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    let r = &s.reticles[0];
    assert_eq!(r.radius_moa, gamecraft_project::reticle::DEFAULT_RADIUS_MOA);
    assert_eq!(r.color_srgb, gamecraft_project::reticle::DEFAULT_COLOR_SRGB);
    assert_eq!(r.brightness, gamecraft_project::reticle::DEFAULT_BRIGHTNESS);
    assert!((r.aperture_m - 0.013).abs() < 1e-9);
    // Nothing at all is a reticle of the defaults.
    let s = optic(lens([0.0, 0.034, -0.039], json!({})))
        .inspect()
        .unwrap();
    assert_eq!(s.reticles.len(), 1, "{:?}", s.reticles);
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    assert_eq!(s.reticles[0].shape, Shape::Dot);
}

#[test]
fn every_broken_field_is_a_warning_that_names_it_and_the_nearest_value_is_used() {
    // A radius that is not a number: the default. One out of range: the nearest bound.
    let r = broken(
        json!({"radius_moa": "big", "brightness": 0.5, "aperture_m": 0.013}),
        &["radius_moa", "\"big\"", "not a number", "2"],
    )
    .unwrap();
    assert_eq!(r.radius_moa, 2.0);
    assert_eq!(r.brightness, 0.5);
    let r = broken(json!({"radius_moa": 500.0}), &["radius_moa", "500", "120"]).unwrap();
    assert_eq!(r.radius_moa, 120.0);
    let r = broken(json!({"radius_moa": 0.0}), &["radius_moa", "0.25"]).unwrap();
    assert_eq!(r.radius_moa, 0.25);
    // The brightness stays between 0 and 1.
    let r = broken(json!({"brightness": 1.5}), &["brightness", "1.5", "1"]).unwrap();
    assert_eq!(r.brightness, 1.0);
    let r = broken(json!({"brightness": -1.0}), &["brightness", "-1", "0"]).unwrap();
    assert_eq!(r.brightness, 0.0);
    let r = broken(
        json!({"brightness": "dim"}),
        &["brightness", "\"dim\"", "not a number"],
    )
    .unwrap();
    assert_eq!(r.brightness, gamecraft_project::reticle::DEFAULT_BRIGHTNESS);
    // The colour is three whole numbers 0 to 255.
    for color in [
        json!([255, 40]),
        json!([255, 40, 300]),
        json!([255, 40, 30.5]),
        json!("red"),
        json!([-1, 40, 30]),
    ] {
        let r = broken(
            json!({"color_srgb": color, "brightness": 0.5}),
            &["color_srgb"],
        )
        .unwrap_or_else(|| panic!("{color} is not a colour"));
        assert_eq!(r.color_srgb, [255, 40, 30], "{color}");
    }
    // An unknown field is said and ignored.
    let r = broken(
        json!({"glow": true, "brightness": 0.5}),
        &["`extras.gamecraft.reticle.glow` is not known", "`shape`"],
    )
    .unwrap();
    assert_eq!(r.brightness, 0.5);
}

#[test]
fn a_reticle_that_cannot_be_drawn_is_a_warning_and_none() {
    // A shape that is not known.
    assert!(
        broken(
            json!({"shape": "ring", "brightness": 0.5}),
            &["shape", "\"ring\"", "\"dot\"", "no reticle"]
        )
        .is_none()
    );
    // The declaration is not an object.
    assert!(broken(json!(5), &["reticle", "5", "not an object", "no reticle"]).is_none());
    assert!(broken(json!(["dot"]), &["not an object", "no reticle"]).is_none());
    // An aperture that is no lens.
    for aperture in [
        json!(0.0),
        json!(-0.013),
        json!(0.5),
        json!("wide"),
        json!([0.013]),
    ] {
        assert!(
            broken(
                json!({"shape": "dot", "aperture_m": aperture, "brightness": 0.5}),
                &["aperture_m", "no reticle"]
            )
            .is_none(),
            "{aperture}"
        );
    }
    // No aperture and a node whose scale is no lens either: a plain node (a metre across),
    // or one flat in its own plane. A lens flat along the sight's line, or turned inside out,
    // is a lens all the same.
    for (scale, drawn) in [
        ([1.0; 3], false),
        ([0.013, 0.0, 0.013], false),
        ([0.013, 0.013, 0.0], true),
        ([0.013; 3], true),
        ([-0.013, 0.013, 0.013], true),
    ] {
        let mut n = Node::new("reticle", None).at(0.0, 0.034, -0.039);
        n.extras = json!({"gamecraft": {"reticle": {"shape": "dot"}}});
        n.scale = scale;
        let s = optic(n).inspect().unwrap();
        let warnings = s.warnings();
        assert_eq!(s.reticles.len(), usize::from(drawn), "{scale:?}");
        if drawn {
            assert!(warnings.is_empty(), "{scale:?}: {warnings:?}");
            assert!((s.reticles[0].aperture_m - 0.013).abs() < 1e-9, "{scale:?}");
        } else {
            assert_eq!(warnings.len(), 1, "{scale:?}: {warnings:?}");
            assert!(
                warnings[0].contains("aperture_m") && warnings[0].contains("no reticle"),
                "{warnings:?}"
            );
        }
    }
}

#[test]
fn a_reticle_on_a_socket_node_is_read_beside_what_the_socket_hides() {
    let mut m = optic(lens([0.0, 0.034, -0.039], dot()));
    m.nodes[LENS].name = "socket_eye".to_string();
    m.nodes[LENS].extras = json!({"gamecraft": {"hides": ["Cap"], "reticle": dot()}});
    let s = m.inspect().unwrap();
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    assert_eq!(s.sockets.len(), 1);
    assert_eq!(s.sockets["eye"].hides, ["Cap"]);
    assert_eq!(s.reticles.len(), 1);
    assert_eq!(s.reticles[0].node, LENS);
}

#[test]
fn a_reticle_outside_the_scene_and_beyond_the_limit_are_not_read() {
    // A node the scene does not reach has no place: no reticle.
    let mut m = optic(lens([0.0, 0.034, -0.039], dot()));
    m.nodes[LENS].extras = json!({"gamecraft": {"reticle": dot()}});
    m.nodes[BODY].children = Vec::new();
    let s = m.inspect().unwrap();
    assert!(s.reticles.is_empty());
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    // At most eight reticles: the ninth is ignored and said.
    let max = MAX_RETICLES;
    let mut nodes = vec![Node::new("Tube", Some(0)).children(&(1..=max + 1).collect::<Vec<_>>())];
    for k in 1..=max + 1 {
        nodes.push(lens([0.0, 0.001 * k as f64, 0.0], dot()));
    }
    let m = Model::new(&[Mesh(1)], nodes, &[BODY]);
    let s = m.inspect().unwrap();
    assert_eq!(s.reticles.len(), max, "{:?}", s.reticles);
    let warnings = s.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("9 reticles") && warnings[0].contains("8"),
        "{warnings:?}"
    );
}
