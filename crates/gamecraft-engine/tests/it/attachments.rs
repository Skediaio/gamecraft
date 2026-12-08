//! Attachments through the commands: a mount tree is added, listed with where each attachment
//! lands (a two-deep chain to a millimetre and a hundredth of a degree, through a socket rolled
//! 90 degrees), swapped at depth 2 while depth 1 stays, removed leaf first or with `cascade`;
//! an unknown socket is an error listing the sockets, an occupied socket is refused; a socket
//! is named by itself or by its glTF node (`socket_rail_top`); a model the host did not
//! measure is refused by add and by set, and nothing mounts on it; the file
//! says the tree and nothing for a world without one; while playing the game master mounts and
//! the tree is placed on the running world; hostile parameters change nothing.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, snapshot};
use gamecraft_engine::Session;
use gamecraft_world::attachments::{Attachment, MAX_ATTACHMENT_DEPTH};
use gamecraft_world::{Component, Model, Socket, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ROLL_Z: [f64; 4] = [
    0.0,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
    std::f64::consts::FRAC_1_SQRT_2,
];
const IDENTITY: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

fn socket(position: [f64; 3], rotation: [f64; 4]) -> Socket {
    Socket {
        position,
        rotation,
        hides: Vec::new(),
        joint: None,
        local: Default::default(),
        covers: Vec::new(),
    }
}

/// The sockets of the three test models, as a host measures them.
fn sockets() -> BTreeMap<String, BTreeMap<String, Socket>> {
    [
        (
            "models/base.glb".to_string(),
            [
                ("rail_top".to_string(), socket([0.0, 1.0, 0.0], ROLL_Z)),
                ("rail_left".to_string(), socket([-0.3, 0.6, 0.1], IDENTITY)),
            ]
            .into_iter()
            .collect(),
        ),
        (
            "models/adapter.glb".to_string(),
            [("top".to_string(), socket([0.0, 0.05, 0.2], IDENTITY))]
                .into_iter()
                .collect(),
        ),
        ("models/optic.glb".to_string(), BTreeMap::new()),
        // Models the host measured that have no sockets.
        ("models/torch.glb".to_string(), BTreeMap::new()),
        ("models/suppressor.glb".to_string(), BTreeMap::new()),
        ("models/red_dot.glb".to_string(), BTreeMap::new()),
        ("models/other.glb".to_string(), BTreeMap::new()),
        // A link with one socket, for a deep chain; a relay with the adapter's socket.
        (
            "models/link.glb".to_string(),
            [("next".to_string(), socket([0.0, 0.5, 0.0], IDENTITY))]
                .into_iter()
                .collect(),
        ),
        (
            "models/relay.glb".to_string(),
            [("top".to_string(), socket([0.0, 0.1, 0.3], IDENTITY))]
                .into_iter()
                .collect(),
        ),
        // A socket turned about x, by a right angle and by half a right angle.
        (
            "models/tilted.glb".to_string(),
            [("side".to_string(), socket([0.0, 1.0, 0.0], ROLL_X))]
                .into_iter()
                .collect(),
        ),
        (
            "models/tilted45.glb".to_string(),
            [("side".to_string(), socket([0.0, 1.0, 0.0], TILT_X))]
                .into_iter()
                .collect(),
        ),
    ]
    .into_iter()
    .collect()
}

/// A turn of 90 degrees about +X.
const ROLL_X: [f64; 4] = [
    std::f64::consts::FRAC_1_SQRT_2,
    0.0,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
];
/// A turn of 45 degrees about +X.
const TILT_X: [f64; 4] = [0.3826834323650897, 0.0, 0.0, 0.9238795325112867];

/// A socket at `position`, turned by `rotation`, that hides the nodes `names` of its model
/// while something is mounted on it.
fn hiding(position: [f64; 3], rotation: [f64; 4], names: &[&str]) -> Socket {
    Socket {
        position,
        rotation,
        hides: names.iter().map(|n| n.to_string()).collect(),
        joint: None,
        local: Default::default(),
        covers: Vec::new(),
    }
}

/// The sockets as a host measured them off files whose sockets declare what a mount hides:
/// the base's `muzzle_thread` hides its flash hider and its sights, `rail_top` its sights,
/// `rail_left` nothing; the adapter's `top` hides the adapter's own cap.
fn declaring() -> BTreeMap<String, BTreeMap<String, Socket>> {
    let mut measured = sockets();
    measured.get_mut("models/base.glb").unwrap().insert(
        "muzzle_thread".to_string(),
        hiding([0.0, 0.05, -0.4], IDENTITY, &["Compensator", "Sights"]),
    );
    measured
        .get_mut("models/base.glb")
        .unwrap()
        .get_mut("rail_top")
        .unwrap()
        .hides = vec!["Sights".to_string()];
    measured
        .get_mut("models/adapter.glb")
        .unwrap()
        .get_mut("top")
        .unwrap()
        .hides = vec!["Cap".to_string()];
    measured
}

/// A session with a flat terrain, a base entity turned 30 degrees with its model twice as
/// large, and the sockets handed over.
fn with_base() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut s = Session::new(w);
    s.run(
        "entity.add",
        &json!({"name": "Base", "position": [10, 0, 20], "rotation_y_deg": 30,
                 "components": [{"type": "model", "asset": "models/base.glb", "scale": 2}]}),
    )
    .unwrap();
    s.set_model_sockets(sockets());
    s
}

/// Mounts the adapter on `rail_top` and the optic on the adapter's `top`.
fn with_chain() -> Session {
    let mut s = with_base();
    s.run(
        "attachment.add",
        &json!({"entity": "Base", "socket": "rail_top", "asset": "models/adapter.glb", "scale": 2}),
    )
    .unwrap();
    s.run(
        "attachment.add",
        &json!({"entity": "Base", "path": ["rail_top"], "socket": "top", "asset": "models/optic.glb", "scale": 0.5}),
    )
    .unwrap();
    s
}

