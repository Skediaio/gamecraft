//! A socket declares the nodes a mount on it hides, and the names of a model's nodes: as the
//! host reads them (`inspect`: `Socket::hides`, `ModelSummary::nodes`, and a broken declaration
//! a warning that hides nothing), and as the one walk over the scene leaves the hidden nodes
//! out at every level of detail (`lod::plan`, `Plan::hide`, `lod::walk`), with everything below
//! them. The models are built in the test (`common/gltf.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::gltf::{Mesh, Model, Node};
use gamecraft_project::lod;
use gamecraft_project::model::{open, split_glb};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const BODY: usize = 0;
const FINEST: usize = 1;
const SCREW: usize = 4;
const KNOB: usize = 5;
const HIGH: usize = 7;
const LOW: usize = 8;
const THREAD: usize = 9;
const BRAKE_FINEST: usize = 10;
const BRAKE_COARSE: usize = 11;

/// A launcher, `declaration` on its `socket_muzzle_thread`. Its compensator has three levels of
/// detail named Unity style (the finest under the body, with a screw; the others beside it in
/// the scene); a knob whose name merely starts the same; a bottle that holds a group by
/// `MSFT_lod` whose coarse level stands outside the scene; brakes whose levels are named on
/// their meshes, under nodes without a name; a node with neither a name nor a named mesh.
fn launcher(declaration: Value) -> Model {
    let mut thread = Node::new("socket_muzzle_thread", None).at(0.0, 0.05, -0.4);
    thread.extras = declaration;
    let mut high = Node::new("High", Some(5));
    high.extensions = json!({"MSFT_lod": {"ids": [LOW as u32]}});
    let mut m = Model::new(
        &[
            Mesh(1),
            Mesh(3),
            Mesh(2),
            Mesh(1),
            Mesh(1),
            Mesh(3),
            Mesh(2),
            Mesh(1),
            Mesh(1),
        ],
        vec![
            Node::new("Body", Some(0)).children(&[1, 5, 6, 10, 11, 12]),
            Node::new("Compensator_LOD0", Some(1)).children(&[SCREW]),
            Node::new("Compensator_LOD1", Some(2)),
            Node::new("Compensator_LOD2", Some(3)),
            Node::new("Screw", Some(4)),
            Node::new("Compensator_Knob", Some(4)),
            Node::new("Bottle", None).children(&[HIGH]),
            high,
            Node::new("Low", Some(3)),
            thread,
            Node::new("", Some(6)),
            Node::new("", Some(7)),
            Node::new("", Some(8)),
        ],
        &[0, 2, 3, THREAD],
    );
    let names: Vec<String> = (0..6)
        .map(|_| String::new())
        .chain(["Brake_LOD0".to_string(), "Brake_LOD1".to_string()])
        .collect();
    m.mesh_names = names;
    m
}

/// What the walk draws of the model: visits per node and level of the file.
fn drawn(m: &Model, hidden: &[&str]) -> BTreeMap<(usize, usize), usize> {
    let bytes = m.glb();
    let (doc, _) = open(&bytes).unwrap();
    let mut plan = lod::plan(&doc, split_glb(&bytes).unwrap().0);
    let names: Vec<String> = hidden.iter().map(|n| n.to_string()).collect();
    plan.hide(&doc, &names);
    let mut out = BTreeMap::new();
    for visit in lod::walk(&doc, &plan).unwrap() {
        for level in lod::levels_of(visit.drawn_at) {
            *out.entry((visit.node, level)).or_insert(0) += 1;
        }
    }
    out
}

/// A mount's declaration: the socket node's `extras`.
fn hides(names: Value) -> Value {
    json!({"gamecraft": {"hides": names}})
}

