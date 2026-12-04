//! Sockets of a model as the host reads them (`gamecraft_project::lod::declared`,
//! `ModelSummary::sockets`): every node named `socket_<name>` of the scene with its position and
//! full rotation in the asset's own axes, nested nodes included; a name used twice keeps the
//! first; a node outside the scene is no socket. What a socket declares in the `extras` of its
//! node: the sockets a mount on it covers (`extras.gamecraft.covers`; `hides` is
//! `tests/hidden_nodes.rs`), and a broken declaration a warning that covers nothing. The
//! models are built in the test (`common/gltf.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use crate::common;

use common::gltf::{Mesh, Model, Node};
use gamecraft_math::{DMat4, DQuat, DVec3};
use gamecraft_project::{ColliderSource, inspect};
use serde_json::{Value, json};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

/// A unit quaternion `[x, y, z, w]` for a turn of `deg` about the axis (`ax`, `ay`, `az`).
fn turn(deg: f64, ax: f64, ay: f64, az: f64) -> [f64; 4] {
    let half = deg * std::f64::consts::PI / 360.0;
    let (s, c) = gamecraft_math::Portable::psin_cos(half);
    [ax * s, ay * s, az * s, c]
}

#[test]
fn socket_nodes_give_their_frames_in_the_asset_s_axes() {
    // A body (turned 10 degrees) carries `socket_rail` on top, rolled 90 degrees about its
    // length, and under it `socket_top`, a little forward; `socket_side` hangs off the body.
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("Body", Some(0))
                .at(1.0, 2.0, 3.0)
                .turned(10.0)
                .children(&[1, 3]),
            Node::new("socket_rail", None)
                .at(0.0, 1.0, 0.0)
                .rotated(turn(90.0, 0.0, 0.0, 1.0))
                .children(&[2]),
            Node::new("socket_top", None).at(0.0, 0.05, 0.2),
            Node::new("socket_side", None).at(-0.3, 0.6, 0.1),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    let names: Vec<&str> = s.sockets.keys().map(String::as_str).collect();
    assert_eq!(names, ["rail", "side", "top"], "{:?}", s.sockets);
    let rail = &s.sockets["rail"];
    let top = &s.sockets["top"];
    // Composed with glam, operation for operation: the body's frame, then the socket's.
    let body = DMat4::from_rotation_translation(
        DQuat::from_rotation_y(gamecraft_math::deg_to_rad(10.0)),
        DVec3::new(1.0, 2.0, 3.0),
    );
    let roll = turn(90.0, 0.0, 0.0, 1.0);
    let rail_frame = body
        * DMat4::from_rotation_translation(
            DQuat::from_xyzw(roll[0], roll[1], roll[2], roll[3]),
            DVec3::new(0.0, 1.0, 0.0),
        );
    let (_, r, t) = rail_frame.to_scale_rotation_translation();
    for k in 0..4 {
        assert!(
            (rail.rotation[k] - r.to_array()[k]).abs() < 1e-5,
            "the roll is kept whole: {rail:?}"
        );
    }
    for k in 0..3 {
        assert!(close(rail.position[k], t.to_array()[k]), "{rail:?}");
    }
    assert!(
        close(rail.position[0], 1.0)
            && close(rail.position[1], 3.0)
            && close(rail.position[2], 3.0),
        "{rail:?}"
    );
    // The top: under the rolled rail, so its 0.05 up is the body's -x (before its turn).
    let top_frame =
        rail_frame * DMat4::from_rotation_translation(DQuat::IDENTITY, DVec3::new(0.0, 0.05, 0.2));
    let (_, r2, t2) = top_frame.to_scale_rotation_translation();
    for k in 0..4 {
        assert!((top.rotation[k] - r2.to_array()[k]).abs() < 1e-5, "{top:?}");
    }
    for k in 0..3 {
        assert!(close(top.position[k], t2.to_array()[k]), "{top:?}");
    }
    assert!(
        top.position[0] < 1.0 && close(top.position[1], 3.0) && top.position[2] > 3.2,
        "forward and to the left: {top:?}"
    );
    // Sockets are not drawn and are not colliders: the triangles, the bounds and the collider
    // are the body's alone.
    assert_eq!(s.triangles, 12);
    assert_eq!(s.meshes, 1);
    let body_only = Model::new(
        &[Mesh(1)],
        vec![Node::new("Body", Some(0)).at(1.0, 2.0, 3.0).turned(10.0)],
        &[0],
    )
    .inspect()
    .unwrap();
    assert_eq!(s.bounds.min, body_only.bounds.min);
    assert_eq!(s.bounds.max, body_only.bounds.max);
    assert_eq!(s.collider.source, ColliderSource::Meshes);
    assert_eq!(s.collider.parts.len(), 1);
}