fn tree_of(answer: &Value, entity: &str) -> Value {
    answer["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == entity)
        .unwrap_or_else(|| panic!("no tree for {entity}: {answer}"))
        .clone()
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn a_socket_under_a_joint_is_listed_with_it_and_mounts_as_before() {
    let mut s = with_chain();
    // The base's top rail lies under a joint of its skeleton (a hand); nothing else does.
    let mut measured = sockets();
    measured
        .get_mut("models/base.glb")
        .unwrap()
        .get_mut("rail_top")
        .unwrap()
        .joint = Some("hand_r".to_string());
    s.set_model_sockets(measured);
    let list = s.run("attachment.list", &json!({})).unwrap();
    let tree = tree_of(&list, "Base");
    assert_eq!(tree["sockets"], json!(["rail_left", "rail_top"]));
    assert_eq!(tree["under_joint"], json!({"rail_top": "hand_r"}));
    // The adapter's own socket follows no joint; the mount itself is where it was (on top of
    // the base at its scale).
    let adapter = &tree["attachments"][0];
    assert_eq!(adapter["under_joint"], json!({}));
    assert_eq!(adapter["position"], json!([10.0, 2.0, 20.0]));
}

#[test]
fn a_chain_is_mounted_listed_swapped_and_removed() {
    let mut s = with_chain();
    // The list: the tree with the path and the place of every attachment.
    let list = s.run("attachment.list", &json!({})).unwrap();
    let tree = tree_of(&list, "Base");
    assert_eq!(tree["asset"], "models/base.glb");
    assert_eq!(tree["sockets"], json!(["rail_left", "rail_top"]));
    let adapter = &tree["attachments"][0];
    assert_eq!(adapter["path"], json!(["rail_top"]));
    assert_eq!(adapter["asset"], "models/adapter.glb");
    assert_eq!(adapter["sockets"], json!(["top"]));
    assert_eq!(
        adapter["attachments"][0]["path"],
        json!(["rail_top", "top"])
    );
    assert_eq!(adapter["attachments"][0]["sockets"], json!([]));
    // Depth 1: on top of the base at its scale, rolled 90 degrees, turned with it.
    let p = adapter["position"].as_array().unwrap();
    assert!(
        close(p[0].as_f64().unwrap(), 10.0, 1e-9)
            && close(p[1].as_f64().unwrap(), 2.0, 1e-9)
            && close(p[2].as_f64().unwrap(), 20.0, 1e-9),
        "{adapter}"
    );
    for ws in adapter["world_scale"].as_array().unwrap() {
        assert!(close(ws.as_f64().unwrap(), 4.0, 1e-9), "{adapter}");
    }
    let r = adapter["rotation"].as_array().unwrap();
    // ry(30) * rz(90): its parts from the half angles.
    let (s30, c30) = gamecraft_math::Portable::psin_cos(gamecraft_math::deg_to_rad(15.0));
    let want = [
        s30 * std::f64::consts::FRAC_1_SQRT_2,
        s30 * std::f64::consts::FRAC_1_SQRT_2,
        c30 * std::f64::consts::FRAC_1_SQRT_2,
        c30 * std::f64::consts::FRAC_1_SQRT_2,
    ];
    for k in 0..4 {
        // A hundredth of a degree is about 1e-4 in a quaternion's part.
        assert!(close(r[k].as_f64().unwrap(), want[k], 1e-4), "{adapter}");
    }
    // Depth 2: the optic on the adapter's top: to a millimetre.
    let optic = &adapter["attachments"][0];
    let p = optic["position"].as_array().unwrap();
    assert!(close(p[0].as_f64().unwrap(), 10.2268, 1e-3), "{optic}");
    assert!(close(p[1].as_f64().unwrap(), 2.0, 1e-3), "{optic}");
    assert!(close(p[2].as_f64().unwrap(), 20.7928, 1e-3), "{optic}");
    for ws in optic["world_scale"].as_array().unwrap() {
        assert!(close(ws.as_f64().unwrap(), 2.0, 1e-9), "{optic}");
    }
    // One entity's tree only.
    let one = s
        .run("attachment.list", &json!({"entity": "Base"}))
        .unwrap();
    assert_eq!(one["entities"].as_array().unwrap().len(), 1);
    // The file says the tree, readably.
    let e = s.run("entity.get", &json!({"id": "Base"})).unwrap();
    assert_eq!(
        e["components"][0]["attachments"][0]["attachments"][0]["asset"],
        "models/optic.glb"
    );
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"attachments\""), "{text}");

    // Swapping at depth 2 keeps depth 1.
    let swapped = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["rail_top", "top"], "asset": "models/red_dot.glb"}),
        )
        .unwrap();
    assert_eq!(swapped["asset"], "models/red_dot.glb");
    assert_eq!(swapped["path"], json!(["rail_top", "top"]));
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    assert_eq!(
        tree["attachments"][0]["asset"], "models/adapter.glb",
        "depth 1 stays"
    );
    assert_eq!(
        tree["attachments"][0]["attachments"][0]["asset"],
        "models/red_dot.glb"
    );
    assert_eq!(
        tree["attachments"][0]["attachments"][0]["scale"], 0.5,
        "the scale stays"
    );

    // Removing one that holds attachments is refused; the leaf goes; then the adapter.
    let before = snapshot(&s);
    let e = s
        .run(
            "attachment.remove",
            &json!({"entity": "Base", "path": ["rail_top"]}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.starts_with("attachment.remove: ")
            && e.contains("holds 1 attachments")
            && e.contains("cascade"),
        "{e}"
    );
    assert_eq!(snapshot(&s), before);
    let removed = s
        .run(
            "attachment.remove",
            &json!({"entity": "Base", "path": ["rail_top", "top"]}),
        )
        .unwrap();
    assert_eq!(removed["removed"], 1);
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    assert_eq!(tree["attachments"][0]["attachments"], json!([]));
    // Mount again and take the whole branch along.
    s.run(
        "attachment.add",
        &json!({"entity": "Base", "path": ["rail_top"], "socket": "top", "asset": "models/optic.glb"}),
    )
    .unwrap();
    let removed = s
        .run(
            "attachment.remove",
            &json!({"entity": "Base", "path": ["rail_top"], "cascade": true}),
        )
        .unwrap();
    assert_eq!(removed["removed"], 2);
    let list = s.run("attachment.list", &json!({})).unwrap();
    assert_eq!(list["entities"], json!([]), "nothing mounted: not listed");
    // Each command is one undo step, back to a world without attachments (and without the text).
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("attachments"), "{text}");
}