#[test]
fn a_socket_declares_the_nodes_a_mount_on_it_hides() {
    let s = launcher(hides(json!(["Compensator", "Compensator"])))
        .inspect()
        .unwrap();
    let names: Vec<&str> = s.sockets.keys().map(String::as_str).collect();
    assert_eq!(names, ["muzzle_thread"], "{:?}", s.sockets);
    let thread = &s.sockets["muzzle_thread"];
    // Each name once, as the file's order of nodes.
    assert_eq!(thread.hides, ["Compensator"], "{thread:?}");
    // The node's translation, as the file's single precision gives it.
    for (found, want) in thread.position.into_iter().zip([0.0, 0.05, -0.4]) {
        assert!((found - want).abs() < 1e-6, "{thread:?}");
    }
    assert_eq!(thread.rotation, [0.0, 0.0, 0.0, 1.0]);
    // The model's nodes, each once, in the order of the file: a node without a name goes by
    // its mesh's, a node with neither is left out.
    assert_eq!(
        s.nodes,
        [
            "Body",
            "Compensator_LOD0",
            "Compensator_LOD1",
            "Compensator_LOD2",
            "Screw",
            "Compensator_Knob",
            "Bottle",
            "High",
            "Low",
            "socket_muzzle_thread",
            "Brake_LOD0",
            "Brake_LOD1",
        ],
        "{:?}",
        s.nodes
    );
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    // The declaration hides nothing by itself: the model measures as one without it.
    let bare = launcher(Value::Null).inspect().unwrap();
    // The finest level: the body, the compensator and its screw, the knob, the bottle's group and
    // the brakes' finest, and the node without names.
    assert_eq!(s.triangles, 144);
    assert_eq!(s.bounds.min, bare.bounds.min);
    assert_eq!(s.bounds.max, bare.bounds.max);
    assert_eq!(s.collider, bare.collider);
    assert_eq!(s.lod, bare.lod);
    assert_eq!(s.nodes, bare.nodes);
    assert!(bare.sockets["muzzle_thread"].hides.is_empty());
    // The crate of the demo has one named node and no socket.
    let crate_: &[u8] = include_bytes!("../../../../examples/assets-demo/assets/models/crate.glb");
    let s = gamecraft_project::inspect(crate_, &|_: &str| None).unwrap();
    assert!(!s.nodes.is_empty(), "{:?}", s.nodes);
    assert!(s.sockets.is_empty());
}

#[test]
fn a_hidden_node_is_left_out_at_every_level_with_what_lies_below_it() {
    let m = launcher(Value::Null);
    let all = drawn(&m, &[]);
    // Once, at each level the file draws it: the body everywhere; the compensator's finest
    // with its screw at level 0, the others standing in at their level; the knob everywhere;
    // the bottle's group and the brakes by the same rule; the node without names everywhere.
    let everywhere = |out: &BTreeMap<(usize, usize), usize>, node: usize| {
        (0..3).all(|level| out.get(&(node, level)) == Some(&1))
    };
    for node in [BODY, KNOB, 12] {
        assert!(everywhere(&all, node), "node {node}: {all:?}");
    }
    for once in [
        (FINEST, 0),
        (SCREW, 0),
        (2, 1),
        (3, 2),
        (HIGH, 0),
        (BRAKE_FINEST, 0),
    ] {
        assert_eq!(all.get(&once), Some(&1), "{once:?}: {all:?}");
    }
    for twice_coarse in [(LOW, 1), (LOW, 2), (BRAKE_COARSE, 1), (BRAKE_COARSE, 2)] {
        assert_eq!(
            all.get(&twice_coarse),
            Some(&1),
            "{twice_coarse:?}: {all:?}"
        );
    }
    assert_eq!(all.len(), 19, "{all:?}");
    // The compensator: its three levels and the screw under the finest are not drawn, at any
    // distance. The knob, whose name merely starts the same, stays.
    let hidden = drawn(&m, &["Compensator"]);
    for gone in [(FINEST, 0), (SCREW, 0), (2, 1), (3, 2)] {
        assert!(!hidden.contains_key(&gone), "{gone:?}: {hidden:?}");
    }
    assert_eq!(hidden.len(), 15, "{hidden:?}");
    assert!(
        everywhere(&hidden, KNOB) && everywhere(&hidden, BODY),
        "{hidden:?}"
    );
    // A parent hides the group below it, by `MSFT_lod`, with its coarse level outside the
    // scene; a name given on the meshes hides the nodes that show them.
    let hidden = drawn(&m, &["Compensator", "Bottle", "Brake"]);
    for gone in [
        (HIGH, 0),
        (LOW, 1),
        (LOW, 2),
        (BRAKE_FINEST, 0),
        (BRAKE_COARSE, 1),
        (BRAKE_COARSE, 2),
    ] {
        assert!(!hidden.contains_key(&gone), "{gone:?}: {hidden:?}");
    }
    assert_eq!(hidden.len(), 9, "{hidden:?}");
    // A name no node has hides nothing.
    assert_eq!(drawn(&m, &["Nothing"]), all);
}