#[test]
fn a_name_used_twice_keeps_the_first_and_a_node_outside_the_scene_is_no_socket() {
    let mut m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("socket_rail", None).at(0.0, 1.0, 0.0),
            Node::new("socket_rail", None).at(5.0, 5.0, 5.0),
            Node::new("socket_lost", None).at(9.0, 9.0, 9.0),
            Node::new("Body", Some(0)).children(&[0, 1]),
        ],
        &[3],
    );
    let s = m.inspect().unwrap();
    assert_eq!(s.sockets.len(), 1, "{:?}", s.sockets);
    assert_eq!(s.sockets["rail"].position, [0.0, 1.0, 0.0]);
    // A socket whose name is not a plain name is no socket; so is `socket_` alone.
    m.nodes[2].name = "socket_".into();
    m.nodes[0].name = "socket_with space".into();
    m.nodes[3].children = vec![0, 2];
    m.roots = vec![3];
    let s = m.inspect().unwrap();
    assert!(s.sockets.is_empty(), "{:?}", s.sockets);
    // The crate and the models of the demo: no sockets.
    let crate_: &[u8] = include_bytes!("../../../../examples/assets-demo/assets/models/crate.glb");
    assert!(inspect(crate_, &|_: &str| None).unwrap().sockets.is_empty());
}

#[test]
fn a_socket_under_a_parent_scaled_per_axis_keeps_the_turns_and_its_place() {
    // A body scaled [2, 1, 0.5] and turned 20 degrees carries `socket_arm` at (1, 2, 3) in
    // the body, turned 30 degrees about z (a right angle would only swap the axes, and
    // leave no shear to find).
    let m = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("Body", Some(0))
                .at(5.0, 0.0, -4.0)
                .turned(20.0)
                .scaled3([2.0, 1.0, 0.5])
                .children(&[1]),
            Node::new("socket_arm", None)
                .at(1.0, 2.0, 3.0)
                .rotated(turn(30.0, 0.0, 0.0, 1.0)),
        ],
        &[0],
    );
    let s = m.inspect().unwrap();
    let arm = &s.sockets["arm"];
    // The turn is the body's and then the socket's own: the scales play no part. (Read
    // back from the matrix they shear, the turn would be neither.)
    let want = DQuat::from_rotation_y(gamecraft_math::deg_to_rad(20.0))
        * DQuat::from_array(turn(30.0, 0.0, 0.0, 1.0));
    for k in 0..4 {
        assert!(close(arm.rotation[k], want.to_array()[k]), "{arm:?}");
    }
    // The place is in the scaled body.
    let body = DMat4::from_scale_rotation_translation(
        DVec3::new(2.0, 1.0, 0.5),
        DQuat::from_rotation_y(gamecraft_math::deg_to_rad(20.0)),
        DVec3::new(5.0, 0.0, -4.0),
    );
    let at = body.transform_point3(DVec3::new(1.0, 2.0, 3.0));
    for k in 0..3 {
        assert!(close(arm.position[k], at.to_array()[k]), "{arm:?}");
    }
}

/// A receiver with a top rail in two stretches, `socket_rail_top` (with `declaration` on it) and
/// `socket_rail_top_rear`, a left rail, a bottom rail that lies outside the scene (no socket),
/// and `extra` more sockets, `s0`, `s1`, ...
fn rail(declaration: Value, extra: usize) -> Model {
    let mut top = Node::new("socket_rail_top", None).at(0.0, 0.083, -0.042);
    top.extras = declaration;
    let mut nodes = vec![
        Node::new("Body", Some(0)),
        top,
        Node::new("socket_rail_top_rear", None).at(0.0, 0.083, 0.038),
        Node::new("socket_rail_left", None).at(-0.031, 0.052, -0.232),
        Node::new("socket_rail_bottom", None).at(0.0, 0.019, -0.232),
    ];
    let mut roots = vec![0, 1, 2, 3];
    for i in 0..extra {
        roots.push(nodes.len());
        nodes.push(Node::new(&format!("socket_s{i}"), None).at(0.1 * i as f64, 0.1, 0.0));
    }
    Model::new(&[Mesh(1)], nodes, &roots)
}

