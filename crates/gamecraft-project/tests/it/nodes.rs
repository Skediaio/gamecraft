//! The named nodes of a model as the host measures them (`ModelSummary::node_parts`): every
//! node of the scene with a name (its own, else its mesh's) has its frame where the rest pose
//! puts its finest level, and a box around everything drawn under it at every level of detail;
//! a node with levels of detail is one entry under its base name; an empty node (a socket)
//! has a frame and no box; a node without a name belongs to its nearest named ancestor. What a
//! launcher's loose parts start from and collide as (`gamecraft_world::Ejects`). The models
//! are built in the test (`common/gltf.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use crate::common;

use common::gltf::{Mesh, Model, Node};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

fn close3(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| close(*x, *y))
}

/// A weapon-like model: a root turned a quarter, with a two-level case beside an empty
/// port, a magazine with a round on it, and an unnamed box.
fn weapon() -> Model {
    Model::new(
        &[Mesh(1), Mesh(2)],
        vec![
            Node::new("weapon", None)
                .at(0.0, 1.0, 0.0)
                .turned(90.0)
                .children(&[1, 2, 3, 4, 6]),
            Node::new("case_LOD0", Some(0)).at(0.1, 0.0, 0.0),
            Node::new("case_LOD1", Some(0)).at(5.0, 5.0, 5.0),
            Node::new("eject_port", None).at(0.2, 0.0, 0.0),
            Node::new("magazine", Some(1))
                .at(0.0, -0.5, 0.0)
                .children(&[5]),
            Node::new("round_top", Some(0)).at(0.25, 0.9, 0.25),
            Node::new("", Some(0)).at(0.0, 0.5, 0.0),
        ],
        &[0],
    )
}

#[test]
fn every_named_node_has_its_finest_levels_frame_and_the_box_of_what_is_under_it() {
    let s = weapon().inspect().unwrap();
    let nodes = &s.node_parts;
    let names: Vec<&str> = nodes.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        ["case", "eject_port", "magazine", "round_top", "weapon"]
    );
    // The root: turned a quarter about y at a metre up; its box is everything under it.
    let root = &nodes["weapon"];
    assert!(
        close3(root.position, [0.0, 1.0, 0.0]),
        "{:?}",
        root.position
    );
    assert!(
        close(root.rotation[1], 2.0f64.sqrt() / 2.0)
            && close(root.rotation[3], 2.0f64.sqrt() / 2.0)
    );
    let all = root.bounds.as_ref().expect("triangles under the root");
    assert!(
        close3(all.min, [0.0, 0.5, -2.0]) && close3(all.max, [1.25, 2.5, 0.0]),
        "{all:?}"
    );
    // The port: an empty node, a frame and no box, where the root's turn puts it.
    let port = &nodes["eject_port"];
    assert!(
        close3(port.position, [0.0, 1.0, -0.2]),
        "{:?}",
        port.position
    );
    assert!(port.bounds.is_none(), "{:?}", port.bounds);
    assert!(close(port.rotation[1], root.rotation[1]));
    // The case: two levels, one entry at the finest's place (the coarser level stands in for
    // it, wherever the file has it), and both levels' triangles in the box.
    let case = &nodes["case"];
    assert!(
        close3(case.position, [0.0, 1.0, -0.1]),
        "{:?}",
        case.position
    );
    let box_of = case.bounds.as_ref().expect("the case has triangles");
    assert!(
        close3(box_of.min, [0.0, 1.0, -1.1]) && close3(box_of.max, [1.0, 2.0, -0.1]),
        "{box_of:?}"
    );
    // The magazine's box covers the round on it, which has an entry of its own.
    let magazine = &nodes["magazine"];
    assert!(
        close3(magazine.position, [0.0, 0.5, 0.0]),
        "{:?}",
        magazine.position
    );
    let box_of = magazine
        .bounds
        .as_ref()
        .expect("the magazine has triangles");
    assert!(
        close3(box_of.min, [0.0, 0.5, -2.0]) && close3(box_of.max, [1.25, 2.4, 0.0]),
        "{box_of:?}"
    );
    let round = &nodes["round_top"];
    assert!(
        close3(round.position, [0.25, 1.4, -0.25]),
        "{:?}",
        round.position
    );
    let box_of = round.bounds.as_ref().expect("the round has triangles");
    assert!(
        close3(box_of.min, [0.25, 1.4, -1.25]) && close3(box_of.max, [1.25, 2.4, -0.25]),
        "{box_of:?}"
    );
    // A node without a name of its own goes by its mesh's name.
    let by_mesh = Model::new(&[Mesh(1)], vec![Node::new("", Some(0))], &[0]);
    let s = by_mesh.inspect().unwrap();
    assert!(
        s.node_parts.is_empty(),
        "no name anywhere: {:?}",
        s.node_parts
    );
    let mut named_mesh = by_mesh.clone();
    named_mesh.mesh_names = vec!["crate".into()];
    let s = named_mesh.inspect().unwrap();
    let the_crate = &s.node_parts["crate"];
    assert!(close3(the_crate.position, [0.0, 0.0, 0.0]));
    assert!(close3(
        the_crate.bounds.as_ref().unwrap().max,
        [1.0, 1.0, 1.0]
    ));
    // What the summary lists as warnings is unchanged by the nodes.
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
}