#[test]
fn the_sockets_are_checked_and_listed() {
    let mut s = with_base();
    // An unknown socket: the sockets the model has.
    let e = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_bottom", "asset": "models/adapter.glb"}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("`rail_bottom`") && e.contains("rail_left, rail_top"),
        "{e}"
    );
    // A model without sockets says none; an asset whose sockets are unknown says so.
    s.run(
        "attachment.add",
        &json!({"entity": "Base", "socket": "rail_top", "asset": "models/adapter.glb"}),
    )
    .unwrap();
    // Nothing can be mounted on a model whose sockets were not measured. attachment.add
    // refuses to mount such a model
    // (a_model_the_host_did_not_measure_is_refused_by_add_and_set), so it is mounted as data.
    {
        let mut w = s.document().clone();
        let id = w.entities().find(|e| e.name == "Base").unwrap().id;
        let mut model = w.entity(id).unwrap().model().unwrap().clone();
        model.attachments[0].asset = "models/unmeasured.glb".to_string();
        w.entity_mut(id)
            .unwrap()
            .set_component(Component::Model(model));
        s.replace_document(w);
    }
    let e = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "path": ["rail_top"], "socket": "top", "asset": "models/x.glb"}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("`models/unmeasured.glb`")
            && e.contains("not known")
            && e.contains("nothing can be mounted"),
        "{e}"
    );
    // The measured adapter back on the socket.
    {
        let mut w = s.document().clone();
        let id = w.entities().find(|e| e.name == "Base").unwrap().id;
        let mut model = w.entity(id).unwrap().model().unwrap().clone();
        model.attachments[0].asset = "models/adapter.glb".to_string();
        w.entity_mut(id)
            .unwrap()
            .set_component(Component::Model(model));
        s.replace_document(w);
    }
    // An occupied socket is refused, and so is the same name twice in a file.
    let before = snapshot(&s);
    let e = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_top", "asset": "models/other.glb"}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("`rail_top`") && e.contains("already holds") && e.contains("attachment.set"),
        "{e}"
    );
    assert_eq!(snapshot(&s), before);
    // Bad paths and parameters name them.
    for (command, params, needles) in [
        (
            "attachment.add",
            json!({"entity": "Base", "socket": "rail_left", "asset": "models/a.obj"}),
            &["`asset`"][..],
        ),
        (
            "attachment.add",
            json!({"entity": "Base", "socket": "with space", "asset": "models/a.glb"}),
            &["`socket` is not a socket name"][..],
        ),
        (
            "attachment.add",
            json!({"entity": "Base", "socket": "rail_left", "asset": "models/a.glb", "path": ["nope"]}),
            &["`nope`"][..],
        ),
        (
            "attachment.add",
            json!({"entity": "Nobody", "socket": "rail_left", "asset": "models/a.glb"}),
            &["Nobody"][..],
        ),
        (
            "attachment.add",
            json!({"socket": "rail_left", "asset": "models/a.glb"}),
            &["missing `entity`"][..],
        ),
        (
            "attachment.add",
            json!({"entity": "Base", "socket": "rail_left", "asset": "models/a.glb", "scale": 0}),
            &["scale"][..],
        ),
        (
            "attachment.set",
            json!({"entity": "Base", "path": [], "asset": "models/a.glb"}),
            &["`path` names the attachment"][..],
        ),
        (
            "attachment.set",
            json!({"entity": "Base", "path": ["rail_top", "nope"], "asset": "models/a.glb"}),
            &["`nope`"][..],
        ),
        (
            "attachment.remove",
            json!({"entity": "Base", "path": ["rail_left"]}),
            &["no attachment is mounted"][..],
        ),
        (
            "attachment.list",
            json!({"entity": "Nobody"}),
            &["Nobody"][..],
        ),
    ] {
        refuse(&mut s, command, params, needles);
    }
    // An entity without a model carries nothing.
    s.run(
        "entity.add",
        &json!({"name": "Rock", "position": [0, 0, 0]}),
    )
    .unwrap();
    let e = s
        .run("attachment.list", &json!({"entity": "Rock"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("has no `model` component"), "{e}");
    let e = s
        .run(
            "attachment.add",
            &json!({"entity": "Rock", "socket": "rail_left", "asset": "models/a.glb"}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("has no `model` component"), "{e}");
    // Sockets are derived data: handing them over changes no revision and is not undone.
    let rev = s.revision();
    let text = s.document().to_json().unwrap();
    s.set_model_sockets(sockets());
    assert_eq!((s.revision(), s.document().to_json().unwrap()), (rev, text));
    assert_eq!(
        s.document()
            .model_sockets("models/base.glb")
            .map(BTreeMap::len),
        Some(2)
    );
}

#[test]
fn while_playing_the_game_master_mounts_on_the_running_world() {
    let mut s = with_chain();
    s.run("sim.start", &json!({})).unwrap();
    let before = s.document().to_json().unwrap();
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_left", "asset": "models/torch.glb"}),
        )
        .unwrap();
    assert_eq!(added["path"], json!(["rail_left"]));
    // rail_left is at [-0.3, 0.6, 0.1] in the base's frame, twice as large, turned 30 degrees.
    let (s30, c30) = gamecraft_math::Portable::psin_cos(gamecraft_math::deg_to_rad(30.0));
    let (x, z) = (-0.6, 0.2);
    let want = [10.0 + x * c30 + z * s30, 1.2, 20.0 - x * s30 + z * c30];
    let p = added["position"].as_array().unwrap();
    for k in 0..3 {
        assert!(close(p[k].as_f64().unwrap(), want[k], 1e-9), "{added}");
    }
    assert_eq!(
        s.document().to_json().unwrap(),
        before,
        "the document is untouched"
    );
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    assert_eq!(tree["attachments"].as_array().unwrap().len(), 2);
    // Kept when the simulation stops with `keep`.
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert!(s.document().to_json().unwrap().contains("torch.glb"));
}

#[test]
fn a_world_without_attachments_keeps_its_text_and_prefab_children_carry_them() {
    let s = with_base();
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("attachments"), "{text}");
    // A prefab with a model that carries an attachment: every instance shows the tree.
    let mut world = s.document().clone();
    world
        .put_prefab(gamecraft_world::Prefab {
            id: "mounted".into(),
            name: "Mounted".into(),
            components: vec![Component::Model(Model {
                attachments: vec![gamecraft_world::attachments::Attachment::new(
                    "rail_top",
                    "models/adapter.glb",
                )],
                ..Model::of("models/base.glb")
            })],
            children: Vec::new(),
        })
        .unwrap();
    let mut s = Session::new(world);
    s.set_model_sockets(sockets());
    s.run(
        "prefab.spawn",
        &json!({"prefab": "mounted", "position": [0, 0, 0]}),
    )
    .unwrap();
    let list = s.run("attachment.list", &json!({})).unwrap();
    let trees = list["entities"].as_array().unwrap();
    assert_eq!(trees.len(), 1, "only the instance mounts something: {list}");
    let instance = trees.iter().find(|t| t["name"] == "Mounted").unwrap();
    assert_eq!(instance["attachments"][0]["asset"], "models/adapter.glb");
    assert_eq!(
        instance["attachments"][0]["position"],
        json!([0.0, 1.0, 0.0])
    );
}

/// The model component of `Base` as the file writes it, compact.
fn base_model(s: &Session) -> String {
    let w = s.document();
    let id = w.entities().find(|e| e.name == "Base").unwrap().id;
    let model = w.entity(id).unwrap().model().unwrap();
    serde_json::to_string(&Component::Model(model.clone())).unwrap()
}

#[test]
fn an_attachment_is_drawn_as_far_as_its_root_when_it_says_so() {
    let mut s = with_base();
    let plain = s.document().to_json().unwrap();
    assert!(!plain.contains("draw_distance"), "{plain}");
    // Mounted with `draw_distance: "root"`: said back where it landed, and written.
    let a = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_top", "asset": "models/adapter.glb",
                    "draw_distance": "root"}),
        )
        .unwrap();
    assert_eq!(a["draw_distance"], json!("root"), "{a}");
    let model = base_model(&s);
    assert!(
        model.contains(r#""asset":"models/adapter.glb","draw_distance":"root""#),
        "{model}"
    );
    // One mounted without it keeps its own draw distance: said as "own", and not written (the
    // one `draw_distance` the component holds is the adapter's).
    let b = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_left", "asset": "models/torch.glb"}),
        )
        .unwrap();
    assert_eq!(b["draw_distance"], json!("own"), "{b}");
    let model = base_model(&s);
    assert_eq!(model.matches("draw_distance").count(), 1, "{model}");
    // The list says it of each.
    let list = s
        .run("attachment.list", &json!({"entity": "Base"}))
        .unwrap();
    let trees = list["entities"].as_array().unwrap();
    assert_eq!(trees.len(), 1, "{list}");
    for (socket, want) in [("rail_top", "root"), ("rail_left", "own")] {
        let at = trees[0]["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["socket"] == socket)
            .unwrap();
        assert_eq!(at["draw_distance"], json!(want), "{socket}: {at}");
    }
    // A swap sets it when given, and leaves it when left out.
    let a = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["rail_top"], "asset": "models/relay.glb",
                    "draw_distance": "own"}),
        )
        .unwrap();
    assert_eq!(a["draw_distance"], json!("own"), "{a}");
    let model = base_model(&s);
    assert!(!model.contains("draw_distance"), "{model}");
    let a = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["rail_top"], "asset": "models/adapter.glb"}),
        )
        .unwrap();
    assert_eq!(
        a["draw_distance"],
        json!("own"),
        "unchanged when left out: {a}"
    );
    let a = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["rail_top"], "asset": "models/adapter.glb",
                    "draw_distance": "root"}),
        )
        .unwrap();
    assert_eq!(a["draw_distance"], json!("root"), "{a}");
    // Anything else is refused, naming the field, and nothing changes.
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top", "asset": "models/other.glb",
                "draw_distance": "far"}),
        &["`draw_distance` must be one of \"own\", \"root\", got \"far\""],
    );
    refuse(
        &mut s,
        "attachment.set",
        json!({"entity": "Base", "path": ["rail_top"], "asset": "models/other.glb",
                "draw_distance": 120}),
        &["`draw_distance` must be string, got the number 120"],
    );
    // A world that does not use it keeps its text and its hash: both off again, and the
    // document is the one this started from.
    for path in [json!(["rail_top"]), json!(["rail_left"])] {
        s.run(
            "attachment.remove",
            &json!({"entity": "Base", "path": path}),
        )
        .unwrap();
    }
    assert_eq!(s.document().to_json().unwrap(), plain);
}