#[test]
fn a_socket_declares_the_sockets_a_mount_on_it_covers() {
    let covers = |names: Value| json!({"gamecraft": {"covers": names}});
    let s = rail(covers(json!(["rail_top_rear", "rail_left"])), 0)
        .inspect()
        .unwrap();
    let names: Vec<&str> = s.sockets.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        ["rail_left", "rail_top", "rail_top_rear"],
        "{:?}",
        s.sockets
    );
    // Each name once, as the declaration gives them; the socket hides nothing; the other
    // sockets cover nothing.
    assert_eq!(
        s.sockets["rail_top"].covers,
        ["rail_top_rear", "rail_left"],
        "{:?}",
        s.sockets
    );
    assert!(s.sockets["rail_top"].hides.is_empty());
    for other in ["rail_top_rear", "rail_left"] {
        assert!(s.sockets[other].covers.is_empty(), "{other}");
    }
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    // The declaration changes nothing else: the model measures as one without it.
    let bare = rail(Value::Null, 0).inspect().unwrap();
    assert!(bare.sockets["rail_top"].covers.is_empty());
    assert_eq!(s.triangles, bare.triangles);
    assert_eq!(s.bounds.min, bare.bounds.min);
    assert_eq!(s.bounds.max, bare.bounds.max);
    assert_eq!(s.lod, bare.lod);
    assert_eq!(s.nodes, bare.nodes);
    for (name, socket) in &s.sockets {
        let other = &bare.sockets[name];
        assert_eq!(socket.position, other.position, "{name}");
        assert_eq!(socket.rotation, other.rotation, "{name}");
    }
    // Both declarations on one socket: `hides` and `covers` are read apart.
    let s = rail(
        json!({"gamecraft": {"hides": ["Body"], "covers": ["rail_top_rear"]}}),
        0,
    )
    .inspect()
    .unwrap();
    assert_eq!(s.sockets["rail_top"].hides, ["Body"]);
    assert_eq!(s.sockets["rail_top"].covers, ["rail_top_rear"]);
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    // What is broken in a declaration is said and covers nothing; the socket stays.
    for (declaration, said) in [
        (covers(json!("rail_top_rear")), "not a list of socket names"),
        (covers(json!([7, null])), "not a socket name"),
        (covers(json!([""])), "not a socket name"),
        (covers(json!(["rail top"])), "not a socket name"),
        (covers(json!(["x".repeat(65)])), "not a socket name"),
        (json!({"gamecraft": "rail_top_rear"}), "not an object"),
        (
            json!({"gamecraft": {"cover": ["rail_top_rear"]}}),
            "is not read; did you mean `covers`?",
        ),
    ] {
        let s = rail(declaration.clone(), 0).inspect().unwrap();
        let top = &s.sockets["rail_top"];
        assert!(top.covers.is_empty(), "{declaration}: {:?}", top.covers);
        for (found, want) in top.position.into_iter().zip([0.0, 0.083, -0.042]) {
            assert!((found - want).abs() < 1e-6, "the socket stays: {top:?}");
        }
        assert_eq!(
            s.lod.warnings.len(),
            1,
            "{declaration}: {:?}",
            s.lod.warnings
        );
        let warning = &s.lod.warnings[0];
        assert!(
            warning.contains("`socket_rail_top`") && warning.contains(said),
            "{declaration}: {warning}"
        );
    }
    // The names that are socket names are kept, the others are said.
    let s = rail(covers(json!(["rail_top_rear", 7, ""])), 0)
        .inspect()
        .unwrap();
    assert_eq!(s.sockets["rail_top"].covers, ["rail_top_rear"]);
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].contains("7, \"\""),
        "{:?}",
        s.lod.warnings
    );
    // The same name twice is kept once.
    let s = rail(covers(json!(["rail_left", "rail_left"])), 0)
        .inspect()
        .unwrap();
    assert_eq!(s.sockets["rail_top"].covers, ["rail_left"]);
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    // A name that is no other socket of the model (one that is not there, one whose node is
    // outside the scene, the socket itself) is said and left out; the others are kept.
    let s = rail(
        covers(json!(["rail_top_rear", "rail_bottom", "nope", "rail_top"])),
        0,
    )
    .inspect()
    .unwrap();
    assert_eq!(s.sockets["rail_top"].covers, ["rail_top_rear"]);
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    let warning = &s.lod.warnings[0];
    assert!(
        warning.contains("`socket_rail_top`")
            && warning.contains("extras.gamecraft.covers")
            && warning.contains("`rail_bottom`, `nope`, `rail_top`"),
        "{warning}"
    );
    // More names than a socket may cover: the first 32 are kept, the rest is said.
    let mut many = vec!["rail_top_rear".to_string(), "rail_left".to_string()];
    many.extend((0..41).map(|i| format!("s{i}")));
    let s = rail(covers(json!(many)), 41).inspect().unwrap();
    assert_eq!(s.sockets["rail_top"].covers, many[..32]);
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].contains("43") && s.lod.warnings[0].contains("32"),
        "{:?}",
        s.lod.warnings
    );
}