#[test]
fn a_broken_declaration_hides_nothing_is_a_warning_and_the_socket_stays() {
    let mut m = launcher(Value::Null);
    for (declaration, kept, said) in [
        (hides(json!("Compensator")), 0, "not a list of node names"),
        (hides(json!([7, null])), 0, "not a node name"),
        (hides(json!([""])), 0, "not a node name"),
        (hides(json!(["x".repeat(129)])), 0, "not a node name"),
        (hides(json!(["Compensator", "Screw"])), 2, ""),
    ] {
        m.nodes[THREAD].extras = declaration.clone();
        let s = m.inspect().unwrap();
        let thread = &s.sockets["muzzle_thread"];
        for (found, want) in thread.position.into_iter().zip([0.0, 0.05, -0.4]) {
            assert!((found - want).abs() < 1e-6, "the socket stays: {thread:?}");
        }
        assert_eq!(
            thread.hides.len(),
            kept,
            "{declaration}: {:?}",
            thread.hides
        );
        if said.is_empty() {
            assert_eq!(thread.hides, ["Compensator", "Screw"]);
            assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
        } else {
            assert_eq!(
                s.lod.warnings.len(),
                1,
                "{declaration}: {:?}",
                s.lod.warnings
            );
            let warning = &s.lod.warnings[0];
            assert!(
                warning.contains("`socket_muzzle_thread`")
                    && warning.contains("extras.gamecraft.hides")
                    && warning.contains(said),
                "{warning}"
            );
        }
    }
    // The names that are node names are kept, the others are said.
    m.nodes[THREAD].extras = hides(json!(["Compensator", 7, ""]));
    let s = m.inspect().unwrap();
    assert_eq!(s.sockets["muzzle_thread"].hides, ["Compensator"]);
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].contains("7, \"\""),
        "{:?}",
        s.lod.warnings
    );
    // The same name twice is said once.
    m.nodes[THREAD].extras = hides(json!(["Screw", "Screw"]));
    let s = m.inspect().unwrap();
    assert_eq!(s.sockets["muzzle_thread"].hides, ["Screw"]);
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    // More names than a socket may hide: the first 32 are kept, the rest is said.
    let many: Vec<String> = (0..33).map(|i| format!("Part{i}")).collect();
    m.nodes[THREAD].extras = hides(json!(many));
    let s = m.inspect().unwrap();
    assert_eq!(s.sockets["muzzle_thread"].hides, many[..32]);
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].contains("33") && s.lod.warnings[0].contains("32"),
        "{:?}",
        s.lod.warnings
    );
    // A key that is not `hides` is not read and is said.
    m.nodes[THREAD].extras = json!({"gamecraft": {"hide": ["Compensator"]}});
    let s = m.inspect().unwrap();
    assert!(s.sockets["muzzle_thread"].hides.is_empty());
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].contains("`extras.gamecraft.hide`"),
        "{:?}",
        s.lod.warnings
    );
    // `gamecraft` that is not an object is said.
    m.nodes[THREAD].extras = json!({"gamecraft": "Compensator"});
    let s = m.inspect().unwrap();
    assert!(s.sockets["muzzle_thread"].hides.is_empty());
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].contains("not an object"),
        "{:?}",
        s.lod.warnings
    );
    // A declaration on a node that is no socket is not read.
    m.nodes[THREAD].extras = Value::Null;
    m.nodes[BODY].extras = hides(json!("broken"));
    let s = m.inspect().unwrap();
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    assert!(s.sockets["muzzle_thread"].hides.is_empty());
}

const RECEIVER: usize = 0;
const STOCK0: usize = 3;
const LEVER0: usize = 6;
const PIVOT: usize = 9;
const LEAF0: usize = 10;
const TUBE: usize = 13;