/// A chain eight levels deep, the most a mount may be: the base, a link on its `rail_top`,
/// and a link on each link's `next`.
fn with_deep_chain() -> Session {
    let mut s = with_base();
    let mut top = Attachment::new("next", "models/link.glb");
    for _ in 0..6 {
        top = Attachment {
            attachments: vec![top],
            ..Attachment::new("next", "models/link.glb")
        };
    }
    let first = Attachment {
        attachments: vec![top],
        ..Attachment::new("rail_top", "models/link.glb")
    };
    let mut w = s.document().clone();
    let id = w.entities().next().unwrap().id;
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::Model(Model {
            attachments: vec![first],
            ..Model::of("models/base.glb")
        }));
    s.replace_document(w);
    s
}

/// `["rail_top", "next", ...]`, eight names: the deepest attachment.
fn eight() -> Vec<String> {
    let mut path = vec!["rail_top".to_string()];
    path.extend(vec!["next".to_string(); MAX_ATTACHMENT_DEPTH - 1]);
    path
}

fn parts(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

#[test]
fn the_deepest_attachment_is_reached_and_a_ninth_level_is_refused_in_true_words() {
    let mut s = with_deep_chain();
    let deep = eight();
    assert_eq!(deep.len(), 8);
    // The tree is eight deep.
    let listed = s
        .run("attachment.list", &json!({"entity": "Base"}))
        .unwrap();
    let mut at = &tree_of(&listed, "Base")["attachments"][0];
    let mut depth = 1;
    while !at["attachments"].as_array().unwrap().is_empty() {
        at = &at["attachments"][0];
        depth += 1;
    }
    assert_eq!(depth, 8, "{listed}");
    // Set at depth 8.
    let answer = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": deep, "asset": "models/optic.glb", "scale": 3}),
        )
        .unwrap();
    assert_eq!(answer["path"], json!(deep));
    assert!(close(answer["scale"].as_f64().unwrap(), 3.0, 1e-12));
    assert!(!answer["world_scale"].is_null(), "{answer}");
    // A ninth level does not exist: the sentence says so, and it is true.
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "path": deep, "socket": "next", "asset": "models/link.glb"}),
        &["level 8", "at most 8 levels deep"],
    );
    let mut nine = deep.clone();
    nine.push("next".to_string());
    refuse(
        &mut s,
        "attachment.set",
        json!({"entity": "Base", "path": nine, "asset": "models/optic.glb"}),
        &["`path`", "9", "at most 8"],
    );
    refuse(
        &mut s,
        "attachment.remove",
        json!({"entity": "Base", "path": nine}),
        &["`path`", "9", "at most 8"],
    );
    // Removed at depth 8: the leaf.
    let answer = s
        .run(
            "attachment.remove",
            &json!({"entity": "Base", "path": deep}),
        )
        .unwrap();
    assert_eq!(answer["removed"], 1);
    refuse(
        &mut s,
        "attachment.set",
        json!({"entity": "Base", "path": deep, "asset": "models/optic.glb"}),
        &["no attachment is mounted"],
    );
}

#[test]
fn add_set_and_remove_redo_after_an_undo() {
    for (command, params) in [
        (
            "attachment.add",
            json!({"entity": "Base", "socket": "rail_left", "asset": "models/optic.glb"}),
        ),
        (
            "attachment.set",
            json!({"entity": "Base", "path": ["rail_top", "top"], "asset": "models/link.glb",
                   "scale": 2}),
        ),
        (
            "attachment.remove",
            json!({"entity": "Base", "path": ["rail_top", "top"]}),
        ),
    ] {
        let mut s = with_chain();
        let before = s.document().clone();
        let list_before = s.run("attachment.list", &json!({})).unwrap();
        s.run(command, &params).unwrap();
        let after = s.document().clone();
        let list_after = s.run("attachment.list", &json!({})).unwrap();
        assert_ne!(
            &after, &before,
            "{command}: the command changes the document"
        );
        assert_ne!(list_after, list_before, "{command}");
        s.undo().unwrap();
        assert_eq!(*s.document(), before, "{command}: undo");
        assert_eq!(s.run("attachment.list", &json!({})).unwrap(), list_before);
        s.redo().unwrap();
        assert_eq!(*s.document(), after, "{command}: redo");
        assert_eq!(s.run("attachment.list", &json!({})).unwrap(), list_after);
        assert!(!s.can_redo(), "{command}: one step");
    }
}

#[test]
fn a_swap_keeps_the_children_where_the_new_model_has_their_sockets_or_refuses() {
    let mut s = with_chain();
    // Onto a model without the socket the child is mounted on: refused, naming it and the
    // way out; the world is as before.
    refuse(
        &mut s,
        "attachment.set",
        json!({"entity": "Base", "path": ["rail_top"], "asset": "models/optic.glb"}),
        &["`top`", "models/optic.glb", "attachment.remove"],
    );
    // Onto a model whose sockets were not measured: refused, saying so.
    refuse(
        &mut s,
        "attachment.set",
        json!({"entity": "Base", "path": ["rail_top"], "asset": "models/unmeasured.glb"}),
        &["not known"],
    );
    // Onto a model that has the socket: the child stays, on the new model's socket.
    s.run(
        "attachment.set",
        &json!({"entity": "Base", "path": ["rail_top"], "asset": "models/relay.glb"}),
    )
    .unwrap();
    let tree = tree_of(
        &s.run("attachment.list", &json!({"entity": "Base"}))
            .unwrap(),
        "Base",
    );
    let adapter = &tree["attachments"][0];
    assert_eq!(adapter["asset"], "models/relay.glb");
    assert_eq!(adapter["attachments"][0]["asset"], "models/optic.glb");
    assert!(
        !adapter["attachments"][0]["position"].is_null(),
        "{adapter}"
    );
    // The optic landed on the relay's socket: 0.1 up and 0.3 forward in the relay's frame,
    // at the relay's scale 2 and the base's 2, in the rolled frame of `rail_top` (the roll
    // turns the relay's up to the base's left): 0.4 to the left and 1.2 forward of the base's
    // top, 2 up, turned 30 degrees with the base.
    let at = parts(&adapter["attachments"][0]["position"]);
    let (s30, c30) = gamecraft_math::Portable::psin_cos(gamecraft_math::deg_to_rad(30.0));
    let (left, forward) = (0.4, 1.2);
    let want = [
        10.0 - left * c30 + forward * s30,
        2.0,
        20.0 + left * s30 + forward * c30,
    ];
    for k in 0..3 {
        assert!(close(at[k], want[k], 1e-9), "{adapter}: {want:?}");
    }
}