/// A socket node's `extras.gamecraft` key the engine does not read is a pack's own note
/// beside its data (2026-12-04, a game's request): kept by the summary under the node, said
/// once by `model check`, and no warning. A key that looks like a misspelling of `hides` or
/// `covers` still warns, with the nearest name. The hold, a reticle and a part's material are
/// read on any node, a socket's included.
#[test]
fn a_key_the_engine_does_not_read_is_the_pack_s_note_and_a_misspelling_still_warns() {
    // A game's sockets carry the hand each was for and where its numbers came from.
    let s = rail(
        json!({"gamecraft": {"hand": "right", "source": "m249 v3"}}),
        0,
    )
    .inspect()
    .unwrap();
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    assert_eq!(
        s.unread["socket_rail_top"],
        ["hand", "source"],
        "the keys are the pack's notes, each once"
    );
    assert_eq!(s.unread.len(), 1);
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
    assert!(
        s.sockets["rail_top"].covers.is_empty(),
        "a key nobody reads hides and covers nothing"
    );
    // Read on a socket node like on any other: the hold, a reticle, a part's material.
    let s = rail(
        json!({"gamecraft": {
            "hold": {"eye_relief_m": 0.07},
            "reticle": {"shape": "dot", "aperture_m": 0.012},
            "material": "steel",
            "hides": ["Body"],
        }}),
        0,
    )
    .inspect()
    .unwrap();
    assert!(s.unread.is_empty(), "{:?}", s.unread);
    assert!((s.held.hold().eye_relief_m - 0.07).abs() < 1e-9);
    assert_eq!(s.reticles.len(), 1);
    assert_eq!(s.sockets["rail_top"].hides, ["Body"]);
    // Misspellings of the keys that are read: a warning each, with the nearest name.
    for (key, nearest) in [
        ("hide", "hides"),
        ("Hide", "hides"),
        ("hids", "hides"),
        ("cover", "covers"),
        ("COVERS", "covers"),
        ("civers", "covers"),
    ] {
        let s = rail(json!({"gamecraft": {key: ["Body"]}}), 0)
            .inspect()
            .unwrap();
        assert_eq!(s.lod.warnings.len(), 1, "{key}: {:?}", s.lod.warnings);
        let warning = &s.lod.warnings[0];
        assert!(
            warning.contains(&format!("`extras.gamecraft.{key}` is not read"))
                && warning.contains(&format!("did you mean `{nearest}`?")),
            "{key}: {warning}"
        );
        assert!(s.unread.is_empty(), "{key}: {:?}", s.unread);
    }
    // Two edits is another word: a note.
    let s = rail(
        json!({"gamecraft": {"hides_all": ["Body"], "hidden": ["Body"]}}),
        0,
    )
    .inspect()
    .unwrap();
    assert!(s.lod.warnings.is_empty(), "{:?}", s.lod.warnings);
    // (The reader walks the extras sorted by key, as `serde_json` keeps them.)
    assert_eq!(s.unread["socket_rail_top"], ["hidden", "hides_all"]);
}