/// A rifle the way a pack builds one: every body is a node per level that stands at its
/// pivot (its geometry lies about its own origin, so an animation turns or slides it there),
/// the levels of a body beside each other at the root of the scene, all of one material per
/// group of bodies; a sight whose leaf is a moving part below a pivot of its own, turned as
/// folded; a socket on the buffer tube whose `hides` names the bodies a stock mounted there
/// replaces, by the name of the object (the levels are found from it).
fn rifle(declaration: Value) -> Model {
    let stock = [0.0, 0.052, 0.172];
    let lever = [-0.012, 0.049, 0.19];
    let fold = 0.5f64.sqrt();
    let mut tube = Node::new("socket_buffer_tube", None).at(0.0, 0.052, 0.2631);
    tube.extras = declaration;
    let mut m = Model::new(
        &[Mesh(3), Mesh(2), Mesh(1)],
        vec![
            Node::new("receiver_LOD0", Some(0)),
            Node::new("receiver_LOD1", Some(1)),
            Node::new("receiver_LOD2", Some(2)),
            Node::new("stock_LOD0", Some(0)).at(stock[0], stock[1], stock[2]),
            Node::new("stock_LOD1", Some(1)).at(stock[0], stock[1], stock[2]),
            Node::new("stock_LOD2", Some(2)).at(stock[0], stock[1], stock[2]),
            Node::new("stock_lever_LOD0", Some(0)).at(lever[0], lever[1], lever[2]),
            Node::new("stock_lever_LOD1", Some(1)).at(lever[0], lever[1], lever[2]),
            Node::new("stock_lever_LOD2", Some(2)).at(lever[0], lever[1], lever[2]),
            Node::new("pivot_sight", None)
                .at(0.0, 0.089, 0.0308)
                .children(&[LEAF0, LEAF0 + 1, LEAF0 + 2]),
            Node::new("sight_leaf_LOD0", Some(0)).rotated([fold, 0.0, 0.0, fold]),
            Node::new("sight_leaf_LOD1", Some(1)).rotated([fold, 0.0, 0.0, fold]),
            Node::new("sight_leaf_LOD2", Some(2)).rotated([fold, 0.0, 0.0, fold]),
            tube,
        ],
        &[
            RECEIVER,
            RECEIVER + 1,
            RECEIVER + 2,
            STOCK0,
            STOCK0 + 1,
            STOCK0 + 2,
            LEVER0,
            LEVER0 + 1,
            LEVER0 + 2,
            PIVOT,
            TUBE,
        ],
    );
    m.mesh_names = (0..3)
        .map(|_| "receiver".to_string())
        .chain((0..3).map(|_| "stock".to_string()))
        .chain((0..3).map(|_| "stock_lever".to_string()))
        .chain((0..3).map(|_| "sight_leaf".to_string()))
        .collect();
    m
}

#[test]
fn a_body_standing_at_its_pivot_is_hidden_with_its_levels_and_what_lies_below_it() {
    const NAMES: [&str; 3] = ["stock", "stock_lever", "sight_leaf"];
    let declaration = hides(json!(NAMES));
    // The host reads the declaration off the socket, and names the bodies the declaration
    // may name (the nodes of the file, each once).
    let s = rifle(declaration.clone()).inspect().unwrap();
    assert_eq!(s.sockets["buffer_tube"].hides, NAMES);
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    // (The nodes are listed as the file names them: `stock_LOD0`; the declaration names the
    // object, `stock`, and the levels are found from it.)
    for name in ["stock_LOD0", "stock_lever_LOD2", "sight_leaf_LOD1"] {
        assert!(s.nodes.iter().any(|n| n == name), "{name}: {:?}", s.nodes);
    }
    let m = rifle(declaration);
    let all = drawn(&m, &[]);
    // Without a mount: every body at every level, the leaf turned as folded below its pivot.
    for body in [RECEIVER, STOCK0, LEVER0, LEAF0] {
        for (node, level) in [(body, 0), (body + 1, 1), (body + 2, 2)] {
            assert_eq!(all.get(&(node, level)), Some(&1), "{all:?}");
        }
    }
    assert_eq!(all.len(), 12, "{all:?}");
    // The mount's names hide the bodies that stand at their pivots as they hide a body at
    // the origin: their node at every level, wherever it stands in the scene, and the leaf
    // under the sight's pivot with them. The receiver stays, at every level.
    let hidden = drawn(&m, &NAMES);
    for body in [STOCK0, LEVER0, LEAF0] {
        for (node, level) in [(body, 0), (body + 1, 1), (body + 2, 2)] {
            assert!(
                !hidden.contains_key(&(node, level)),
                "node {node} at level {level} is drawn: {hidden:?}"
            );
        }
    }
    // The receiver stays: its finest at level 0, the others standing in at theirs.
    assert_eq!(hidden.len(), 3, "{hidden:?}");
    for stays in [(RECEIVER, 0), (RECEIVER + 1, 1), (RECEIVER + 2, 2)] {
        assert_eq!(hidden.get(&stays), Some(&1), "{hidden:?}");
    }
    // A pivot's name hides everything below it, the leaf of every level.
    assert_eq!(drawn(&m, &["pivot_sight"]), drawn(&m, &["sight_leaf"]));
    // A body is hidden by the name of its object (the levels are found from it) and by the
    // name of its node.
    assert_eq!(drawn(&m, &["stock"]), drawn(&m, &["stock_LOD0"]));
    assert!(!drawn(&m, &["stock"]).contains_key(&(STOCK0, 0)));
    let stock = drawn(&m, &["stock"]);
    assert!(stock.contains_key(&(LEVER0, 0)), "{stock:?}");
}