#[test]
fn the_rotation_reported_is_the_turns_under_a_scale_per_axis() {
    let mut s = Session::new(World::new("Flat", 1));
    for (name, asset) in [
        ("Post", "models/tilted.glb"),
        ("Tilt", "models/tilted45.glb"),
    ] {
        s.run(
            "entity.add",
            &json!({"name": name, "position": [10, 0, 20], "scale": [1, 1, 3],
                    "components": [{"type": "model", "asset": asset}]}),
        )
        .unwrap();
    }
    s.set_model_sockets(sockets());
    let mount = |s: &mut Session, entity: &str| {
        s.run(
            "attachment.add",
            &json!({"entity": entity, "socket": "side", "asset": "models/optic.glb"}),
        )
        .unwrap()
    };
    let post = mount(&mut s, "Post");
    let tilt = mount(&mut s, "Tilt");
    for (answer, turn) in [(&post, ROLL_X), (&tilt, TILT_X)] {
        for (found, want) in parts(&answer["rotation"]).into_iter().zip(turn) {
            assert!(close(found, want, 1e-12), "{answer}");
        }
        assert_eq!(answer["position"], json!([10.0, 1.0, 20.0]), "{answer}");
    }
    // A right angle about x puts the entity's depth on the optic's height: a scale along its
    // own axes. Half a right angle shears the frame: none is reported, rather than a wrong
    // one.
    for (found, want) in parts(&post["world_scale"]).into_iter().zip([1.0, 3.0, 1.0]) {
        assert!(close(found, want, 1e-12), "{post}");
    }
    assert!(tilt["world_scale"].is_null(), "{tilt}");
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Tilt");
    assert!(tree["attachments"][0]["world_scale"].is_null(), "{tree}");
}

#[test]
fn a_mount_hides_the_nodes_its_socket_declares_and_shows_them_again_when_it_comes_off() {
    let mut s = with_base();
    s.set_model_sockets(declaring());
    // The answer of a mount says what it hides: its socket's declaration of the model it is
    // mounted on, sorted, each name once.
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "muzzle_thread", "asset": "models/suppressor.glb"}),
        )
        .unwrap();
    assert_eq!(added["hides"], json!(["Compensator", "Sights"]), "{added}");
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_top", "asset": "models/adapter.glb"}),
        )
        .unwrap();
    assert_eq!(added["hides"], json!(["Sights"]), "{added}");
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "path": ["rail_top"], "socket": "top", "asset": "models/optic.glb"}),
        )
        .unwrap();
    assert_eq!(added["hides"], json!(["Cap"]), "{added}");
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_left", "asset": "models/torch.glb"}),
        )
        .unwrap();
    assert_eq!(
        added["hides"],
        json!([]),
        "a socket that declares nothing: {added}"
    );
    // The list: each mount what it hides, and each model what is hidden on it now.
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    assert_eq!(tree["hidden"], json!(["Compensator", "Sights"]), "{tree}");
    let mount = |socket: &str| {
        tree["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["socket"] == socket)
            .unwrap_or_else(|| panic!("no mount on {socket}: {tree}"))
    };
    assert_eq!(
        mount("muzzle_thread")["hides"],
        json!(["Compensator", "Sights"])
    );
    assert_eq!(mount("muzzle_thread")["hidden"], json!([]));
    assert_eq!(mount("rail_top")["hides"], json!(["Sights"]));
    assert_eq!(
        mount("rail_top")["hidden"],
        json!(["Cap"]),
        "the adapter: what the optic on it hides"
    );
    assert_eq!(mount("rail_top")["attachments"][0]["hides"], json!(["Cap"]));
    assert_eq!(mount("rail_top")["attachments"][0]["hidden"], json!([]));
    assert_eq!(mount("rail_left")["hides"], json!([]));
    assert_eq!(mount("rail_left")["hidden"], json!([]));
    // A swap says it too: the mount stays on the same socket.
    let swapped = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["muzzle_thread"], "asset": "models/other.glb"}),
        )
        .unwrap();
    assert_eq!(
        swapped["hides"],
        json!(["Compensator", "Sights"]),
        "{swapped}"
    );
    // Taken off, the nodes are shown again: nothing is hidden on the base, though its
    // sockets still declare names.
    s.run(
        "attachment.remove",
        &json!({"entity": "Base", "path": ["muzzle_thread"]}),
    )
    .unwrap();
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    assert_eq!(tree["hidden"], json!(["Sights"]), "{tree}");
    s.run(
        "attachment.remove",
        &json!({"entity": "Base", "path": ["rail_top"], "cascade": true}),
    )
    .unwrap();
    s.run(
        "attachment.remove",
        &json!({"entity": "Base", "path": ["rail_left"]}),
    )
    .unwrap();
    let list = s.run("attachment.list", &json!({})).unwrap();
    assert_eq!(list["entities"], json!([]), "nothing is mounted: {list}");
    // The declarations are derived data: in no file.
    let text = s.document().to_json().unwrap();
    assert!(
        !text.contains("Sights") && !text.contains("hides") && !text.contains("hidden"),
        "{text}"
    );
}

#[test]
fn a_world_whose_sockets_were_not_measured_answers_no_hidden_nodes() {
    // A world opened alone: nothing is mounted, as `attachment.add` needs the sockets; what
    // a file carries mounts is listed, and hides nothing.
    let mut world = with_base().document().clone();
    let mut model = world
        .entity(gamecraft_world::EntityId(1))
        .unwrap()
        .model()
        .unwrap()
        .clone();
    model
        .attachments
        .push(Attachment::new("rail_top", "models/adapter.glb"));
    world
        .entity_mut(gamecraft_world::EntityId(1))
        .unwrap()
        .set_component(Component::Model(model));
    let mut s = Session::new(world);
    let added = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["rail_top"], "asset": "models/other.glb"}),
        )
        .unwrap();
    assert_eq!(added["hides"], json!([]), "{added}");
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    assert_eq!(tree["hidden"], json!([]));
    assert_eq!(tree["attachments"][0]["hides"], json!([]));
}

#[test]
fn while_playing_the_game_master_s_mount_hides_nodes_on_the_running_world() {
    let mut s = with_base();
    s.set_model_sockets(declaring());
    s.run("sim.start", &json!({})).unwrap();
    let before = s.document().to_json().unwrap();
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "muzzle_thread", "asset": "models/suppressor.glb"}),
        )
        .unwrap();
    assert_eq!(added["hides"], json!(["Compensator", "Sights"]), "{added}");
    assert_eq!(
        s.document().to_json().unwrap(),
        before,
        "the document is untouched"
    );
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    assert_eq!(tree["hidden"], json!(["Compensator", "Sights"]), "{tree}");
    s.run(
        "attachment.remove",
        &json!({"entity": "Base", "path": ["muzzle_thread"]}),
    )
    .unwrap();
    // Nothing is mounted, so nothing is hidden: the entity is no longer listed.
    let list = s.run("attachment.list", &json!({})).unwrap();
    assert_eq!(list["entities"], json!([]), "{list}");
    assert_eq!(
        s.document().to_json().unwrap(),
        before,
        "the document is untouched"
    );
}

#[test]
fn a_socket_is_named_by_itself_or_by_its_node() {
    let mut s = with_base();
    // The node's name in the file (`socket_rail_top`) is taken for the socket's (`rail_top`);
    // the document keeps the socket's own name.
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "socket_rail_top", "asset": "models/adapter.glb"}),
        )
        .unwrap();
    assert_eq!(added["socket"], "rail_top", "{added}");
    assert_eq!(added["path"], json!(["rail_top"]));
    let e = s.run("entity.get", &json!({"id": "Base"})).unwrap();
    assert_eq!(e["components"][0]["attachments"][0]["socket"], "rail_top");
    // In a path too, at every depth: the optic on the adapter's node `socket_top`.
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "path": ["socket_rail_top"], "socket": "socket_top",
                    "asset": "models/optic.glb"}),
        )
        .unwrap();
    assert_eq!(added["path"], json!(["rail_top", "top"]), "{added}");
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    assert_eq!(tree["attachments"][0]["attachments"][0]["socket"], "top");
    let swapped = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["socket_rail_top", "socket_top"],
                    "asset": "models/relay.glb"}),
        )
        .unwrap();
    assert_eq!(swapped["path"], json!(["rail_top", "top"]), "{swapped}");
    let removed = s
        .run(
            "attachment.remove",
            &json!({"entity": "Base", "path": ["socket_rail_top"], "cascade": true}),
        )
        .unwrap();
    assert_eq!(removed["removed"], 2);
    // A socket that is not there is still an error, naming the socket and the ones there are.
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "socket_rail_bottom", "asset": "models/adapter.glb"}),
        &["has no socket `rail_bottom`", "rail_left, rail_top"],
    );
}

#[test]
fn a_model_the_host_did_not_measure_is_refused_by_add_and_set() {
    let mut s = with_chain();
    let before = snapshot(&s);
    // attachment.add: the same sentence as attachment.set.
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_left", "asset": "models/nope.glb"}),
        &[
            "`models/nope.glb`",
            "not known",
            "project.open",
            "cannot be mounted",
        ],
    );
    assert_eq!(snapshot(&s), before);
    // attachment.set: on a leaf and on one that holds an attachment.
    for path in [json!(["rail_top", "top"]), json!(["rail_top"])] {
        refuse(
            &mut s,
            "attachment.set",
            json!({"entity": "Base", "path": path, "asset": "models/nope.glb"}),
            &[
                "`models/nope.glb`",
                "not known",
                "project.open",
                "cannot take the place",
            ],
        );
        assert_eq!(snapshot(&s), before);
    }
    // A model the host measured, without sockets, mounts as before.
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_left", "asset": "models/optic.glb"}),
        )
        .unwrap();
    assert_eq!(added["path"], json!(["rail_left"]));
}

#[test]
fn one_entity_s_tree_is_listed_even_with_nothing_mounted() {
    let mut s = with_base();
    // With `entity`: that entity's tree, empty when nothing is mounted.
    let one = s
        .run("attachment.list", &json!({"entity": "Base"}))
        .unwrap();
    let trees = one["entities"].as_array().unwrap();
    assert_eq!(trees.len(), 1, "{one}");
    assert_eq!(trees[0]["name"], "Base");
    assert_eq!(trees[0]["asset"], "models/base.glb");
    assert_eq!(trees[0]["sockets"], json!(["rail_left", "rail_top"]));
    assert_eq!(trees[0]["attachments"], json!([]));
    // Without `entity`: an entity with nothing mounted is still left out.
    let all = s.run("attachment.list", &json!({})).unwrap();
    assert_eq!(all["entities"], json!([]), "{all}");
}

/// A socket at `position`, turned by `rotation`, that covers the sockets `names` of its model
/// while something is mounted on it.
fn covering(position: [f64; 3], rotation: [f64; 4], names: &[&str]) -> Socket {
    Socket {
        position,
        rotation,
        hides: Vec::new(),
        joint: None,
        local: Default::default(),
        covers: names.iter().map(|n| n.to_string()).collect(),
    }
}

/// The sockets as a host measured them off files whose sockets declare what a mount covers:
/// the base's `rail_top_rear` (where a carry handle goes, over the whole top rail) covers
/// `rail_top`; the adapter's `top` covers its `side`; the others cover nothing.
fn covering_sockets() -> BTreeMap<String, BTreeMap<String, Socket>> {
    let mut measured = sockets();
    measured.get_mut("models/base.glb").unwrap().insert(
        "rail_top_rear".to_string(),
        covering([0.0, 1.0, 0.1], ROLL_Z, &["rail_top"]),
    );
    measured
        .get_mut("models/adapter.glb")
        .unwrap()
        .insert("side".to_string(), socket([0.1, 0.1, 0.2], IDENTITY));
    measured
        .get_mut("models/adapter.glb")
        .unwrap()
        .get_mut("top")
        .unwrap()
        .covers = vec!["side".to_string()];
    measured
}

#[test]
fn a_mount_on_a_covered_socket_is_refused_naming_the_mount_that_covers_it() {
    let mut s = with_base();
    s.set_model_sockets(covering_sockets());
    // A socket that declares nothing mounts as before, and its answer says it covers
    // nothing.
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_left", "asset": "models/torch.glb"}),
        )
        .unwrap();
    assert_eq!(added["covers"], json!([]), "{added}");
    // The handle on the rear socket: its answer says what it covers while it is there.
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_top_rear", "asset": "models/adapter.glb"}),
        )
        .unwrap();
    assert_eq!(added["covers"], json!(["rail_top"]), "{added}");
    // An optic on the top rail, which the handle covers: refused, naming the socket, the
    // covering mount and its socket; nothing changes.
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top", "asset": "models/optic.glb"}),
        &[
            "`rail_top`",
            "covered",
            "`rail_top_rear`",
            "models/adapter.glb",
            "remove it first",
        ],
    );
    // A swap keeps what the mount covers: it stays on its socket, whatever model it is now.
    let swapped = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["rail_top_rear"], "asset": "models/other.glb"}),
        )
        .unwrap();
    assert_eq!(swapped["covers"], json!(["rail_top"]), "{swapped}");
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top", "asset": "models/optic.glb"}),
        &["`rail_top`", "models/other.glb", "remove it first"],
    );
    let swapped = s
        .run(
            "attachment.set",
            &json!({"entity": "Base", "path": ["rail_top_rear"], "asset": "models/adapter.glb"}),
        )
        .unwrap();
    assert_eq!(swapped["covers"], json!(["rail_top"]), "{swapped}");
    // At depth: the adapter's `top` covers its `side`.
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "path": ["rail_top_rear"], "socket": "top", "asset": "models/optic.glb"}),
        )
        .unwrap();
    assert_eq!(added["covers"], json!(["side"]), "{added}");
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "path": ["rail_top_rear"], "socket": "side", "asset": "models/torch.glb"}),
        &["`side`", "`top`", "models/optic.glb", "remove it first"],
    );
    // The list says what each mount covers.
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    let mount = |socket: &str| {
        tree["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["socket"] == socket)
            .unwrap_or_else(|| panic!("no mount on {socket}: {tree}"))
    };
    assert_eq!(mount("rail_top_rear")["covers"], json!(["rail_top"]));
    assert_eq!(mount("rail_left")["covers"], json!([]));
    assert_eq!(
        mount("rail_top_rear")["attachments"][0]["covers"],
        json!(["side"])
    );
    // Taken off (with what it holds), the top rail is free again.
    s.run(
        "attachment.remove",
        &json!({"entity": "Base", "path": ["rail_top_rear"], "cascade": true}),
    )
    .unwrap();
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_top", "asset": "models/optic.glb"}),
        )
        .unwrap();
    assert_eq!(added["covers"], json!([]), "{added}");
    // The declarations are derived data: in no file.
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("covers"), "{text}");
}

#[test]
fn covering_is_mutual_whichever_socket_is_filled_first() {
    let mut s = with_base();
    s.set_model_sockets(covering_sockets());
    s.run(
        "attachment.add",
        &json!({"entity": "Base", "socket": "rail_top", "asset": "models/optic.glb"}),
    )
    .unwrap();
    // The handle on the rear socket, whose socket covers the top rail that is taken:
    // refused, naming the mount that is there.
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top_rear", "asset": "models/adapter.glb"}),
        &[
            "`rail_top_rear`",
            "covers `rail_top`",
            "models/optic.glb",
            "remove it first",
        ],
    );
    // The same after a swap of the mount that is there: it is still the optic's socket.
    s.run(
        "attachment.set",
        &json!({"entity": "Base", "path": ["rail_top"], "asset": "models/other.glb"}),
    )
    .unwrap();
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top_rear", "asset": "models/adapter.glb"}),
        &["covers `rail_top`", "models/other.glb"],
    );
    // With the socket named as its glTF node names it, the same.
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "socket_rail_top_rear", "asset": "models/adapter.glb"}),
        &["covers `rail_top`", "models/other.glb"],
    );
    // A model that declares nothing is never in the way: the left rail mounts.
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_left", "asset": "models/torch.glb"}),
        )
        .unwrap();
    assert_eq!(added["covers"], json!([]), "{added}");
}

#[test]
fn an_attachment_declares_a_view_of_its_own() {
    let mut s = with_base();
    let view = json!({"fov_deg": 8.0, "overlay": "ui/binocular_reticle.png"});
    // Mounted with its view; the answer, the list and the file say it.
    let r = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_left", "asset": "models/torch.glb",
                    "held_view": view}),
        )
        .unwrap();
    assert_eq!(r["held_view"], view);
    let listed = s
        .run("attachment.list", &json!({"entity": "Base"}))
        .unwrap();
    assert_eq!(listed["entities"][0]["attachments"][0]["held_view"], view);
    let text = s.document().to_json().unwrap();
    let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        flat.contains(r#""held_view":{"fov_deg":8.0,"overlay":"ui/binocular_reticle.png"}"#),
        "{text}"
    );
    // Swapped: the view stays with the item unless one is given; null takes it off.
    s.run(
        "attachment.set",
        &json!({"entity": "Base", "path": ["rail_left"],
            "asset": "models/suppressor.glb"}),
    )
    .unwrap();
    let listed = s
        .run("attachment.list", &json!({"entity": "Base"}))
        .unwrap();
    assert_eq!(listed["entities"][0]["attachments"][0]["held_view"], view);
    s.run("attachment.set", &json!({"entity": "Base", "path": ["rail_left"],
            "asset": "models/suppressor.glb",
            "held_view": {"zoom": 1, "needle": {"image": "ui/compass_card.png", "centre": [0.5, 0.5],
            "radius": 0.4, "turns_with": "heading"}, "readouts": [{"value": "heading_deg",
            "at": [0.5, 0.82]}], "font": {"image": "ui/digits.png", "chars": "0123456789"}}}))
        .unwrap();
    let listed = s.run("attachment.list", &json!({})).unwrap();
    let said = &listed["entities"][0]["attachments"][0]["held_view"];
    assert_eq!(said["zoom"], json!(1.0));
    assert_eq!(said["needle"]["turns_with"], json!("heading"));
    assert!(
        said["readouts"][0].get("format").is_none(),
        "a default is not written: {said}"
    );
    assert!(
        said["needle"].get("settle_s").is_none(),
        "a default is not written"
    );
    s.run(
        "attachment.set",
        &json!({"entity": "Base", "path": ["rail_left"], "asset": "models/suppressor.glb",
                "held_view": null}),
    )
    .unwrap();
    let listed = s
        .run("attachment.list", &json!({"entity": "Base"}))
        .unwrap();
    assert!(
        listed["entities"][0]["attachments"][0]
            .get("held_view")
            .is_none()
    );
    assert!(!s.document().to_json().unwrap().contains("held_view"));
    // What is broken is refused, naming the field, and nothing changes. The mount that is
    // refused would be the model's second attachment (after the one on `rail_left`), so its
    // field is named at `model.attachments[1]`.
    common::refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top", "asset": "models/torch.glb",
                "held_view": {"fov_deg": 8.0, "overlays": "ui/x.png"}}),
        &["held_view", "unknown field `overlays`"],
    );
    common::refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top", "asset": "models/torch.glb",
                "held_view": {"zoom": 0.5}}),
        &["model.attachments[1].held_view.zoom"],
    );
    common::refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top", "asset": "models/torch.glb",
                "held_view": {"overlay": "ui/x.png"}}),
        &["model.attachments[1].held_view.fov_deg", "missing"],
    );
    common::refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Base", "socket": "rail_top", "asset": "models/torch.glb",
                "held_view": {"fov_deg": 8.0, "readouts": [{"value": "grid", "at": [0.5, 0.8]}]}}),
        &["held_view", "unknown variant `grid`"],
    );
    // Null only takes a view off an attachment that is there (attachment.set): on
    // attachment.add it is as left out, and the item mounts without a view.
    let mounted = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_top", "asset": "models/torch.glb",
                    "held_view": null}),
        )
        .unwrap();
    assert!(mounted.get("held_view").is_none(), "{mounted}");
    assert!(!s.document().to_json().unwrap().contains("held_view"));
}

// ---- A mount's collider and mass are its root's ----

/// A box of 0.2 m on `rail_top`, the top of the base's model: clear of the model's own box
/// (its top at 2 m), so a ray from above meets it first.
fn box_on_top() -> Value {
    json!({"size": [0.2, 0.2, 0.2], "offset": [0.0, 0.0, 0.0]})
}

/// The collider of the suppressor: 0.04 m thick and 0.3 m long, centred 0.2 m in front of
/// the socket.
fn suppressor() -> Value {
    json!({"size": [0.04, 0.04, 0.3], "offset": [0.0, 0.0, -0.2]})
}

fn base_bounds() -> BTreeMap<String, gamecraft_world::ModelBounds> {
    BTreeMap::from([(
        "models/base.glb".to_string(),
        gamecraft_world::ModelBounds {
            min: [-0.5, 0.0, -0.4],
            max: [0.7, 1.0, 0.4],
        },
    )])
}

/// The body of `Base` in `sim.state`.
fn base_body(s: &mut Session) -> Value {
    let state = s.run("sim.state", &json!({})).unwrap();
    state["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Base")
        .unwrap_or_else(|| panic!("no body of Base: {state}"))
        .clone()
}

#[test]
fn a_mount_with_a_collider_and_a_mass_is_part_of_its_root_s_collision_and_body() {
    let mut s = with_base();
    let added = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_top", "asset": "models/suppressor.glb",
                     "collider": {"size": [0.2, 0.2, 0.2]}, "mass_kg": 0.6}),
        )
        .unwrap();
    assert_eq!(added["collider"], box_on_top());
    assert_eq!(added["mass_kg"], json!(0.6));
    // Listed the same; a mount that declares neither says nothing.
    s.run(
        "attachment.add",
        &json!({"entity": "Base", "socket": "rail_left", "asset": "models/adapter.glb"}),
    )
    .unwrap();
    let tree = tree_of(&s.run("attachment.list", &json!({})).unwrap(), "Base");
    let (can, adapter) = {
        let list = tree["attachments"].as_array().unwrap();
        (
            list.iter()
                .find(|a| a["path"] == json!(["rail_top"]))
                .unwrap()
                .clone(),
            list.iter()
                .find(|a| a["path"] == json!(["rail_left"]))
                .unwrap()
                .clone(),
        )
    };
    assert_eq!(can["collider"], box_on_top());
    assert_eq!(can["mass_kg"], json!(0.6));
    assert!(
        adapter.get("collider").is_none() && adapter.get("mass_kg").is_none(),
        "{adapter}"
    );
    // The file says them, and only them: a zero offset is not written, and the mount that
    // declares neither has neither key.
    let doc: Value = serde_json::from_str(&s.document().to_json().unwrap()).unwrap();
    let model = &doc["entities"][0]["components"][0];
    let mounts = model["attachments"].as_array().unwrap();
    assert_eq!(
        mounts[0],
        json!({"socket": "rail_top", "asset": "models/suppressor.glb",
               "collider": {"size": [0.2, 0.2, 0.2]}, "mass_kg": 0.6}),
        "{model}"
    );
    assert_eq!(
        mounts[1],
        json!({"socket": "rail_left", "asset": "models/adapter.glb"}),
        "{model}"
    );
    // A ray from above meets the box where it lands and names the mount: the socket is at
    // [0, 1, 0] in the base's frame, twice as large, so the box's top is at 2.2 m. The
    // base's own model has no bounds here, so beside the box there is the ground.
    let ray = s
        .run(
            "query.raycast",
            &json!({"origin": [10.0, 5.0, 20.0], "direction": [0, -1, 0]}),
        )
        .unwrap();
    assert_eq!(ray["hit"], json!(true));
    assert_eq!(ray["kind"], json!("entity"));
    assert_eq!(ray["entity"], json!(1));
    assert_eq!(ray["attachment"], json!(["rail_top"]));
    assert!(
        (ray["point"][1].as_f64().unwrap() - 2.2).abs() < 1e-9,
        "{ray}"
    );
    assert!(
        (ray["distance_m"].as_f64().unwrap() - 2.8).abs() < 1e-9,
        "{ray}"
    );
    let beside = s
        .run(
            "query.raycast",
            &json!({"origin": [13.0, 5.0, 20.0], "direction": [0, -1, 0]}),
        )
        .unwrap();
    assert_eq!(beside["kind"], json!("terrain"), "{beside}");

    // While a simulation runs the root's body carries the collider and the mass: it weighs
    // 100.6 kg and its centre of mass is where the mount's 0.6 kg at 2 m lift the 100 kg of
    // its own box (2 m high, its middle 1 m up), and a ray at the box names the mount
    // through the physics.
    s.set_model_bounds(base_bounds());
    s.run("body.add", &json!({"entity": "Base", "mass_kg": 100}))
        .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"seconds": 3})).unwrap();
    let body = base_body(&mut s);
    assert_eq!(body["mass_kg"], json!(100.6), "{body}");
    let com_y = body["centre_of_mass"][1].as_f64().unwrap();
    let base_y = body["position"][1].as_f64().unwrap();
    assert!(
        (com_y - base_y - (100.0 * 1.0 + 0.6 * 2.0) / 100.6).abs() < 1e-3,
        "{body}"
    );
    let ray = s
        .run(
            "query.raycast",
            &json!({"origin": [10.0, 5.0, 20.0], "direction": [0, -1, 0]}),
        )
        .unwrap();
    assert_eq!(ray["kind"], json!("body"), "{ray}");
    assert_eq!(ray["attachment"], json!(["rail_top"]), "{ray}");
    // Taken off with attachment.set: the ray meets the model's own box, 0.2 m lower, and
    // names nothing, and the body weighs 100 kg about its own middle again.
    s.run(
        "attachment.set",
        &json!({"entity": "Base", "path": ["rail_top"], "asset": "models/suppressor.glb",
                 "collider": null, "mass_kg": null}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 1})).unwrap();
    let ray = s
        .run(
            "query.raycast",
            &json!({"origin": [10.0, 5.0, 20.0], "direction": [0, -1, 0]}),
        )
        .unwrap();
    assert_eq!(ray["kind"], json!("body"), "{ray}");
    assert!(ray.get("attachment").is_none(), "{ray}");
    assert!(
        (ray["point"][1].as_f64().unwrap() - 2.0).abs() < 1e-3,
        "{ray}"
    );
    let body = base_body(&mut s);
    assert_eq!(body["mass_kg"], json!(100.0), "{body}");
    assert!(
        (body["centre_of_mass"][1].as_f64().unwrap() - body["position"][1].as_f64().unwrap() - 1.0)
            .abs()
            < 1e-4,
        "{body}"
    );
    // Given back: the body follows at once.
    s.run(
        "attachment.set",
        &json!({"entity": "Base", "path": ["rail_top"], "asset": "models/suppressor.glb",
                 "collider": box_on_top(), "mass_kg": 0.6}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    assert_eq!(base_body(&mut s)["mass_kg"], json!(100.6));
    // Removed: as it was.
    s.run(
        "attachment.remove",
        &json!({"entity": "Base", "path": ["rail_top"]}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    assert_eq!(base_body(&mut s)["mass_kg"], json!(100.0));
    assert_eq!(
        s.run(
            "query.raycast",
            &json!({"origin": [10.0, 5.0, 20.0], "direction": [0, -1, 0]})
        )
        .unwrap()
        .get("attachment"),
        None
    );
}

#[test]
fn bad_collider_and_mass_parameters_name_the_parameter_and_change_nothing() {
    let mut s = with_base();
    let mount = |collider: Value, mass_kg: Value| {
        json!({"entity": "Base", "socket": "rail_left", "asset": "models/suppressor.glb",
               "collider": collider, "mass_kg": mass_kg})
    };
    refuse(
        &mut s,
        "attachment.add",
        mount(json!({"size": [0.0, 0.04, 0.3]}), json!(0.6)),
        &["`collider.size[0]` is 0", "0.001 to 10000 metres"],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(json!({"size": [0.04, 0.04, 30000.0]}), json!(0.6)),
        &["`collider.size[2]` is 30000"],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(
            json!({"size": [0.04, 0.04, 0.3], "offset": [0.0, 2.0e6, 0.0]}),
            json!(0.6),
        ),
        &[
            "`collider.offset[1]` is 2000000",
            "within 1000000 metres of the socket",
        ],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(json!({"size": [0.04, 0.04]}), json!(0.6)),
        &["`collider.size` has 2 numbers"],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(json!({"size": [0.04, "wide", 0.3]}), json!(0.6)),
        &["`collider.size[1]` must be a finite number"],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(
            json!({"size": [0.04, 0.04, 0.3], "kind": "sphere"}),
            json!(0.6),
        ),
        &["`collider` has no `kind`"],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(json!({}), json!(0.6)),
        &["`collider` has no `size`"],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(json!("box"), json!(0.6)),
        &["`collider` must be object", "\"box\""],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(suppressor(), json!(0.0)),
        &["`mass_kg` is 0", "0.001 to 1000000000 kilograms"],
    );
    refuse(
        &mut s,
        "attachment.add",
        mount(suppressor(), json!(-1.0)),
        &["`mass_kg` is -1"],
    );
    // A null collider or mass on attachment.add is as good as none left out.
    let plain = s
        .run(
            "attachment.add",
            &json!({"entity": "Base", "socket": "rail_top", "asset": "models/torch.glb",
                     "collider": null, "mass_kg": null}),
        )
        .unwrap();
    assert!(
        plain.get("collider").is_none() && plain.get("mass_kg").is_none(),
        "{plain}"
    );
    // On a mounted one, attachment.set checks the same way.
    s.run(
        "attachment.add",
        &json!({"entity": "Base", "socket": "rail_left", "asset": "models/suppressor.glb"}),
    )
    .unwrap();
    let swap = |collider: Value, mass_kg: Value| {
        json!({"entity": "Base", "path": ["rail_left"], "asset": "models/suppressor.glb",
               "collider": collider, "mass_kg": mass_kg})
    };
    refuse(
        &mut s,
        "attachment.set",
        swap(json!({"size": [-0.04, 0.04, 0.3]}), Value::Null),
        &["`collider.size[0]` is -0.04"],
    );
    refuse(
        &mut s,
        "attachment.set",
        swap(Value::Null, json!(1.0e10)),
        &["`mass_kg` is 10000000000"],
    );
    assert!(
        !s.document().to_json().unwrap().contains("collider\":{"),
        "nothing mounted a collider"
    );
}
